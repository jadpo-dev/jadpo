//! A body's sites of areas 10, 11, 16 and 21 (roadmap chunk 8.1i;
//! docs/compiler-runtime.md §2.5, "Compiled code"): one entry point each,
//! which the interpreter and compiled code both call, so what a site does
//! is written once and only how each executor stops is its own.
//!
//! - [`files`]: a store's `put` and `read` (area 16), through the `files`
//!   capability.
//! - [`provider`]: a provider package's operation (area 11), and
//!   [`provider_maps`] and [`mapped`], how an `attempt` maps a failure of
//!   one, or of a package's action, by its code.
//! - [`documents_pdf`]: `documents.pdf` (area 16), through the
//!   `documents` capability.
//! - [`ai`]: `ai.generate`, `ai.stream`, `ai.embed` and `ai.embed_all`
//!   (area 21), each by its site as the plan decodes it ([`Asked`]).
//! - [`translate`], [`render_prompt`] and [`escape`]: a translation call
//!   (area 10), `prompts.render` (area 21), and a value an email's HTML
//!   template writes out (area 16).
//! - With the `testing` feature, a test's `fakes:` ([`fake`]), its
//!   `fakes: { ai: }` ([`ai_fake`]), `ai.<prompt>.requests`
//!   ([`ai_requests`]) and a provider operation's `.requests`
//!   ([`operation_requests`]) (area 13).
//!
//! Each gives a [`Called`], which each executor turns into the stop its
//! walker raises at the site.

use jadpo_std::RuleKey;
use jadpo_std::ai::{GenerateSite, StreamSite};
use jadpo_std::compiled::CallPlan;
use jadpo_std::embed::EmbedSite;
use jadpo_std::files::FilesOp;
use jadpo_std::provider::{CallSite, Called as Operation};
use jadpo_value::Value;

#[cfg(feature = "testing")]
use crate::capability::Answer;
use crate::provider::Functions;
use crate::{Ctx, Failure, Fault, FaultKind, Plan};

/// How a site's call ended: what each executor turns into its stop.
#[derive(Debug)]
pub enum Called {
    Value(Value),
    /// A condition the call's `attempt` maps (`storage_full`, an `ai`
    /// call's five), as a report names it, with `json.read`'s or an
    /// answer's last `DecodeProblem` for `malformed`.
    Broke {
        rule: RuleKey,
        written: String,
        problem: Option<Value>,
    },
    /// The operation's own failure, or what the runtime raises in its
    /// place: `unavailable`, `misconfigured`, `outcome_unknown`.
    Failed(Box<Failure>),
    Fault(Box<Fault>),
}

impl Called {
    fn fault(ctx: &mut Ctx<'_>, kind: FaultKind, at: u32) -> Called {
        Called::Fault(ctx.fault(kind, at))
    }

    fn defect(ctx: &mut Ctx<'_>, what: &str, at: u32) -> Called {
        Called::fault(ctx, FaultKind::Defect(what.to_string()), at)
    }

    /// A store that couldn't keep what the call wrote: `unavailable`, or
    /// a fault naming what it said.
    fn store(ctx: &mut Ctx<'_>, error: crate::StoreError, at: u32) -> Called {
        match error {
            crate::StoreError::Unavailable | crate::StoreError::ConcurrentChange => {
                Called::Failed(Box::new(crate::unavailable()))
            }
            other => Called::fault(
                ctx,
                FaultKind::Defect(crate::deployable::store_error(&other)),
                at,
            ),
        }
    }

    fn broke(rule: RuleKey, problem: Option<Value>) -> Called {
        Called::Broke {
            rule,
            written: rule.word().to_string(),
            problem,
        }
    }
}

// --- files ----------------------------------------------------------------------

