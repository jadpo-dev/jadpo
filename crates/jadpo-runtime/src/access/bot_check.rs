//! Bot protection (area 16, "Bot protection"; chunk C5): a route with
//! `bot_check: true`, and Jadpo's own magic-link and data requests once
//! `application { bot_check: }` names a connection, have the challenge
//! widget's token, sent in `X-Bot-Check`, checked before anything runs,
//! within the route's deadline.
//!
//! - **Through the package.** The connection's package maps the check
//!   onto one of its operations ([`jadpo_std::bot_check::BotCheckPlan`]):
//!   its input is made from the token, the client's address and the
//!   connection's settings, the call goes as any provider call does, and
//!   the verdict, and a score against its threshold, are read from the
//!   answer. A request with no token, or one longer than any provider
//!   issues, is refused without a call.
//! - **Refused** as `bot_check_failed` (403) when the token doesn't pass.
//! - **Fails closed.** A provider that can't be reached refuses the
//!   request, `unavailable` (503), unless `pass_when_unreachable: true`,
//!   which a person accepts, lets it through. An answer that can't be read
//!   and a connection whose settings are refused are never a pass.
//! - **Development and tests** pass every check through a local driver
//!   ([`LocalBotChecks`]), which the host gives in the connection's place
//!   and a test's `fakes: { bot_check: [...] }` scripts.

#[cfg(feature = "testing")]
use std::cell::RefCell;
#[cfg(feature = "testing")]
use std::collections::VecDeque;
#[cfg(feature = "testing")]
use std::rc::Rc;

#[cfg(feature = "testing")]
use jadpo_std::bot_check::PASSED;
use jadpo_std::bot_check::{BotCheckPlan, CHECK, FAILED, Mapped, TOKEN_LIMIT};
use jadpo_value::Value;

#[cfg(feature = "testing")]
use crate::capability::Answer;
use crate::capability::{Call, Capability, Repeat};
use crate::effects::Unanswered;
use crate::provider::{Calling, Done, Site};
use crate::{Ctx, Executor};
#[cfg(feature = "testing")]
use crate::{Frame, LocalFuture};

/// What a check came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    /// The token didn't pass, or there was none.
    Failed,
    /// The provider couldn't be reached: passed only where a person
    /// accepted that.
    Unreachable,
    /// The provider's answer couldn't be read, or the connection is
    /// misconfigured: never a pass.
    Refused,
}

/// Checks the token `token` carries for the request being answered in
/// `ctx`, as `plan` says, through the local driver where the host gives
/// one in its connection's place.
pub async fn check(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    plan: &BotCheckPlan,
    token: Option<&str>,
) -> Verdict {
    let local = ctx
        .host()
        .capability(&plan.connection)
        .is_some_and(Capability::checks_bots);
    let verdict = if local {
        locally(ctx, plan, token).await
    } else {
        through_package(executor, ctx, plan, token).await
    };
    match verdict {
        Verdict::Unreachable if plan.pass_when_unreachable => Verdict::Passed,
        other => other,
    }
}

/// The local driver's answer: every check passes unless a test scripts
/// otherwise.
async fn locally(ctx: &mut Ctx<'_>, plan: &BotCheckPlan, token: Option<&str>) -> Verdict {
    let call = Call::new(
        plan.connection.clone(),
        CHECK,
        Value::text(token.unwrap_or_default()),
        Repeat::Safe,
    );
    match crate::effects::call(ctx, call).await {
        Ok(Value::Bool(false)) => Verdict::Failed,
        Ok(_) => Verdict::Passed,
        Err(Unanswered::Failed(code)) if code == FAILED => Verdict::Failed,
        Err(Unanswered::Failed(_)) => Verdict::Refused,
        Err(Unanswered::Failure(failure)) if unreachable(&failure) => Verdict::Unreachable,
        Err(_) => Verdict::Refused,
    }
}

/// Whether `failure` says the provider couldn't be reached, or didn't
/// answer in time.
fn unreachable(failure: &crate::Failure) -> bool {
    matches!(
        failure.kind.as_deref(),
        Some("unavailable" | "rate_limited")
    ) || matches!(
        failure.code.as_str(),
        "unavailable" | "outcome_unknown" | "timed_out" | "rate_limited"
    )
}

