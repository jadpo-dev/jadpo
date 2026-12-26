//! A Matter connection's devices in a body (area 11, "Pairing Matter
//! devices" and "Devices and endpoints"; chunk MT3):
//!
//! - `home.devices.pair(code, label:)` starts pairing the device whose
//!   `Matter.SetupCode` is given and gives its `Matter.PairingId` at once;
//!   the device's `Matter.DeviceAdded`, or `Matter.PairingFailed`, follows.
//! - `home.devices.get(device_id)` gives a device's `Matter.Device`,
//!   failing `device_gone` for one no longer on the fabric.
//! - `home.devices.list()` gives a `Page<Matter.Device>`, newest first,
//!   `page:` the next.
//! - `home.devices.remove(device_id, forget:)` takes a device off the
//!   fabric and gives the `Matter.RemovalReason`, failing `device_gone`,
//!   and `unreachable` for one that doesn't answer unless `forget: true`.
//!
//! Each is an outside call, so only an action of a domain the connection
//! lists makes one; `get` and `list` read the events store alone and never
//! reach the network.

use jadpo_db::Ownership;
use jadpo_diag::{Diagnostic, rule};
use jadpo_std::RuleKey;
use jadpo_std::matter::{DEVICE, DEVICE_ID, DEVICE_LABEL, DevicesOp, PAIRING_ID, REMOVAL_REASON};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::ty::{Prim, Ty};
use super::facts::Reach;
use super::{Body, CallKind, Context, Fallible, node_key};

fn named(name: &str) -> Ty {
    Ty::Named(name.to_string())
}