/// `store.put(bytes, type)` or `store.read(file)` at site `at`, `store`
/// being connection `connection` (area 16, chunk 6.4b), through the
/// runtime's `files` capability: an outside call, which the seam refuses
/// once the action's transaction is open.
pub async fn files(
    ctx: &mut Ctx<'_>,
    connection: &str,
    op: FilesOp,
    args: &[Value],
    at: u32,
) -> Called {
    use crate::files::{self, Done};
    // The call's span names the site it is at (chunk 10.3c).
    ctx.at(at);
    let done = match (op, args) {
        // What a `GET` runs was proved to make no changing call (chunk G2).
        (FilesOp::Put, _) if ctx.running_read_only() => {
            Done::Fault(FaultKind::Defect(crate::boundary::READ_ONLY_CHANGE.into()))
        }
        (FilesOp::Put, [bytes, file_type]) => files::put(ctx, connection, bytes, file_type).await,
        (FilesOp::Read, [file]) => files::read_whole(ctx, file).await,
        _ => Done::Fault(FaultKind::Defect(format!(
            "`{connection}.{}` called with the wrong arguments",
            op.name()
        ))),
    };
    match done {
        Done::Value(value) => Called::Value(value),
        Done::Broke(rule) => Called::broke(rule, None),
        Done::Failed(failure) => Called::Failed(failure),
        Done::Fault(kind) => Called::fault(ctx, kind, at),
    }
}

// --- Matter devices ----------------------------------------------------------------

/// `home.devices.<op>(args)` at site `at`, `home` being Matter connection
/// `connection` (area 11, "Devices and endpoints"; chunk MT3): `pair`
/// and `remove` reach the devices, an outside call; `get` and `list` read
/// what is kept of them.
pub async fn matter(
    ctx: &mut Ctx<'_>,
    connection: &str,
    op: jadpo_std::matter::DevicesOp,
    args: &[Value],
    at: u32,
) -> Called {
    use crate::devices::Ended;
    ctx.at(at);
    match crate::devices::call(ctx, connection, op, args).await {
        Ended::Value(value) => Called::Value(value),
        Ended::Broke(rule) => Called::broke(rule, None),
        Ended::BadCursor => Called::Failed(ctx.fail(crate::invalid_cursor(), at)),
        Ended::Store(error) => Called::store(ctx, error, at),
        Ended::Defect(what) => Called::defect(ctx, &what, at),
        Ended::InTransaction => Called::fault(
            ctx,
            FaultKind::CallInTransaction(format!("{connection}.devices.{}", op.name())),
            at,
        ),
    }
}

/// A Matter cluster's command, write or read at site `at`, as `site`
/// says (area 11, "Commands, reads and writes"; chunk MT5): a condition
/// its `attempt` maps is the call's, and one it doesn't is a fault, never
/// passed on, as a provider's failure is.
pub async fn matter_call(
    ctx: &mut Ctx<'_>,
    site: &jadpo_std::matter::MatterCall,
    args: &[Value],
    at: u32,
) -> Called {
    use crate::commands::Ended;
    ctx.at(at);
    match crate::commands::call(ctx, site, args).await {
        Ended::Value(value) => Called::Value(value),
        Ended::Broke(rule) if site.call.mapped.iter().any(|word| word == rule.word()) => {
            Called::broke(rule, None)
        }
        Ended::Broke(rule) => Called::fault(
            ctx,
            FaultKind::Provider(format!(
                "`{}.{}` was refused with `{}`, which its call maps to nothing",
                site.connection,
                site.call.operation(),
                rule.word()
            )),
            at,
        ),
        Ended::Failed(failure) => Called::Failed(ctx.fail(*failure, at)),
        Ended::Store(error) => Called::store(ctx, error, at),
        Ended::Defect(what) => Called::defect(ctx, &what, at),
        Ended::InTransaction => Called::fault(
            ctx,
            FaultKind::CallInTransaction(format!("{}.{}", site.connection, site.call.operation())),
            at,
        ),
    }
}