/// The check through the connection's package: its operation called with
/// the mapped input, its answer read for the verdict and the score.
async fn through_package(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    plan: &BotCheckPlan,
    token: Option<&str>,
) -> Verdict {
    let Some(token) = token.filter(|token| !token.is_empty() && token.len() <= TOKEN_LIMIT) else {
        return Verdict::Failed;
    };
    let program = executor.plan();
    let Some(providers) = program.providers else {
        return Verdict::Refused;
    };
    let Some((_, op)) = providers.numbered(program.connections, plan.called) else {
        return Verdict::Refused;
    };
    let input = match op.input {
        Some(number) => {
            let mut members = serde_json::Map::new();
            for (name, mapped) in &plan.input {
                let json = match mapped {
                    Mapped::Token => serde_json::Value::from(token),
                    Mapped::ClientAddress => match ctx.client() {
                        Some(address) => serde_json::Value::from(address),
                        // Unknown: the field the provider can go without
                        // is left out.
                        None => continue,
                    },
                    Mapped::Text(text) => serde_json::Value::from(text.as_str()),
                    Mapped::Int(n) => serde_json::Value::from(*n),
                    Mapped::Bool(flag) => serde_json::Value::from(*flag),
                    Mapped::Decimal(n) => decimal_json(n.mantissa, n.scale),
                    Mapped::Setting(at) => match ctx.setting(*at) {
                        Some(Value::Text(text)) => serde_json::Value::from(&**text),
                        Some(Value::Int(n)) => serde_json::Value::from(*n),
                        Some(Value::Bool(flag)) => serde_json::Value::from(*flag),
                        Some(Value::Decimal(d)) => decimal_json(d.mantissa, d.scale),
                        // A setting nothing gives: the connection is
                        // misconfigured.
                        _ => return Verdict::Refused,
                    },
                };
                members.insert(name.clone(), json);
            }
            let text = serde_json::Value::Object(members).to_string();
            let Some((json, numbers)) = jadpo_value::json::parse(text.as_bytes()) else {
                return Verdict::Refused;
            };
            match crate::webhooks::read(program.json, number, &json, &numbers) {
                Ok(input) => Some(crate::email::left_out_when_none(input)),
                Err(_) => return Verdict::Refused,
            }
        }
        None => None,
    };
    let site = crate::provider::whole_site(plan.called);
    let calling = Calling {
        plan: program,
        site: Site {
            call: &site,
            functions: &crate::receiving::NoFunctions,
            at: 0,
        },
    };
    match crate::provider::call(ctx, calling, input).await {
        Done::Value(answer) => {
            if at(&answer, &plan.passed) != Some(&Value::Bool(true)) {
                return Verdict::Failed;
            }
            let Some(score) = &plan.score else {
                return Verdict::Passed;
            };
            let threshold = match &score.threshold {
                Mapped::Setting(number) => ctx.setting(*number).and_then(number_of),
                Mapped::Decimal(n) => Some((n.mantissa, n.scale)),
                Mapped::Int(n) => Some((i128::from(*n), 0)),
                _ => None,
            };
            let Some(threshold) = threshold else {
                return Verdict::Refused;
            };
            // An answer with no score, as a provider gives for a widget
            // that doesn't score, is decided by its verdict alone.
            match at(&answer, &score.at) {
                None | Some(Value::None) => Verdict::Passed,
                Some(given) => match number_of(given) {
                    Some(given) if at_least(given, threshold) => Verdict::Passed,
                    _ => Verdict::Failed,
                },
            }
        }
        Done::Failed(failure) if unreachable(&failure) => Verdict::Unreachable,
        Done::Failed(failure) if failure.code == "misconfigured" => Verdict::Refused,
        // The provider refused the request it was sent: the token didn't
        // pass.
        Done::Failed(_) => Verdict::Failed,
        Done::Fault(_) => Verdict::Refused,
    }
}

/// A decimal as JSON's number.
fn decimal_json(mantissa: i128, scale: u32) -> serde_json::Value {
    let text = jadpo_value::Decimal::new(mantissa, scale).to_string();
    serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
}

/// The value at `path`, by field names, in `value`.
fn at<'v>(value: &'v Value, path: &[String]) -> Option<&'v Value> {
    path.iter().try_fold(value, |at, name| match at {
        Value::Record(record) => record.get(name),
        _ => None,
    })
}