impl Body<'_> {
    /// `connection.devices.<member>(...)` on the Matter connection
    /// `connection`.
    pub(super) fn devices_call(
        &mut self,
        member: &str,
        connection: &str,
        call: &ast::CallExpr,
        callee: &Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        let Some(op) = DevicesOp::from_name(member) else {
            let span = self.span(callee);
            let known = DevicesOp::ALL
                .iter()
                .map(|op| format!("`{}`", op.name()))
                .collect::<Vec<_>>();
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{connection}.devices` has no `{member}`"),
                )
                .at(span, "not a call on the devices")
                .reason(format!(
                    "A Matter connection's devices are paired, read, listed and removed with {}.",
                    crate::and_list(&known)
                ))
                .next(format!("Call one of {}", crate::or_list(&known))),
            );
            return failed(self);
        };
        let does = match op {
            DevicesOp::Pair => "pairs a device onto the fabric",
            DevicesOp::Get | DevicesOp::Make => "reads a device's record from the events store",
            DevicesOp::List => "reads the fabric's devices from the events store",
            DevicesOp::Remove => "takes a device off the fabric",
        };
        if self.context.is_pure() {
            let span = self.span(callee);
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::EFFECT_FUNCTION_PERSISTENCE,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "a Matter connection")
                .reason(format!(
                    "{who} is pure, and `{written}` {does}, outside the program; only an action calls a connection."
                ))
                .next(format!("Call `{written}` in an action, and pass in what it gives")),
            );
            return failed(self);
        }
        if self.context == Context::Test {
            let span = self.span(callee);
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(span, "a Matter connection")
                .reason(format!(
                    "`{written}` {does}; a test reaches the fabric through the application's actions (Testing)."
                ))
                .next("Call an action that does this"),
            );
            return failed(self);
        }
        let span = self.span(callee);
        if !self.reaches_matter(connection, span) {
            return failed(self);
        }
        let args = Self::arguments(call);
        // Each call's arguments: those in order, then those by name, each
        // optional.
        let (in_order, by_name): (&[Ty], &[(&str, Ty)]) = match op {
            DevicesOp::Pair => (
                &[Ty::Named(
                    jadpo_std::standard::security::MATTER_SETUP_CODE.to_string(),
                )],
                &[(
                    "label",
                    Ty::Nullable(Box::new(Ty::Named(DEVICE_LABEL.to_string()))),
                )],
            ),
            DevicesOp::Get | DevicesOp::Make => (&[Ty::Named(DEVICE_ID.to_string())], &[]),
            DevicesOp::List => (
                &[],
                &[("page", Ty::Nullable(Box::new(Ty::Prim(Prim::PageCursor))))],
            ),
            DevicesOp::Remove => (
                &[Ty::Named(DEVICE_ID.to_string())],
                &[("forget", Ty::Prim(Prim::Bool))],
            ),
        };
        let positional: Vec<&ast::Arg> = args.iter().filter(|arg| arg.name().is_none()).collect();
        let named_args: Vec<(String, &ast::Arg)> = args
            .iter()
            .filter_map(|arg| Some((Self::arg_name(arg)?, arg)))
            .collect();
        let unknown = named_args
            .iter()
            .find(|(name, _)| !by_name.iter().any(|(known, _)| known == name));
        let out_of_order = args
            .iter()
            .position(|arg| arg.name().is_some())
            .is_some_and(|first| args.iter().skip(first).any(|arg| arg.name().is_none()));
        if positional.len() != in_order.len() || unknown.is_some() || out_of_order {
            let at = self.arg_list_span(call);
            let takes = match op {
                DevicesOp::Pair => "the device's `Matter.SetupCode`, then `label:` if you name it",
                DevicesOp::Get | DevicesOp::Make => "the device's `Matter.DeviceId`",
                DevicesOp::List => "nothing, or `page:` for the next page",
                DevicesOp::Remove => {
                    "the device's `Matter.DeviceId`, then `forget:` if you give it"
                }
            };
            let example = match op {
                DevicesOp::Pair => format!("Write `{written}(pairing.code, label: pairing.label)`"),
                DevicesOp::Get | DevicesOp::Make => format!("Write `{written}(device_id)`"),
                DevicesOp::List => format!("Write `{written}()`"),
                DevicesOp::Remove => format!("Write `{written}(device_id)`"),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(format!("`{written}` takes {takes}."))
                .next(example),
            );
            return failed(self);
        }
        for (arg, ty) in positional.iter().zip(in_order) {
            if let Some(value) = arg.expr() {
                self.check(&value, ty);
            }
        }
        let mut forgets = false;
        for (name, arg) in &named_args {
            let Some((_, ty)) = by_name.iter().find(|(known, _)| known == name) else {
                continue;
            };
            if let Some(value) = arg.expr() {
                self.check(&value, ty);
                if name == "forget" {
                    forgets = matches!(&value, Expr::Literal(literal) if literal.syntax().text() == "true");
                }
            }
        }
        let key = node_key(call.syntax());
        let conditions: Vec<RuleKey> = match op {
            DevicesOp::Pair | DevicesOp::List => Vec::new(),
            DevicesOp::Get | DevicesOp::Make => vec![RuleKey::DeviceGone],
            // A device forgotten is never asked, so it can't be
            // unreachable (area 11, "Removing a device").
            DevicesOp::Remove if forgets => vec![RuleKey::DeviceGone],
            DevicesOp::Remove => vec![RuleKey::DeviceGone, RuleKey::Unreachable],
        };
        if !conditions.is_empty() {
            self.facts.constructions.insert(
                key,
                Fallible::Construction(
                    conditions
                        .iter()
                        .map(|condition| condition.word().to_string())
                        .collect(),
                ),
            );
        }
        let result = match op {
            DevicesOp::Pair => named(PAIRING_ID),
            DevicesOp::Get | DevicesOp::Make => named(DEVICE),
            DevicesOp::List => Ty::Opaque(super::expr::PAGE.to_string(), vec![named(DEVICE)]),
            DevicesOp::Remove => named(REMOVAL_REASON),
        };
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Devices(connection.to_string(), op),
        )
    }

    /// Whether the code being checked may call the Matter connection
    /// `connection`: only the domains its `domains:` lists do (area 11,
    /// "The connection"), so a new caller is a one-line change a reviewer
    /// sees.
    pub(super) fn reaches_matter(&mut self, connection: &str, span: jadpo_diag::Span) -> bool {
        let matter = crate::matter::matter_connections(self.db, self.project);
        let Some(found) = matter.named(connection) else {
            return true;
        };
        let caller = match self.ownership {
            Ownership::Domain(domain) => Some(domain.as_str()),
            _ => None,
        };
        if caller.is_some_and(|domain| found.domains.iter().any(|listed| listed == domain)) {
            return true;
        }
        let listed = crate::and_list(
            &found
                .domains
                .iter()
                .map(|domain| format!("`{domain}`"))
                .collect::<Vec<_>>(),
        );
        let (headline, next) = match caller {
            Some(domain) => (
                format!("`{domain}` calls `{connection}`, whose `domains:` doesn't list it"),
                format!(
                    "Add `{domain}` to `{connection}`'s `domains:` in `app.jadpo`, or call one of {listed}'s public actions instead"
                ),
            ),
            None => (
                format!("Code outside every domain calls `{connection}`"),
                format!("Call `{connection}` from an action of {listed}"),
            ),
        };
        let listed = if found.domains.is_empty() {
            "no domain".to_string()
        } else {
            listed
        };
        self.out.push(
            Diagnostic::new(&rule::CONNECTION_DOMAIN_NOT_LISTED, headline)
                .at(span, "not a listed domain")
                .reason(format!(
                    "A connection lists the domains whose actions may call it, so a new caller is a one-line change a reviewer sees; `{connection}` lists {listed}, and other domains go through their public actions."
                ))
                .next(next),
        );
        false
    }
}

/// The kind of failure a device's condition maps to (area 11, "Devices
/// and endpoints"): `device_gone` a `not_found`, `unreachable` an
/// `unavailable`; `None` for any other condition.
pub(super) fn condition_kind(condition: &str) -> Option<&'static str> {
    match RuleKey::from_word(condition)? {
        RuleKey::DeviceGone => Some("not_found"),
        RuleKey::Unreachable => Some("unavailable"),
        _ => None,
    }
}

/// What each of a device's conditions means, as a clause.
pub(super) fn conditions_clause(conditions: &[String]) -> String {
    let said: Vec<String> = conditions
        .iter()
        .map(|condition| match RuleKey::from_word(condition) {
            Some(RuleKey::DeviceGone) => {
                "the device may no longer be on the fabric (`device_gone`)".to_string()
            }
            Some(RuleKey::Unreachable) => "it may not answer (`unreachable`)".to_string(),
            _ => format!("`{condition}`"),
        })
        .collect();
    super::capital(&crate::and_list(&said))
}

/// `type.matter_endpoint_made`: code builds a `Matter.Endpoint` at `span`.
pub(super) fn endpoint_made(span: jadpo_diag::Span) -> Diagnostic {
    Diagnostic::new(
        &rule::TYPE_MATTER_ENDPOINT_MADE,
        format!("Only Jadpo makes a `{}`", jadpo_std::matter::ENDPOINT),
    )
    .at(span, "built from its parts")
    .reason("A `Matter.Endpoint` is the address a command goes to. Jadpo makes one for each part of a device it paired, in the device's record and in each event the device sends, so a command can only reach a device the app's records name; one built from a device id and a number could point anywhere.")
    .next("Read the endpoint from the device's record, `device.endpoints`, or from a record of yours that keeps one")
}
