//! `WEBSOCKET /path { }` (area 7, "WebSockets"; chunk WS1): a route a
//! client keeps open. Its upgrade is a `GET`, so it is kept as one, with
//! [`RouteModel::socket`] set; each message the client sends runs its
//! action as a write's request does, `input` the message's `data`.
//!
//! It holds `receives:`, the `Input` each message is; `run:`, the action
//! each runs, whose result, an `Output` or `Unit`, is the message's reply;
//! `subscribe:`, a channel the client hears (chunk WS2, not built yet);
//! and `authentication:` and `rate_limit:` as any route does. Anything
//! else a route holds is `route.websocket_invalid`.

use jadpo_db::ItemKind;
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Kind;
use jadpo_std::http::Authentication;
use jadpo_std::{HttpMethod, SuccessStatus};
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};

use super::{Items, ROUTE_ITEMS, Reader, RouteModel, Segment, limit, path_text};
use crate::lookups::{NameView, SigView};
use crate::resolve::Want;
use crate::tree;
use crate::types::{FieldsBase, Prim, Ty, TypeRef, TypeView};

/// What a `WEBSOCKET` route holds (area 7, "What a WebSocket route
/// holds").
pub const SOCKET_ITEMS: [&str; 5] = [
    "receives",
    "run",
    "subscribe",
    "authentication",
    "rate_limit",
];

/// Why a socket's items are what they are, for `route.websocket_invalid`.
const HOLDS: &str = "A `WEBSOCKET` route holds `receives:`, the `Input` each message from the client is; `run:`, the action each message runs, whose result is the message's reply; `subscribe:`, the channel the client hears; and `authentication:` and `rate_limit:`, as any route does.";