/// A number's mantissa and scale.
fn number_of(value: &Value) -> Option<(i128, u32)> {
    match value {
        Value::Int(n) => Some((i128::from(*n), 0)),
        Value::Decimal(d) => Some((d.mantissa, d.scale)),
        _ => None,
    }
}

/// Whether `given` is at least `threshold`, exactly.
fn at_least((a, a_scale): (i128, u32), (b, b_scale): (i128, u32)) -> bool {
    let scale = a_scale.max(b_scale);
    let widen = |n: i128, from: u32| {
        10i128
            .checked_pow(scale - from)
            .and_then(|factor| n.checked_mul(factor))
    };
    match (widen(a, a_scale), widen(b, b_scale)) {
        (Some(a), Some(b)) => a >= b,
        _ => false,
    }
}

// --- the local driver -----------------------------------------------------------

/// The local driver of development and tests (area 13, "Bot checks"):
/// every check passes, unless a test's `fakes: { bot_check: [...] }`
/// scripts its answers, taken in order by the checks its requests make.
/// Any other call through the connection, its package's own operations,
/// goes to `other`, the package's fake.
#[cfg(feature = "testing")]
pub struct LocalBotChecks {
    script: RefCell<VecDeque<Answer>>,
    /// Where the test scripted it, how many answers, and how many checks
    /// it was asked once scripted.
    usage: RefCell<Option<(Frame, usize, usize)>>,
    other: Option<Rc<dyn Capability>>,
}

#[cfg(feature = "testing")]
impl std::fmt::Debug for LocalBotChecks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalBotChecks")
            .field("scripted", &self.script.borrow().len())
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "testing")]
impl LocalBotChecks {
    /// Every check passes; any other call goes to `other`.
    pub fn new(other: Option<Rc<dyn Capability>>) -> LocalBotChecks {
        LocalBotChecks {
            script: RefCell::new(VecDeque::new()),
            usage: RefCell::new(None),
            other,
        }
    }

    /// How its script was used, as a test's `fakes:` reports a provider
    /// operation's: `bot_check`, where it was scripted, the answers and
    /// the checks.
    pub fn usage(&self) -> Option<crate::fakes::Usage> {
        self.usage
            .borrow()
            .map(|(from, scripted, called)| crate::fakes::Usage {
                operation: jadpo_std::bot_check::CAPABILITY.to_string(),
                from,
                scripted,
                called,
            })
    }
}

#[cfg(feature = "testing")]
impl Capability for LocalBotChecks {
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        if call.operation != CHECK {
            return match &self.other {
                Some(other) => other.call(call),
                None => Box::pin(async { Answer::Unavailable }),
            };
        }
        if let Some((_, _, called)) = self.usage.borrow_mut().as_mut() {
            *called += 1;
        }
        let answer = self
            .script
            .borrow_mut()
            .pop_front()
            .unwrap_or(Answer::Value(Value::Bool(true)));
        Box::pin(async move { answer })
    }

    fn source(&self) -> crate::capability::Source {
        crate::capability::Source::Fake
    }

    fn checks_bots(&self) -> bool {
        true
    }

    /// `passed` and `bot_check_failed` come as the words they are, and
    /// `unavailable` as a provider that can't be reached.
    fn script(&self, connection: &str, operation: &str, answer: Answer, from: Frame) -> bool {
        if operation != CHECK {
            return self
                .other
                .as_ref()
                .is_some_and(|other| other.script(connection, operation, answer, from));
        }
        let answer = match answer {
            Answer::Failed(word) if word == PASSED => Answer::Value(Value::Bool(true)),
            other => other,
        };
        self.script.borrow_mut().push_back(answer);
        let mut usage = self.usage.borrow_mut();
        match usage.as_mut() {
            Some((_, scripted, _)) => *scripted += 1,
            None => *usage = Some((from, 1, 0)),
        }
        true
    }

    fn requests(&self, connection: &str, operation: &str) -> Vec<Value> {
        self.other
            .as_ref()
            .map(|other| other.requests(connection, operation))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_score_is_compared_exactly_whatever_its_places() {
        assert!(at_least((5, 1), (5, 1)));
        assert!(at_least((7, 1), (50, 2)));
        assert!(!at_least((49, 2), (5, 1)));
        assert!(at_least((1, 0), (5, 1)));
        assert!(!at_least((0, 0), (1, 3)));
    }
}