/// `Entity.field_upload()` at site `at` (area 16, "Uploading"): a slot
/// for `plan`'s field, to whoever `plan`'s grants let ask, signed for the
/// next fifteen minutes. Nothing is asked of the store.
pub async fn upload_slot(
    ctx: &mut Ctx<'_>,
    plan: &jadpo_std::files::UploadPlan,
    at: u32,
) -> Called {
    if let Some(gate) = &plan.gate {
        match crate::admit(ctx, gate, at).await {
            crate::Stored::Value(_) => {}
            crate::Stored::Failed(failure) => return Called::Failed(failure),
            crate::Stored::Fault(fault) => return Called::Fault(fault),
            crate::Stored::Conflict { .. } => {
                return Called::defect(ctx, "a slot's grants that refused with a conflict", at);
            }
        }
    }
    let Some(id) = ctx.new_id() else {
        return Called::defect(ctx, "a slot's key with no randomness to make it", at);
    };
    let key = jadpo_std::files::key_for(&id);
    let now = ctx.env().clock.now();
    // A store with addresses of its own hears nothing before the bytes
    // land, so its file is recorded as held by none now, for the sweep to
    // find if it is never attached (area 16, "Uploading").
    if ctx
        .host()
        .capability(&plan.store)
        .is_some_and(|driver| driver.direct(&plan.store).is_some())
        && Box::pin(crate::files::keep_unheld(ctx, &plan.store, &key))
            .await
            .is_err()
    {
        return Called::Failed(Box::new(crate::Failure {
            frames: ctx.frames(),
            ..crate::unavailable()
        }));
    }
    match crate::http::uploads::slot_value(ctx.host(), plan, key, now) {
        Some(slot) => Called::Value(slot),
        None => Called::defect(ctx, "a slot for a store that signs nothing", at),
    }
}

// --- providers --------------------------------------------------------------------

/// `connection.resource.operation(input)` at site `at`, as `call` decodes
/// it (area 11, chunk 7.2c): the runtime makes the request from `plan`,
/// sends it through the capability seam and decodes the answer, the
/// package's own decoders and encoders run by `functions`, the executor,
/// at the site (chunk 7.2c2). A failure the operation declares is the
/// call's, for its `attempt` to map.
pub async fn provider(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    functions: &dyn Functions,
    call: &CallSite,
    mut args: Vec<Value>,
    at: u32,
) -> Called {
    use crate::provider::{self, Done};
    // The call's span names the site it is at (chunk 10.3c).
    ctx.at(at);
    // A call through a grant names its owner last (area 11, "Calling with
    // a grant"; chunk K12b).
    let through = match call.called {
        Operation::Operation(number) => plan
            .providers
            .and_then(|providers| providers.operations.get(number as usize))
            .and_then(|op| jadpo_std::connections::package(plan.connections, op.connection))
            .and_then(|connection| connection.credential),
        Operation::Own(_) => None,
    };
    let owner = match through.map(|credential| credential.source) {
        Some(jadpo_std::provider::CredentialSource::Grant { .. }) => match owner_taken(&mut args) {
            Some(owner) => Some(owner),
            None => return Called::defect(ctx, "a call through a grant naming no owner", at),
        },
        _ => None,
    };
    let input = args.into_iter().next();
    let calling = provider::Calling {
        plan,
        site: provider::Site {
            call,
            functions,
            at,
        },
    };
    match crate::boxed(|| provider::call_for(ctx, calling, input, owner)).await {
        Done::Value(value) => Called::Value(value),
        Done::Failed(failure) => Called::Failed(failure),
        Done::Fault(kind) => Called::fault(ctx, kind, at),
    }
}

/// Whether calls through the package connection `connection` act with an
/// OAuth grant (chunk K12b), so that a call of its package's action gives
/// the owner last, after the action's own arguments.
pub fn granted(plan: Plan<'_>, connection: &str) -> bool {
    jadpo_std::connections::named(plan.connections, connection)
        .and_then(|(at, _)| jadpo_std::connections::package(plan.connections, at))
        .and_then(|connection| connection.credential)
        .is_some_and(|credential| {
            matches!(
                credential.source,
                jadpo_std::provider::CredentialSource::Grant { .. }
            )
        })
}

/// The owner a call through a grant names, its last argument, taken off
/// `args`.
pub fn owner_taken(args: &mut Vec<Value>) -> Option<[u8; 16]> {
    args.pop().as_ref().and_then(crate::grant_calls::owner_of)
}

/// `connection.disconnect(on_behalf_of: id)` at site `at` (area 11,
/// "Disconnecting"; chunk K12b): the owner's grant ended in the action's
/// transaction, revoked at the provider once it commits.
pub async fn disconnect(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    connection: &str,
    args: &[Value],
    at: u32,
) -> Called {
    let Some((grant, owner)) = granted_to(plan, connection, args) else {
        return Called::defect(ctx, "a disconnection of a grant the plan doesn't have", at);
    };
    let Some(grant) = crate::grant_calls::Grant::of(grant.0, grant.1, owner) else {
        return Called::defect(ctx, "a disconnection of a grant the plan doesn't have", at);
    };
    match crate::grant_calls::disconnect(ctx, grant).await {
        Ok(()) => Called::Value(Value::Unit),
        Err(error) => Called::store(ctx, error, at),
    }
}