impl Reader<'_> {
    /// A `WEBSOCKET` entry, read: `None` when it has a problem, which is
    /// reported.
    pub(super) fn socket_route(
        &mut self,
        prefix: Option<&[Segment]>,
        entry: &ast::RouteEntry,
        head_span: Span,
        own: Option<Vec<Segment>>,
    ) -> Option<RouteModel> {
        let before = self.out.len();
        let label_path = {
            let mut all = prefix.map(<[Segment]>::to_vec).unwrap_or_default();
            all.extend(own.clone().unwrap_or_default());
            all
        };
        let label = format!("{} {}", jadpo_std::http::WEBSOCKET, path_text(&label_path));

        let mut items = Items::default();
        // A request's `input:`, written for `receives:`, is reported once,
        // with its fix, rather than again as a socket taking nothing.
        let mut wrote_input = false;
        for item in entry
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
        {
            match item {
                MemberItem::Member(member) => {
                    let Some(key) = member.member_key() else {
                        continue;
                    };
                    let written = tree::written(key.syntax());
                    if !SOCKET_ITEMS.contains(&written.as_str()) {
                        if ROUTE_ITEMS.contains(&written.as_str()) {
                            wrote_input |= written == "input";
                            self.not_a_socket_item(&key, &written, &label);
                        } else {
                            self.unknown_item(&key, &written, &SOCKET_ITEMS, "`WEBSOCKET` route");
                        }
                        continue;
                    }
                    if let Some(first) = items.get(&written) {
                        let first = first.clone();
                        self.duplicate(&written, &key, &first, "route");
                        continue;
                    }
                    items.found.push((written, member));
                }
                MemberItem::BareMember(bare) => {
                    let written = tree::written(bare.syntax());
                    let span = self.span(&bare);
                    self.unknown_word(span, &written, &SOCKET_ITEMS, "`WEBSOCKET` route");
                }
                MemberItem::Decl(decl) => {
                    let written = tree::written(decl.syntax());
                    let first = written.split_whitespace().next().unwrap_or("").to_string();
                    let span = self.span(&decl);
                    self.unknown_word(span, &first, &SOCKET_ITEMS, "`WEBSOCKET` route");
                }
                MemberItem::RouteEntry(inner) => {
                    let span = self.span(&inner);
                    self.out.push(
                        Diagnostic::new(&rule::ROUTE_ITEM_UNKNOWN, "A route can't hold another route")
                            .at(span, "a route inside a route")
                            .reason("Routes sit side by side in their group; a path that shares a start is written in full.")
                            .next("Move the inner route out to the group, with its full path after the prefix"),
                    );
                }
                MemberItem::Elision(_) | MemberItem::RuleMember(_) => {}
            }
        }

        // `authentication:`.
        self.caller = None;
        self.authentication = match items.get("authentication") {
            Some(member) => self.authentication(member)?,
            None => Authentication::Required,
        };
        // `rate_limit:`.
        let rate_limit = items.get("rate_limit").and_then(|member| {
            let (written, within) = limit::read(self.path, member, &mut self.out)?;
            if let (Some(limit), Some(within)) = (written.limit(), within) {
                self.limits.push((limit, within));
            }
            Some(written)
        });
        let receives = items.get("receives").cloned();
        let run_member = items.get("run").cloned();
        // A socket the client only listens on hears a channel (chunk WS2).
        if let Some(member) = items.get("subscribe") {
            let key = member
                .member_key()
                .map_or_else(|| self.span(member), |key| self.span(&key));
            self.out.push(
                Diagnostic::new(
                    &rule::TOOLCHAIN_NOT_BUILT_YET,
                    format!("`{label}`'s `subscribe:` isn't built yet"),
                )
                .at(key, "decided, not built")
                .reason("A socket hears a channel's messages with `subscribe:` once channels are built; until then a device polls a `GET` route for its commands.")
                .next("Leave `subscribe:` out for now"),
            );
            return None;
        }
        let Some(receives) = receives else {
            if wrote_input {
                return None;
            }
            let (at, why) = match &run_member {
                Some(member) => (
                    member
                        .member_key()
                        .map_or_else(|| self.span(member), |key| self.span(&key)),
                    "runs an action but takes no message",
                ),
                None => (head_span.clone(), "takes no message and hears no channel"),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{label}` {why}"),
                )
                .at(at, "no `receives:`")
                .reason(format!(
                    "{HOLDS} A socket that takes messages says what each is with `receives:`, and one the client only listens on hears a channel and runs nothing."
                ))
                .next("Add `receives: <Input>`, the type of each message, for `run:` to take as `input`"),
            );
            return None;
        };
        let input = self.receives(&receives, &label);
        let Some(run_member) = run_member else {
            self.out.push(
                Diagnostic::new(&rule::ROUTE_RUN_REQUIRED, format!("`{label}` doesn't say what it runs"))
                    .at(head_span, "no `run:`")
                    .reason("Each message a socket receives runs one named action with `run:`, as a `POST`'s request does; the logic lives there, not in the route.")
                    .next("Add `run: <action>(..., input)`"),
            );
            return None;
        };
        let input = input?;
        let segments = {
            let mut all = prefix?.to_vec();
            all.extend(own?);
            all
        };
        if !self.runs_an_action(&run_member, &label) {
            return None;
        }
        let run = self.run(
            HttpMethod::Post,
            &run_member,
            &segments,
            Some(&input),
            &label,
        )?;
        let sig = self.lookup.signature(&run.name)?.clone();
        // Its reply: an `Output`, or `Unit` for none.
        let output = match &sig.result {
            Ty::Prim(Prim::Unit) => None,
            Ty::Named(name) if self.lookup.base(name) == Some(FieldsBase::Output) => {
                Some(sig.result.clone())
            }
            result if result.has_error() => return None,
            other => {
                self.out.push(
                    Diagnostic::new(
                        &rule::ROUTE_OUTPUT_NOT_OUTPUT,
                        format!("`{}` returns `{other}`, which `{label}` can't send as a reply", run.name),
                    )
                    .at(self.run_span(&run_member), format!("returns `{other}`"))
                    .reason("A socket sends what its action returns as the message's reply: an `Output`, with only the fields clients see, or `Unit`, a reply with no `data`.")
                    .next("Return an `Output` or `Unit` from the action"),
                );
                return None;
            }
        };
        if self.out.len() > before {
            return None;
        }
        self.run_spans
            .push((label.clone(), self.run_span(&run_member)));
        self.spans.push((label.clone(), head_span));
        let key = self.lookup.registry().key(Kind::Route, &label, None);
        Some(RouteModel {
            key,
            method: HttpMethod::Get,
            socket: true,
            segments,
            input: Some(input),
            status: if output.is_some() {
                SuccessStatus::Ok
            } else {
                SuccessStatus::NoContent
            },
            output,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            authentication: self.authentication,
            caller: self.caller.as_ref().map(|(kind, _)| *kind),
            confirm: false,
            bot_check: false,
            rate_limit,
            run,
            settle: None,
            sends: None,
            immutable: false,
            fails: sig.fails.clone(),
            doc: crate::graph::text::doc(entry.syntax()),
        })
    }

    /// A route's item a socket doesn't take.
    fn not_a_socket_item(&mut self, key: &ast::MemberKey, written: &str, label: &str) {
        let span = self.span(key);
        let (why, next) = match written {
            "input" => (
                "Each message from the client is the type `receives:` names; a socket has no request body.",
                Some("receives"),
            ),
            "output" | "status" | "sends" | "cache" | "settle" => (
                "Each message's reply is what its action returns, sent as a frame; a socket has no response of its own to describe.",
                None,
            ),
            "deadline" => (
                "Each message's action runs within the deadline a `POST`'s does.",
                None,
            ),
            _ => (
                "A socket's messages are sent by a device or a page that keeps it open, with no person to confirm each one or a challenge token beside it.",
                None,
            ),
        };
        let problem = Diagnostic::new(
            &rule::ROUTE_WEBSOCKET_INVALID,
            format!("`{label}` can't hold `{written}:`"),
        )
        .at(span.clone(), "not a socket's")
        .reason(format!("{why} {HOLDS}"));
        self.out.push(match next {
            Some(near) => problem
                .next(format!("Use `{near}` instead of `{written}`"))
                .edit(span, near),
            None => problem.next(format!("Remove `{written}:`")),
        });
    }

    /// `receives:`: an `Input`, checked as a request's body is, with no
    /// field read from a header, since a message has none.
    fn receives(&mut self, member: &ast::Member, label: &str) -> Option<String> {
        let value = member.value()?;
        let span = self.span(&value);
        let mut problems = Vec::new();
        self.names.type_expr(&value, Want::Type, &mut problems);
        if !problems.is_empty() {
            self.out.extend(problems);
            return None;
        }
        let ty = self.lookup.resolve(&TypeRef::from_expr(&value));
        if ty.has_error() {
            return None;
        }
        let name = match &ty {
            Ty::Named(name) if self.lookup.base(name) == Some(FieldsBase::Input) => name.clone(),
            other => {
                self.out.push(
                    Diagnostic::new(
                        &rule::ROUTE_WEBSOCKET_INVALID,
                        format!("`{label}` receives `{other}`, which isn't an `Input`"),
                    )
                    .at(span, "not an `Input`")
                    .reason(format!(
                        "Each message's `data` is checked as a request's body is, against an `Input`, the only type whose fields a client may leave out or have filled by default. {HOLDS}"
                    ))
                    .next("Declare `type <Name> = Input { ... }` and receive it here"),
                );
                return None;
            }
        };
        let fields = self
            .lookup
            .fields(&name)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        if let Some(field) = fields.iter().find(|field| field.header.is_some()) {
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{name}.{}` is read from a header, which a socket's message has none of", field.name),
                )
                .at(span, format!("`{}` comes from a header", field.name))
                .reason("A socket's message is one JSON frame, `{\"id\": ..., \"data\": {...}}`, and `receives:` is its `data`; only the upgrade has headers, and they sign the caller in.")
                .next(format!("Take `{}` in the message, without `header:`", field.name)),
            );
            return None;
        }
        Some(name)
    }

    /// Whether `run:` names an action: a socket's message writes, as a
    /// `POST`'s request does, so a query or a function is
    /// `route.websocket_invalid`. Anything else wrong with the call is
    /// reported where `run:` is read.
    fn runs_an_action(&mut self, member: &ast::Member, label: &str) -> bool {
        let Some(Expr::CallExpr(call)) = member.value() else {
            return true;
        };
        let span = self.run_span(member);
        if self.generated(&call).is_some() {
            let written = call
                .expr()
                .map(|callee| tree::written(callee.syntax()))
                .unwrap_or_default();
            self.not_an_action(span, label, &written, "a generated operation");
            return false;
        }
        let name = match call.expr() {
            Some(Expr::NameRef(name)) => tree::name_ref_text(&name),
            Some(callee @ Expr::FieldExpr(_)) => tree::dotted(&callee)
                .and_then(|(_, rest)| rest.last().and_then(tree::name_ref_text)),
            _ => None,
        };
        let Some(name) = name else {
            return true;
        };
        let Some(symbol) = self.lookup.declared(&name).first().cloned() else {
            return true;
        };
        match symbol.kind {
            ItemKind::Action => true,
            ref kind => {
                let what = kind.with_a();
                self.not_an_action(span, label, &name, &what);
                false
            }
        }
    }

    fn not_an_action(&mut self, span: Span, label: &str, name: &str, what: &str) {
        self.out.push(
            Diagnostic::new(
                &rule::ROUTE_WEBSOCKET_INVALID,
                format!("`{label}` runs `{name}`, which is {what}"),
            )
            .at(span, format!("{what} here"))
            .reason(format!(
                "Each message a socket receives runs a named action, as a `POST`'s request does: it owns the message's writes and its transaction, and what it returns is the reply. {HOLDS}"
            ))
            .next(format!("Run an action here, calling `{name}` from it if it is needed")),
        );
    }
}
