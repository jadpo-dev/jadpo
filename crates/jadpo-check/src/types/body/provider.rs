//! A provider package's operation called through its connection (area
//! 11, "Calling"; chunk 7.2c): `couriers.bookings.create(request)` in an
//! action of a domain the connection's `domains:` lists, given the
//! operation's input and giving its output, its package failures mapped
//! at the call by `attempt` or `match` as a library function's are. It
//! leaves the process, so only an action calls it, before its first read
//! or write (area 6, "Outside calls hold no transaction"), which the
//! runtime holds it to as it runs.

use jadpo_db::Ownership;
use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use jadpo_diag::Span;

use super::super::ty::{Prim, Ty};
use super::facts::Reach;
use super::failing::Arm;
use super::{Body, CallKind, Context};

impl Body<'_> {
    /// `connection.resource.operation(input)` through the package
    /// connection `connection`.
    pub(super) fn provider_call(
        &mut self,
        connection: &crate::connections::PackageConnection,
        rest: &[String],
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
        // Reported where it is declared: the call reaches it, unchecked.
        let reported = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Provider {
                    connection: connection.name.clone(),
                    operation: rest.join("."),
                    fails: Vec::new(),
                    checked: false,
                    safe: true,
                    own: false,
                    action: None,
                },
            )
        };
        let span = self.span(callee);
        if self.context.is_pure() {
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::EFFECT_FUNCTION_PERSISTENCE,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "a provider's operation")
                .reason(format!(
                    "{who} is pure, and `{written}` calls a provider's API, outside the program; only an action calls a provider."
                ))
                .next(format!("Call `{written}` in an action, and pass in what it gives")),
            );
            return failed(self);
        }
        if self.context == Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(span, "a provider's operation")
                .reason(format!(
                    "`{written}` calls a provider's API; a test reaches a provider through the application's actions, with the provider faked (Testing)."
                ))
                .next("Call an action that makes this call"),
            );
            return failed(self);
        }
        // The disconnection's operation, `connection.disconnect(on_behalf_of:
        // id)` (area 11, "Disconnecting"; chunk K12b): a grant connection's
        // own, beside its package's operations and actions.
        if let [name] = rest
            && name == jadpo_std::http::GRANT_DISCONNECT
            && connection.grant.is_some()
        {
            return self.disconnect_call(connection, call, span, written);
        }
        // A package's action, `connection.action(input)` (chunk 7.6).
        if let [name] = rest
            && let Some(action) =
                crate::package_code::action(self.db, self.project, &connection.folder, name)
        {
            let action = action.clone();
            return self.package_action_call(connection, &action, call, callee, written);
        }
        let operations = crate::providers::operations(self.db, self.project);
        let found = match rest {
            [resource, name] => operations.find(&connection.folder, resource, name),
            _ => None,
        };
        let Some(operation) = found.cloned() else {
            // An operation that doesn't read is reported where it is
            // declared.
            if crate::providers::has_problems(self.db, self.project, &connection.folder) {
                return reported(self);
            }
            let mut known: Vec<String> = operations
                .of(&connection.folder)
                .filter(|operation| operation.public)
                .map(crate::providers::Operation::full_name)
                .collect();
            let actions: Vec<String> = crate::package_code::actions(self.db, self.project)
                .iter()
                .filter(|action| action.folder == connection.folder && action.public)
                .map(|action| action.name.clone())
                .collect();
            let what = if actions.is_empty() {
                "operation"
            } else {
                "operation or action"
            };
            known.extend(actions.iter().cloned());
            let asked = rest.join(".");
            let near = nearest(&asked, known.iter().map(String::as_str));
            let mut problem = Diagnostic::new(
                &rule::SEMANTIC_UNKNOWN_CALLEE,
                format!(
                    "`{}` has no {what} `{asked}`",
                    connection.name
                ),
            )
            .at(span.clone(), format!("no such {what}"))
            .reason(format!(
                "A connection to `{}` calls its package's public operations as `{}.<resource>.<operation>(...)`{}{}.",
                connection.package,
                connection.name,
                if actions.is_empty() {
                    String::new()
                } else {
                    format!(" and its public actions as `{}.<action>(...)`", connection.name)
                },
                if known.is_empty() {
                    ", and it has none".to_string()
                } else {
                    format!(
                        ": {}",
                        crate::and_list(
                            &known
                                .iter()
                                .map(|name| format!("`{name}`"))
                                .collect::<Vec<_>>()
                        )
                    )
                }
            ));
            problem = match near {
                Some(near) => problem
                    .next(format!("Call `{}.{near}` instead", connection.name))
                    .edit(span, format!("{}.{near}", connection.name)),
                None => problem.next(format!(
                    "Call one of `{}`'s operations, or add `{asked}` to the package's `resources/`",
                    connection.package
                )),
            };
            self.out.push(problem);
            return failed(self);
        };
        if !operation.public {
            self.out.push(
                Diagnostic::new(
                    &rule::PACKAGE_NOT_PUBLIC,
                    format!(
                        "`{}`'s resource `{}` isn't public",
                        connection.package, operation.resource
                    ),
                )
                .at(span, "not part of the package's API")
                .reason(
                    "A connection calls a package's public resources; one without `public` is reached only by the package's own actions, subscribers and polls, and may change between versions."
                )
                .next(format!(
                    "Mark `resource {}` `public` in the package, or call what it offers instead",
                    operation.resource
                )),
            );
            return failed(self);
        }
        if !self.may_reach(connection, span.clone(), written) {
            return failed(self);
        }
        if connection.grant.is_some()
            && !self.grant_call(connection, Some(&operation), call, span, written)
        {
            return failed(self);
        }
        if !self.operation_input(&operation, call, written, connection.grant.is_some()) {
            return failed(self);
        }
        // What goes out, whether it ends up in the body, the path or the
        // query string, is all from the input (area 19, "Where a secret
        // can go").
        if let Some((ty, input)) = &operation.input {
            for kept in super::super::secrets::KEPT_FROM_PROVIDERS {
                if super::super::secrets::holds(self.table, ty, kept) {
                    let span = self.span(callee);
                    self.out.push(super::super::secrets::sent_to_provider(
                        written, input, kept, span,
                    ));
                }
            }
        }
        let result = match &operation.output {
            Ty::Prim(Prim::Unit) => Ty::Prim(Prim::Unit),
            other => other.clone(),
        };
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Provider {
                connection: connection.name.clone(),
                operation: operation.full_name(),
                fails: operation.failures.clone(),
                checked: true,
                safe: operation.safe_to_repeat(),
                own: false,
                action: None,
            },
        )
    }

    /// Whether `call` gives `operation` its input: one value of the
    /// package's type, without a name, or nothing when it takes none. The
    /// value is checked against it.
    fn operation_input(
        &mut self,
        operation: &crate::providers::Operation,
        call: &ast::CallExpr,
        written: &str,
        grant: bool,
    ) -> bool {
        // A grant's `on_behalf_of:` names whose grant it uses, beside the
        // input (checked by `grant_call`).
        let args: Vec<ast::Arg> = Self::arguments(call)
            .into_iter()
            .filter(|arg| {
                !grant
                    || arg
                        .name()
                        .and_then(|name| name.ident_token())
                        .is_none_or(|token| token.text() != jadpo_std::http::ON_BEHALF_OF)
            })
            .collect();
        let takes = operation.input.is_some() as usize;
        if args.len() != takes || args.iter().any(|arg| arg.name().is_some()) {
            let at = self.arg_list_span(call);
            let what = match &operation.input {
                Some((_, input)) => format!("one `{input}`"),
                None => "nothing".to_string(),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {what}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(format!(
                    "A provider's operation takes its input as one value of the package's type, without a name{}.",
                    if takes == 0 { ", and this one takes none" } else { "" }
                ))
                .next(match &operation.input {
                    Some((_, input)) => format!("Build a `{input} {{ ... }}` and pass it: `{written}(request)`"),
                    None => format!("Write `{written}()`"),
                }),
            );
            self.args_only(call);
            return false;
        }
        if let (Some((ty, _)), Some(value)) =
            (&operation.input, args.first().and_then(ast::Arg::expr))
        {
            self.check(&value, ty);
        }
        true
    }

    /// `resource.operation(input)` in a provider package's own code (area
    /// 11, "What package code may do"; chunk 7.6): its operation, public
    /// or not, called by a package action through whichever connection
    /// the app called that action through. Its failures are the
    /// package's own, so they pass on to the action's `fails` as a
    /// library function's do.
    pub(super) fn own_operation_call(
        &mut self,
        folder: &str,
        resource: &str,
        rest: &[String],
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
        let span = self.span(callee);
        if self.context.is_pure() || self.context == Context::Test {
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::EFFECT_FUNCTION_PERSISTENCE,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "the provider's operation")
                .reason(format!(
                    "`{written}` calls the provider's API, outside the program; in a package only an action calls it, and a test reaches it through the app's actions with the provider faked."
                ))
                .next(format!("Call `{written}` in one of the package's actions")),
            );
            return failed(self);
        }
        let operations = crate::providers::operations(self.db, self.project);
        let found = match rest {
            [name] => operations.find(folder, resource, name),
            _ => None,
        };
        let Some(operation) = found.cloned() else {
            if crate::providers::has_problems(self.db, self.project, folder) {
                self.args_only(call);
                return (
                    Ty::Error,
                    CallKind::Effect(written.to_string()),
                    Reach::Provider {
                        connection: String::new(),
                        operation: format!("{resource}.{}", rest.join(".")),
                        fails: Vec::new(),
                        checked: false,
                        safe: true,
                        own: true,
                        action: None,
                    },
                );
            }
            let known: Vec<String> = operations
                .of(folder)
                .filter(|operation| operation.resource == resource)
                .map(|operation| operation.name.clone())
                .collect();
            let asked = rest.join(".");
            let near = nearest(&asked, known.iter().map(String::as_str));
            let mut problem = Diagnostic::new(
                &rule::SEMANTIC_UNKNOWN_CALLEE,
                format!("Resource `{resource}` has no operation `{asked}`"),
            )
            .at(span.clone(), "no such operation")
            .reason(format!(
                "A package's action calls its own operations as `<resource>.<operation>(...)`; `{resource}` has {}.",
                if known.is_empty() {
                    "none".to_string()
                } else {
                    crate::and_list(&known.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>())
                }
            ));
            problem = match near {
                Some(near) => problem
                    .next(format!("Call `{resource}.{near}` instead"))
                    .edit(span, format!("{resource}.{near}")),
                None => problem.next(format!("Add `{asked}` to resource `{resource}`")),
            };
            self.out.push(problem);
            return failed(self);
        };
        if !self.operation_input(&operation, call, written, false) {
            return (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            );
        }
        (
            operation.output.clone(),
            CallKind::Effect(written.to_string()),
            Reach::Provider {
                connection: String::new(),
                operation: operation.full_name(),
                fails: operation.failures.clone(),
                checked: true,
                safe: operation.safe_to_repeat(),
                own: true,
                action: None,
            },
        )
    }

    /// `connection.action(...)`: a provider package's action called
    /// through its connection (area 11, "What package code may do"; chunk
    /// 7.6), only a `public` one, from an action of a listed domain. Its
    /// package failures are mapped at the call as an operation's are.
    fn package_action_call(
        &mut self,
        connection: &crate::connections::PackageConnection,
        action: &crate::package_code::PackageAction,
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
        let span = self.span(callee);
        if !action.public {
            self.out.push(
                Diagnostic::new(
                    &rule::PACKAGE_NOT_PUBLIC,
                    format!(
                        "`{}`'s action `{}` isn't public",
                        connection.package, action.name
                    ),
                )
                .at(span, "not part of the package's API")
                .reason(
                    "A connection calls a package's public actions; one without `public` is run only by the package's own subscribers and polls, and may change between versions."
                )
                .next(format!(
                    "Mark `action {}` `public` in the package, or call what it offers instead",
                    action.name
                )),
            );
            return failed(self);
        }
        if !self.may_reach(connection, span.clone(), written) {
            return failed(self);
        }
        if connection.grant.is_some() && !self.grant_call(connection, None, call, span, written) {
            return failed(self);
        }
        let Some(sig) = self.calls.signature(&action.canonical).cloned() else {
            return failed(self);
        };
        let given: Vec<ast::Arg> = Self::arguments(call)
            .into_iter()
            .filter(|arg| {
                connection.grant.is_none()
                    || arg
                        .name()
                        .and_then(|name| name.ident_token())
                        .is_none_or(|token| token.text() != jadpo_std::http::ON_BEHALF_OF)
            })
            .collect();
        self.args_given(&sig, given, call, written);
        // The secret is the app's to answer for here, where the app hands
        // it over, since a package signs nothing off for the apps that
        // install it (area 19, "Where a secret can go").
        for kept in super::super::secrets::KEPT_FROM_PROVIDERS {
            if let Some((_, param)) = sig
                .params
                .iter()
                .find(|(_, ty)| super::super::secrets::holds(self.table, ty, kept))
                && crate::types::outside::sends_out(self.db, self.project, &action.canonical, kept)
            {
                let span = self.span(callee);
                self.out.push(super::super::secrets::sent_to_provider(
                    written,
                    &param.to_string(),
                    kept,
                    span,
                ));
            }
        }
        (
            sig.result.clone(),
            CallKind::Effect(written.to_string()),
            Reach::Provider {
                connection: connection.name.clone(),
                operation: action.name.clone(),
                fails: sig.fails.clone(),
                checked: true,
                // Its calls are several, or may be: one that gets no answer
                // in time may have acted.
                safe: false,
                own: false,
                action: Some(action.canonical.clone()),
            },
        )
    }

    /// `emit` in a package's action: never in a `public` one, which the
    /// app calls, since a package emits only about the outside world, and
    /// never one of the events its webhooks bring, which only its provider
    /// sends; one without `public` is run by the package's own
    /// subscribers (chunk 7.6b). Whether the `emit` is checked on as any
    /// action's is.
    pub(super) fn package_emits(&mut self, folder: &str, emit: &ast::EmitStmt) -> bool {
        let action = self.action.clone().unwrap_or_default();
        let bare = action.rsplit('.').next().unwrap_or_default().to_string();
        let public = crate::package_code::action(self.db, self.project, folder, &bare)
            .is_some_and(|found| found.public);
        let event = crate::package_code::emitted_name(emit).unwrap_or_default();
        let span = self.span(emit);
        if public {
            self.out.push(
                Diagnostic::new(
                    &rule::PACKAGE_ACTION_INVALID,
                    format!("`{bare}` is public and emits `{event}`"),
                )
                .at(span, "emitted when the app calls it")
                .reason("A package emits only about the outside world: its webhooks, what its own subscribers make of them, and its polls, never as a side effect of the app calling it. The app's own action emits there, where a reviewer sees it.")
                .next(format!(
                    "Remove the `emit` and let the app's action emit its own event, or take `public` off `{bare}` and run it from one of the package's subscribers"
                )),
            );
            return false;
        }
        let webhook = crate::webhooks::package_events(self.db, self.project)
            .of
            .get(folder)
            .is_some_and(|events| events.iter().any(|known| known.name == event));
        if webhook {
            let provider = match self.ownership {
                Ownership::Package(home) => format!("`{}`", home.versioned()),
                _ => "its provider".to_string(),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::PACKAGE_ACTION_INVALID,
                    format!("`{bare}` emits `{event}`, which {provider}'s webhooks bring"),
                )
                .at(span, "a webhook's event")
                .reason("An event with `wire_name:` is one the provider sends, received through a connection's webhook and checked by its signature; a package's action emits its own events, declared without `wire_name:`, for what it makes of them.")
                .next(format!(
                    "Declare an event of the package's own for what `{bare}` found, without `wire_name:`, and emit that"
                )),
            );
            return false;
        }
        true
    }

    /// A package's action calling one of its package's actions: refused,
    /// since what a package action does in order is one way through it
    /// (chunk 7.6).
    pub(super) fn package_calls_action(&mut self, span: Span, called: &str) {
        let caller = self.action.clone().unwrap_or_default();
        self.out.push(
            Diagnostic::new(
                &rule::PACKAGE_ACTION_INVALID,
                format!("`{caller}` calls the package's action `{called}`"),
            )
            .at(span, "another action")
            .reason("A package's action calls only its own API: its operations, in any order, and its pure functions. The steps it makes are one way through it, which a retry replays in order.")
            .next(format!(
                "Make `{called}`'s calls here, or move what both share to a function"
            )),
        );
    }

    /// A package's code calling one of the app's sign-in operations
    /// (`sessions.end()`, `magic_links.request(...)`): refused, since a
    /// package acts on its own API, never on who is signed in.
    pub(super) fn package_signs_in(&mut self, span: Span, written: &str) {
        let caller = match &self.action {
            Some(action) => format!("`{action}`"),
            None => "A package's code".to_string(),
        };
        self.out.push(
            Diagnostic::new(
                &rule::PACKAGE_ACTION_INVALID,
                format!("{caller} calls the app's sign-in operation `{written}`"),
            )
            .at(span, "the app's sign-in")
            .reason("A package acts on its own API, never on the app: it can't start, end or revoke anyone's session, token or sign-in link. Only the app's own actions do, where a reviewer sees them.")
            .next(format!(
                "Call `{written}` in the app's action that calls the package"
            )),
        );
    }

    /// A call through a connection whose credential is an OAuth grant
    /// (area 11, "Calling with a grant"; chunks K12 and K12b): the
    /// operation's `scope:` one the connection's `scopes:` asks for, and
    /// `on_behalf_of:` naming whose grant it uses, an `id` of the owner's
    /// entity. Whether the call may go on to be checked as any other.
    pub(super) fn grant_call(
        &mut self,
        connection: &crate::connections::PackageConnection,
        operation: Option<&crate::providers::Operation>,
        call: &ast::CallExpr,
        span: Span,
        written: &str,
    ) -> bool {
        let Some(grant) = &connection.grant else {
            return true;
        };
        if let Some(operation) = operation
            && let Some(scope) = &operation.scope
            && !grant.scopes.iter().any(|asked| asked == scope)
        {
            let asked = crate::and_list(
                &grant
                    .scopes
                    .iter()
                    .map(|scope| format!("`{scope}`"))
                    .collect::<Vec<_>>(),
            );
            self.out.push(
                Diagnostic::new(
                    &rule::CONNECTION_SCOPE_NOT_REQUESTED,
                    format!(
                        "`{written}` needs the scope `{scope}`, which `{}` doesn't ask for",
                        connection.name
                    ),
                )
                .at(span.clone(), format!("needs `{scope}`"))
                .reason(format!(
                    "An owner's grant allows only the scopes they consented to, which are the connection's `scopes:`, {asked}; the provider would refuse this call with every grant `{}` holds.",
                    connection.name
                ))
                .next(format!(
                    "Add `\"{scope}\"` to `{}`'s `scopes:` in `app.jadpo`, which asks every owner for it when they next connect, or call an operation those scopes allow",
                    connection.name
                )),
            );
            // Whose grant it uses matters once the call can be made.
            return false;
        }
        let owner = grant.owner.as_deref().unwrap_or("Owner");
        match Self::on_behalf_of(call) {
            None => {
                self.out.push(
                    Diagnostic::new(
                        &rule::CONNECTION_ON_BEHALF_OF_MISSING,
                        format!("`{written}` doesn't say whose grant it uses"),
                    )
                    .at(span, "no `on_behalf_of:`")
                    .reason(format!(
                        "`{}` acts at the provider with one owner's grant at a time, and nothing else says which: not the caller, since a schedule or a subscriber has none, and an action may act for someone other than who called it.",
                        connection.name
                    ))
                    .next(format!(
                        "Name the `{owner}` whose grant the call uses: `{written}(..., on_behalf_of: <{owner}.id>)`"
                    )),
                );
                false
            }
            Some(arg) => {
                // An `id` of the owner's entity, which the grant is kept by.
                if let Some(value) = arg.expr() {
                    let expected = Ty::Field(owner.to_string(), vec!["id".to_string()]);
                    self.check(&value, &expected);
                }
                self.facts
                    .grant_calls
                    .insert(super::node_key(call.syntax()));
                true
            }
        }
    }

    /// `connection.disconnect(on_behalf_of: id)`: ends the owner's grant
    /// in the action's transaction, as the generated disconnection does,
    /// its revocation sent once it commits. It takes nothing else and gives
    /// nothing, whether or not there was a grant.
    fn disconnect_call(
        &mut self,
        connection: &crate::connections::PackageConnection,
        call: &ast::CallExpr,
        span: Span,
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
        if !self.may_reach(connection, span.clone(), written) {
            return failed(self);
        }
        if !self.grant_call(connection, None, call, span, written) {
            return failed(self);
        }
        let extra: Vec<ast::Arg> = Self::arguments(call)
            .into_iter()
            .filter(|arg| {
                arg.name()
                    .and_then(|name| name.ident_token())
                    .is_none_or(|token| token.text() != jadpo_std::http::ON_BEHALF_OF)
            })
            .collect();
        if !extra.is_empty() {
            let at = self.arg_list_span(call);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes only `on_behalf_of:`"),
                )
                .at(at, format!("{} more given", extra.len()))
                .reason("Disconnecting ends one owner's grant, named by `on_behalf_of:`; nothing else says anything about it.")
                .next(format!("Write `{written}(on_behalf_of: <id>)`")),
            );
            for arg in extra {
                if let Some(value) = arg.expr() {
                    self.infer(&value);
                }
            }
            return (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            );
        }
        (
            Ty::Prim(Prim::Unit),
            CallKind::Effect(written.to_string()),
            Reach::GrantDisconnect(connection.name.clone()),
        )
    }

    /// The `on_behalf_of:` argument of `call`, if it has one.
    pub(super) fn on_behalf_of(call: &ast::CallExpr) -> Option<ast::Arg> {
        Self::arguments(call).into_iter().find(|arg| {
            arg.name()
                .and_then(|name| name.ident_token())
                .is_some_and(|token| token.text() == jadpo_std::http::ON_BEHALF_OF)
        })
    }

    /// Whether `inner`, an `attempt`'s call, is a provider's operation
    /// called through a grant connection.
    #[inline(never)]
    pub(super) fn through_grant(&self, inner: &Expr) -> bool {
        match inner {
            Expr::CallExpr(call) => match self.facts.reaches.get(&super::node_key(call.syntax())) {
                Some(Reach::Provider {
                    connection,
                    own: false,
                    ..
                }) => self.grant_connection(connection),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether `connection` is a package connection whose credential is an
    /// OAuth grant.
    pub(super) fn grant_connection(&self, connection: &str) -> bool {
        crate::connections::package_connections(self.db, self.project)
            .connections
            .iter()
            .any(|found| found.name == connection && found.grant.is_some())
    }

    /// Whether this action may call through `connection`: it is in a
    /// domain the connection lists, and the package driver sends what the
    /// package needs.
    fn may_reach(
        &mut self,
        connection: &crate::connections::PackageConnection,
        span: Span,
        written: &str,
    ) -> bool {
        // Only the domains the connection lists call it (area 11, question
        // 18): a new caller is a one-line change a reviewer sees.
        let caller = match self.ownership {
            Ownership::Domain(domain) => Some(domain.as_str()),
            _ => None,
        };
        if !caller.is_some_and(|domain| connection.domains.iter().any(|listed| listed == domain)) {
            let listed = crate::and_list(
                &connection
                    .domains
                    .iter()
                    .map(|domain| format!("`{domain}`"))
                    .collect::<Vec<_>>(),
            );
            let (headline, next) = match caller {
                Some(domain) => (
                    format!(
                        "`{domain}` calls `{}`, whose `domains:` doesn't list it",
                        connection.name
                    ),
                    format!(
                        "Add `{domain}` to `{}`'s `domains:` in `app.jadpo`, or call one of {listed}'s public actions instead",
                        connection.name
                    ),
                ),
                None => (
                    format!("Code outside every domain calls `{}`", connection.name),
                    format!("Call `{written}` from an action of {listed}"),
                ),
            };
            self.out.push(
                Diagnostic::new(&rule::CONNECTION_DOMAIN_NOT_LISTED, headline)
                    .at(span, "not a listed domain")
                    .reason(format!(
                        "A connection lists the domains whose actions may call it, so a new caller is a one-line change a reviewer sees; `{}` lists {listed}, and other domains go through their public actions.",
                        connection.name
                    ))
                    .next(next),
            );
            return false;
        }
        true
    }

    /// An `attempt`'s arms on a provider's operation (area 11, "Calling"):
    /// each keyed by the code of one of its package's failures, mapping it
    /// to the app's own failure of the same kind, kept as that failure's
    /// cause. A failure no arm maps is a fault when it comes, so nothing
    /// is passed on. Gives each code with the failure it maps to.
    pub(super) fn provider_arms(
        &mut self,
        arms: &[Arm],
        names: &[String],
        inner: &Expr,
        written: &str,
        span: Span,
    ) -> Vec<(Option<String>, String)> {
        let safe = matches!(inner, Expr::CallExpr(call) if matches!(
            self.facts.reaches.get(&super::node_key(call.syntax())),
            Some(Reach::Provider { safe: true, .. })
        ));
        // A call through a grant raises `grant_missing` and `grant_revoked`
        // (area 11, "Calling with a grant"; chunk K12b).
        let grant = self.through_grant(inner);
        let codes: Vec<(String, String, Option<String>)> = names
            .iter()
            .filter_map(|name| {
                let info = self.failures.failure_info(name)?;
                Some((info.code.clone(), name.clone(), info.kind.clone()))
            })
            .collect();
        let mut mapped = Vec::new();
        for arm in arms {
            let failure = arm
                .value
                .as_ref()
                .and_then(|value| self.failure_given(value));
            if arm.key == "invalid" {
                self.invalid_outside_construction(arm, inner, written);
                continue;
            }
            // No answer in time, from an operation safe to send again, is
            // the runtime's `timed_out`, which the call may map to the
            // app's own `unavailable` failure (area 11, "Calling"; chunk
            // 7.2c2).
            if arm.key == TIMED_OUT {
                if let Some(failure) = self.timed_out_arm(arm, failure, safe, written) {
                    self.leave_mapped(&failure, span.clone());
                    mapped.push((Some(TIMED_OUT.to_string()), failure));
                }
                continue;
            }
            // The owner has no grant, or its grant can act no longer: the
            // app's own failure, of whatever kind it says (area 11,
            // "Calling with a grant").
            if grant
                && (arm.key == jadpo_std::http::GRANT_MISSING
                    || arm.key == jadpo_std::http::GRANT_REVOKED_CONDITION)
            {
                match failure {
                    Some(failure) => {
                        self.leave_mapped(&failure, span.clone());
                        mapped.push((Some(arm.key.clone()), failure));
                    }
                    None => self.flow.open = true,
                }
                continue;
            }
            let Some((code, package_failure, kind)) =
                codes.iter().find(|(code, ..)| *code == arm.key).cloned()
            else {
                self.flow.open = true;
                let mut known: Vec<String> = codes.iter().map(|(code, ..)| code.clone()).collect();
                if grant {
                    known.push(jadpo_std::http::GRANT_MISSING.to_string());
                    known.push(jadpo_std::http::GRANT_REVOKED_CONDITION.to_string());
                }
                let near = nearest(&arm.key, known.iter().map(String::as_str));
                let listed = crate::and_list(
                    &known
                        .iter()
                        .map(|code| format!("`{code}:`"))
                        .collect::<Vec<_>>(),
                );
                let mut problem = Diagnostic::new(
                    &rule::FAILURE_UNKNOWN_MAPPING,
                    format!("`{written}` has no `{}:` condition to map", arm.key),
                )
                .at(arm.key_span.clone(), "not one of its failures")
                .reason(format!(
                    "A provider's operation is mapped at the call by the codes of the package failures its `failures:` lists{}.",
                    if known.is_empty() {
                        ", and it lists none".to_string()
                    } else {
                        format!(": {listed}")
                    }
                ));
                problem = match near {
                    Some(near) => problem
                        .next(format!("Use `{near}:` instead of `{}:`", arm.key))
                        .edit(arm.key_span.clone(), near),
                    None => problem.next(format!("Remove `{}: ...`", arm.key)),
                };
                self.out.push(problem);
                continue;
            };
            let Some(failure) = failure else {
                self.flow.open = true;
                continue;
            };
            let theirs = self
                .failures
                .failure_info(&failure)
                .and_then(|info| info.kind.clone());
            if let (Some(kind), Some(theirs)) = (&kind, &theirs)
                && kind != theirs
            {
                let at = arm
                    .value
                    .as_ref()
                    .map_or_else(|| arm.key_span.clone(), |value| self.span(value));
                let a = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
                    "an"
                } else {
                    "a"
                };
                self.out.push(
                    Diagnostic::new(
                        &rule::FAILURE_MAPPING_KIND,
                        format!("`{code}:` needs {a} `{kind}` failure, and `{failure}` is `{theirs}`"),
                    )
                    .at(at, format!("kind `{theirs}`"))
                    .reason(format!(
                        "`{code}:` is `{package_failure}`, {a} `{kind}` failure, so the app's failure it is mapped to is `{kind}` too, and the client gets the status that means."
                    ))
                    .next(format!(
                        "Name {a} `{kind}` failure here, or make `{failure}`'s kind `FailureKind.{kind}`"
                    )),
                );
            }
            self.leave_mapped(&failure, span.clone());
            mapped.push((Some(code), failure));
        }
        mapped
    }

    /// `timed_out: Failure` on a provider's operation: only on one safe to
    /// send again, and to an `unavailable` failure. Gives the failure it
    /// maps to.
    fn timed_out_arm(
        &mut self,
        arm: &Arm,
        failure: Option<String>,
        safe: bool,
        written: &str,
    ) -> Option<String> {
        if !safe {
            self.flow.open = true;
            self.out.push(
                Diagnostic::new(
                    &rule::FAILURE_UNKNOWN_MAPPING,
                    format!("`{written}` can't map `timed_out:`"),
                )
                .at(arm.key_span.clone(), "it changes something, with no key")
                .reason("Only an operation safe to send again, one that changes nothing or is `idempotent: true`, maps a timeout to a failure; one that changes something and gets no answer in time may have acted, which is the runtime's `outcome_unknown`.")
                .next("Remove `timed_out: ...`, or mark the operation `idempotent: true` if sending it again changes nothing"),
            );
            return None;
        }
        let Some(failure) = failure else {
            self.flow.open = true;
            return None;
        };
        let theirs = self
            .failures
            .failure_info(&failure)
            .and_then(|info| info.kind.clone());
        if let Some(theirs) = theirs
            && theirs != "unavailable"
        {
            let at = arm
                .value
                .as_ref()
                .map_or_else(|| arm.key_span.clone(), |value| self.span(value));
            self.out.push(
                Diagnostic::new(
                    &rule::FAILURE_MAPPING_KIND,
                    format!("`timed_out:` needs an `unavailable` failure, and `{failure}` is `{theirs}`"),
                )
                .at(at, format!("kind `{theirs}`"))
                .reason("A provider that gives no answer in time is unavailable for now, so the app's failure it is mapped to is `unavailable` too, and the client gets the status that means.")
                .next(format!(
                    "Name an `unavailable` failure here, or make `{failure}`'s kind `FailureKind.unavailable`"
                )),
            );
        }
        Some(failure)
    }
}

/// The condition a provider's operation that gets no answer in time is
/// mapped by (area 4's runtime kind `timed_out`).
pub(crate) const TIMED_OUT: &str = "timed_out";