/// A test's fake grant on `connection` for the owner its fixture's value
/// names, `args`' one, given back as it was (area 13, "OAuth grants";
/// chunk K12b).
pub async fn fake_grant(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    connection: &str,
    args: &[Value],
    at: u32,
) -> Called {
    let Some((grant, owner)) = granted_to(plan, connection, args) else {
        return Called::defect(ctx, "a fake grant for no owner the plan has", at);
    };
    let Some(found) = crate::grant_calls::Grant::of(grant.0, grant.1, owner) else {
        return Called::defect(ctx, "a fake grant for no owner the plan has", at);
    };
    match crate::grant_calls::fake(ctx, found).await {
        Ok(()) => Called::Value(args.first().cloned().unwrap_or(Value::Unit)),
        Err(error) => Called::store(ctx, error, at),
    }
}

/// The grant connection `connection`, by its place among the grant
/// connections, and the owner `args`' last value names.
fn granted_to<'p>(
    plan: Plan<'p>,
    connection: &str,
    args: &[Value],
) -> Option<((&'p jadpo_std::http::GrantsPlan, u32), [u8; 16])> {
    let grants = plan.routes?.identity.as_ref()?.grants.as_ref()?;
    let at = grants
        .connections
        .iter()
        .position(|grant| grant.name == connection)?;
    let owner = crate::grant_calls::owner_of(args.last()?)?;
    Some(((grants, u32::try_from(at).ok()?), owner))
}

/// The key of the failure a provider call that ran out of time raises
/// ([`crate::provider::timed_out`]).
const TIMED_OUT: &str = "runtime timed_out";

/// The keys of the failures a call through a grant raises
/// ([`crate::provider::grant_missing`], [`crate::provider::grant_revoked`]).
const GRANT_MISSING: &str = "runtime grant_missing";
const GRANT_REVOKED: &str = "runtime grant_revoked";

/// Whether failure `key`, which a call of `call` gave, is one its
/// `attempt` maps by its code (area 11, chunk 7.2c): one its operation
/// declares, its package's, or `timed_out` (chunk 7.2c2). A package
/// action's own operation's (`Called::Own`) passes on as it is.
pub fn provider_maps(plan: Plan<'_>, call: &CallSite, key: &str) -> bool {
    let Operation::Operation(number) = call.called else {
        return false;
    };
    key == TIMED_OUT
        || key == GRANT_MISSING
        || key == GRANT_REVOKED
        || plan
            .providers
            .and_then(|providers| providers.operations.get(number as usize))
            .is_some_and(|op| op.failures.iter().any(|known| known == key))
}

/// The arm of an `attempt` that maps `failure`, a provider operation's or
/// a package action's, by its code, among `named`, each arm's code in the
/// order written; the fault naming `connection.operation` at the call's
/// site, `inner`, when none does: such a failure is never passed on.
pub fn mapped(
    ctx: &mut Ctx<'_>,
    named: &[Option<&str>],
    failure: &Failure,
    (connection, operation): (&str, &str),
    inner: u32,
) -> Result<u32, Box<Fault>> {
    let code = failure.code.as_str();
    match named.iter().position(|arm| *arm == Some(code)) {
        Some(at) => Ok(u32::try_from(at).unwrap_or(u32::MAX)),
        None => Err(ctx.fault(
            FaultKind::Provider(format!(
                "`{connection}.{operation}` was refused with `{code}`, which its call maps to nothing"
            )),
            inner,
        )),
    }
}

// --- documents ----------------------------------------------------------------------

/// `documents.pdf(document, locale:)` at site `at` (area 16, "Documents";
/// chunk C6b), given `html`, the HTML the document's template gave: the
/// PDF's `Bytes` through the connection `documents:` names, the package's
/// functions run by `functions`; `timed_out` for its `attempt` to map.
pub async fn documents_pdf(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    functions: &dyn Functions,
    html: &Value,
    at: u32,
) -> Called {
    use crate::documents::Rendered;
    // The call's span names the site it is at (chunk 10.3c).
    ctx.at(at);
    // Boxed, so an executor's frame that awaits it stays small.
    match Box::pin(crate::documents::pdf(ctx, plan, functions, html, at)).await {
        Rendered::Pdf(bytes) => Called::Value(bytes),
        Rendered::TimedOut => Called::broke(jadpo_std::RuleKey::TimedOut, None),
        Rendered::Failed(failure) => Called::Failed(failure),
        Rendered::Fault(kind) => Called::fault(ctx, kind, at),
    }
}

// --- models -------------------------------------------------------------------------

/// An `ai` call's site, as the plan decodes it: `None` in a program that
/// names no model.
#[derive(Clone, Copy, Debug)]
pub enum Asked<'s> {
    Generate(Option<&'s GenerateSite>),
    Stream(Option<&'s StreamSite>),
    Embed(Option<&'s EmbedSite>),
}

impl<'s> Asked<'s> {
    /// The `ai` call outside call `call` is; `None` for a provider's.
    pub fn of(call: &'s CallPlan) -> Option<Asked<'s>> {
        match call {
            CallPlan::Generate(site) => Some(Asked::Generate(Some(site))),
            CallPlan::Stream(site) => Some(Asked::Stream(Some(site))),
            CallPlan::Embed(site) => Some(Asked::Embed(Some(site))),
            CallPlan::Provider(_) | CallPlan::Matter(_) => None,
        }
    }
}

/// An `ai` call at site `at` (area 21): `ai.generate(prompt, as: T)`
/// (chunk 5.5v3), `ai.stream(prompt)` (chunk 5.5v6), `ai.embed(text, as:
/// V)` or `ai.embed_all(texts, as: V)` (chunk 5.5v4), with `given`, which
/// the runtime answers through the connection `ai:` names; a condition it
/// ends in is the call's, for its `attempt` to map.
pub async fn ai(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    asked: Asked<'_>,
    given: Value,
    at: u32,
) -> Called {
    use crate::ai::{Calling, Done};
    // The call's span names the site it is at (chunk 10.3c).
    ctx.at(at);
    let done = match asked {
        Asked::Generate(Some(site)) => {
            crate::ai::generate(ctx, Calling { plan, site }, given).await
        }
        Asked::Stream(Some(site)) => {
            crate::stream::stream(ctx, Calling { plan, site }, given).await
        }
        Asked::Embed(Some(site)) => crate::embed::embed(ctx, Calling { plan, site }, given).await,
        Asked::Generate(None) | Asked::Stream(None) => Done::Fault(FaultKind::Defect(
            "a model asked in a program that names none".into(),
        )),
        Asked::Embed(None) => Done::Fault(FaultKind::Defect(
            "an embedding asked in a program that names no model".into(),
        )),
    };
    match done {
        Done::Value(value) => Called::Value(value),
        Done::Broke { rule, problem } => Called::broke(rule, problem),
        Done::Failed(failure) => Called::Failed(failure),
        Done::Fault(kind) => Called::fault(ctx, kind, at),
    }
}

// --- translations, prompts and templates ------------------------------------------

/// `translations.<message>(locale, …)` at site `at` (area 10): the plan's
/// translation `key` written in the locale `values` starts with, from the
/// rest, in the order of its parameters.
pub fn translate(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    key: &str,
    values: &[Value],
    at: u32,
) -> Called {
    let Some((locale, rest)) = values.split_first() else {
        return Called::defect(ctx, "a translation without its locale", at);
    };
    let Some((_, entry)) = plan
        .translations
        .and_then(|translations| translations.entry(key))
    else {
        return Called::defect(ctx, "a translation key the plan doesn't have", at);
    };
    let Some(locales) = plan.locales else {
        return Called::defect(ctx, "a translation in a project with no locales", at);
    };
    match jadpo_value::present::translate(entry, locale, rest, locales) {
        Ok(text) => Called::Value(text),
        Err(fault) => Called::Fault(ctx.fault(fault.into(), at)),
    }
}

/// `prompts.render(prompt)` at site `at` (area 21): the prompt at place
/// `entry` among the plan's, its value `prompt`, as the messages a model
/// is sent, each field it writes given as its type's JSON, by `fields`,
/// each its number in the plan's JSON table.
pub fn render_prompt(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    entry: u32,
    fields: &[u32],
    prompt: &Value,
    at: u32,
) -> Called {
    let rendered = plan
        .prompts
        .and_then(|prompts| prompts.entries.get(entry as usize))
        .and_then(|entry| {
            jadpo_value::prompt::render(entry, prompt, &mut |place, value| {
                let number = fields.get(place)?;
                let codec = plan.json.codec_of(*number)?;
                Some(plan.json.codecs.write_value(codec, value))
            })
        });
    match rendered {
        Some(messages) => Called::Value(messages),
        None => Called::defect(ctx, "a prompt the plan can't render", at),
    }
}

/// A value an email's HTML template writes out at site `at` (area 16):
/// its text, escaped.
pub fn escape(ctx: &mut Ctx<'_>, value: &Value, at: u32) -> Called {
    match value {
        Value::Text(text) => Called::Value(Value::text(&jadpo_std::email::escape_html(text))),
        _ => Called::defect(ctx, "a template writing out something that isn't text", at),
    }
}

// --- a test's fakes -------------------------------------------------------------------

/// What a test's `fakes:` scripts a provider operation to answer (area 13;
/// chunk 7.2d), as written.
#[cfg(feature = "testing")]
#[derive(Clone, Debug, PartialEq)]
pub enum FakeAnswer {
    /// A value of the operation's output type.
    Value(Value),
    /// One of its package's failures, by its code.
    Failed(String),
    /// `unavailable` or `in_use`: it surely did nothing.
    Unavailable,
    /// `lost`: it went and no answer came back.
    Lost,
    Misconfigured,
}

/// A test's `fakes:` at site `at` giving the fake in connection
/// `connection`'s place the next answer to `operation` (area 13; chunk
/// 7.2d): a value, written as the provider sends it where the operation's
/// `output_at:` reads it, its package's encoders run by `functions`, so it
/// is read back through the operation's real decoding.
#[cfg(feature = "testing")]
pub fn fake(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    functions: &dyn Functions,
    (connection, operation): (&str, &str),
    answer: FakeAnswer,
    at: u32,
) -> Called {
    use crate::fakes::Script;
    // A store of files told to fail as a whole (area 13, "Files"): its
    // test's in-memory store answers so from now on.
    if operation == jadpo_std::files::WHOLE_STORE {
        ctx.at(at);
        let answer = match answer {
            FakeAnswer::Unavailable => Answer::Unavailable,
            FakeAnswer::Failed(code) => Answer::Failed(code),
            _ => return Called::defect(ctx, "a store of files told something it can't answer", at),
        };
        let Some(frame) = ctx.frames().first().copied() else {
            return Called::defect(ctx, "a store told to fail outside a test", at);
        };
        let told = ctx
            .host()
            .capability(connection)
            .is_some_and(|store| store.script(connection, operation, answer, frame));
        return if told {
            Called::Value(Value::Unit)
        } else {
            Called::defect(ctx, "a store of files no test's store stands in for", at)
        };
    }
    // The bot check's answers (area 13, "Bot checks"; chunk C5): its
    // test's local driver takes them in order.
    if operation == jadpo_std::bot_check::CHECK {
        ctx.at(at);
        let answer = match answer {
            FakeAnswer::Unavailable => Answer::Unavailable,
            FakeAnswer::Failed(word) => Answer::Failed(word),
            _ => return Called::defect(ctx, "a bot check told something it can't answer", at),
        };
        let Some(frame) = ctx.frames().first().copied() else {
            return Called::defect(ctx, "a bot check scripted outside a test", at);
        };
        let told = ctx.host().capability(connection).is_some_and(|driver| {
            driver.checks_bots() && driver.script(connection, operation, answer, frame)
        });
        return if told {
            Called::Value(Value::Unit)
        } else {
            Called::defect(ctx, "a bot check no test's local driver stands in for", at)
        };
    }
    // A Matter cluster's call, answered by its connection's fake as it
    // is scripted, a read's state as written (chunk MT5).
    if ctx
        .executor()
        .and_then(crate::fabric::connection)
        .is_some_and(|matter| matter == connection)
    {
        ctx.at(at);
        let answer = match answer {
            FakeAnswer::Value(value) => Answer::Value(value),
            FakeAnswer::Failed(code) => Answer::Failed(code),
            FakeAnswer::Lost => Answer::Unknown,
            FakeAnswer::Unavailable => Answer::Failed("unreachable".to_string()),
            FakeAnswer::Misconfigured => {
                return Called::defect(ctx, "a Matter call told something it can't answer", at);
            }
        };
        let Some(frame) = ctx.frames().first().copied() else {
            return Called::defect(ctx, "a Matter call scripted outside a test", at);
        };
        let told = ctx
            .host()
            .capability(connection)
            .is_some_and(|fake| fake.script(connection, operation, answer, frame));
        return if told {
            Called::Value(Value::Unit)
        } else {
            Called::defect(ctx, "a Matter call no test's fake stands in for", at)
        };
    }
    let given = match answer {
        FakeAnswer::Value(value) => Script::Value(value),
        FakeAnswer::Failed(code) => Script::Failed(code),
        FakeAnswer::Unavailable => Script::Unavailable,
        FakeAnswer::Lost => Script::Lost,
        FakeAnswer::Misconfigured => Script::Misconfigured,
    };
    ctx.at(at);
    let started = ctx.started();
    let Some(providers) = plan.providers(&started) else {
        return Called::defect(
            ctx,
            "a scripted answer in a program with no provider plan",
            at,
        );
    };
    match crate::fakes::script(
        ctx,
        &providers,
        (functions, at),
        (connection, operation),
        given,
    ) {
        Ok(()) => Called::Value(Value::Unit),
        Err(why) => Called::defect(ctx, why, at),
    }
}

/// What a test's `fakes: { ai.<prompt>: [...] }` scripts one attempt of a
/// model's call to answer (area 21, "Tests"; chunk 5.5v3), as written.
#[cfg(feature = "testing")]
#[derive(Clone, Debug, PartialEq)]
pub enum AiAnswer<'a> {
    /// A value of the call's `as:` type, with the number of that type in
    /// the plan's JSON table.
    Value(Value, Option<u32>),
    /// `raw("...")`'s text.
    Raw(Value),
    /// One of the call's failures, by its word.
    Failed(&'a str),
    /// `partial("...", <condition>)`: its text, and the condition's word.
    Partial(Value, &'a str),
    /// `recorded("<name>")`: the prompt's recording of that name.
    Recorded(&'a str),
}

/// A test's `fakes: { ai.<prompt>: }` at site `at` giving the `ai` fake
/// the next answer to prompt `prompt` (area 21; chunk 5.5v3): a value
/// written as its call's type's JSON, `raw(...)`'s text, a condition, or a
/// recording's answer with its placeholders filled; for an embedding,
/// one of its failures (chunk 5.5v4).
#[cfg(feature = "testing")]
pub fn ai_fake(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    prompt: &str,
    answer: AiAnswer<'_>,
    at: u32,
) -> Called {
    match ai_script(ctx, plan, prompt, answer, at) {
        Ok(()) => Called::Value(Value::Unit),
        Err(why) => Called::defect(ctx, why, at),
    }
}

#[cfg(feature = "testing")]
fn ai_script(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    prompt: &str,
    answer: AiAnswer<'_>,
    at: u32,
) -> Result<(), &'static str> {
    use crate::ai::Script;
    let started = ctx.started();
    let Some(ai) = plan.ai(&started) else {
        return Err("a model's scripted answer in a program that asks none");
    };
    // An embedding's failure (chunk 5.5v4).
    if prompt == jadpo_std::embed::OPERATION {
        let AiAnswer::Failed(word) = answer else {
            return Err("an embedding scripted with what isn't a failure");
        };
        let Some(rule) = RuleKey::from_word(word) else {
            return Err("a scripted failure an embedding has none of");
        };
        ctx.at(at);
        return crate::embed::script(ctx, &ai, rule);
    }
    let given = match answer {
        AiAnswer::Value(value, number) => {
            let Some(codec) = number.and_then(|number| ai.json.codec_of(number)) else {
                return Err("a scripted value with no codec");
            };
            let json = ai.json.codecs.write_value(codec, &value);
            // As the model sends it: a text answer as its text, a value
            // that isn't an object wrapped as a strict mode asks.
            match plan.generate_site(prompt) {
                Some(generate) => Script::Content(crate::ai::as_sent(&ai, generate, &json)),
                // A streamed prompt's text, as it is (chunk 5.5v6).
                None => match value {
                    Value::Text(text) => Script::Content(text.to_string()),
                    _ => return Err("a scripted value of a prompt no call asks"),
                },
            }
        }
        AiAnswer::Partial(value, word) => match (value, RuleKey::from_word(word)) {
            (Value::Text(text), Some(rule)) => Script::Partial(text.to_string(), rule),
            _ => return Err("`partial(...)` given no text or condition"),
        },
        AiAnswer::Raw(value) => match value {
            Value::Text(text) => Script::Content(text.to_string()),
            _ => return Err("`raw(...)` given no text"),
        },
        AiAnswer::Failed(word) => match RuleKey::from_word(word) {
            Some(rule) => Script::Condition(rule),
            None => return Err("a scripted failure `ai.generate` has none of"),
        },
        // The prompt's recording, its placeholders filled, sent as the
        // model sends an answer (chunk 5.5v4).
        AiAnswer::Recorded(name) => {
            let Some(generate) = plan.generate_site(prompt) else {
                return Err("a recorded answer of a prompt no call asks");
            };
            let Some(recording) = plan
                .testing()
                .prompt_recordings
                .iter()
                .find(|recording| recording.prompt == prompt && recording.name == name)
            else {
                return Err("a recording the plan doesn't have");
            };
            match crate::prompt_recordings::answer_at(
                ctx,
                &ai.json,
                generate.answer,
                &recording.text,
            ) {
                Some(json) => Script::Content(crate::ai::as_sent(&ai, generate, &json)),
                // One that keeps no answer, which its own test reports,
                // answers with nothing to decode.
                None => Script::Condition(RuleKey::Malformed),
            }
        }
    };
    ctx.at(at);
    crate::ai::script(ctx, &ai, prompt, given)
}

/// `ai.<prompt>.requests` at site `at` (area 21): the prompt values the
/// code asked prompt `prompt` with, as the `ai` fake kept them.
#[cfg(feature = "testing")]
pub fn ai_requests(ctx: &mut Ctx<'_>, plan: Plan<'_>, prompt: &str, at: u32) -> Called {
    let started = ctx.started();
    match plan.ai(&started) {
        Some(ai) => Called::Value(crate::ai::requests(ctx, &ai, prompt)),
        None => Called::defect(ctx, "`.requests` in a program that asks no model", at),
    }
}

/// `fixture_file("<name>", store: <connection>)` at a test's site `at`
/// (area 13, "Files"): the fixture file at the project-relative `path`
/// kept in the test's in-memory store for `connection`, of `FileType`
/// variant `file_type`, named `name`, as a stored `File`.
#[cfg(feature = "testing")]
pub fn fixture_file(
    ctx: &mut Ctx<'_>,
    (connection, path): (&str, &str),
    file_type: &str,
    name: &str,
    at: u32,
) -> Called {
    ctx.at(at);
    let kept = ctx
        .host()
        .capability(connection)
        .and_then(|store| store.fixture(connection, path, file_type, name));
    match kept {
        Some(Ok(file)) => Called::Value(file),
        Some(Err(why)) => Called::defect(ctx, &why, at),
        None => Called::defect(
            ctx,
            &format!("`fixture_file` found no test's store of files for `{connection}`"),
            at,
        ),
    }
}

/// `connection.resource.operation.requests` at a test's site (area 13,
/// "What the code sent"): the inputs the code sent the operation, as its
/// fake kept them.
#[cfg(feature = "testing")]
pub fn operation_requests(ctx: &mut Ctx<'_>, connection: &str, operation: &str) -> Called {
    let sent = ctx
        .host()
        .capability(connection)
        .map(|fake| fake.requests(connection, operation))
        .unwrap_or_default();
    Called::Value(Value::list(sent))
}
