//! `WEBSOCKET /path { }` (area 7, "WebSockets"; chunk WS1): a route a
//! client keeps open. Its upgrade is a `GET`, so it is kept as one, with
//! [`RouteModel::socket`] set; each message the client sends runs its
//! action as a write's request does, `input` the message's `data`.
//!
//! It holds `input:`, the `Input` each message is, and `output:`, its
//! reply's type, an `Output` or `Unit`, named as a `POST`'s are; `run:`,
//! the action each message runs, whose result must be the `output:`;
//! `subscribe:`, a channel the client hears (chunk WS2); a route that
//! holds `subscribe:` and none of `input:`, `output:` and `run:` is one
//! the client only listens on (chunk WS2b);
//! `opened:` and `closed:`, the actions run once as it opens and once as
//! it ends, which read `socket_id` and, for `closed:`, `close`; and
//! `authentication:` and `rate_limit:` as any route does. Anything else a
//! route holds is `route.websocket_invalid`.

use jadpo_db::ItemKind;
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Kind;
use jadpo_std::http::Authentication;
use jadpo_std::{HttpMethod, SuccessStatus};
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};

use super::{
    ArgRoot, Hook, Items, ROUTE_ITEMS, Reader, RouteModel, Run, Segment, limit, path_text,
};
use crate::lookups::{NameView, SigView};
use crate::resolve::Want;
use crate::tree;
use crate::types::{FieldsBase, Prim, Ty, TypeRef, TypeView};

/// What a `WEBSOCKET` route holds (area 7, "What a WebSocket route
/// holds").
pub const SOCKET_ITEMS: [&str; 8] = [
    "input",
    "output",
    "run",
    "subscribe",
    "opened",
    "closed",
    "authentication",
    "rate_limit",
];

/// Why a socket's items are what they are, for `route.websocket_invalid`.
const HOLDS: &str = "A `WEBSOCKET` route holds `input:`, the `Input` each message from the client is; `output:`, the type of each message's reply, an `Output` or `Unit`; `run:`, the action each message runs, which returns the reply; `subscribe:`, the channel the client hears; `opened:` and `closed:`, the actions run as it opens and as it ends; and `authentication:` and `rate_limit:`, as any route does.";

/// Why `opened:` and `closed:` take what they do.
const HOOKS: &str = "`opened:` runs once the socket is upgraded, before any message is read, and `closed:` once it has ended, each as `run:` runs, with the path's placeholders, `socket_id`, the socket's own id, and the caller who opened it; `closed:` may also pass `close`, how the socket ended.";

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
        let input_member = items.get("input").cloned();
        let output_member = items.get("output").cloned();
        let run_member = items.get("run").cloned();
        let subscribe_member = items.get("subscribe").cloned();
        // A socket the client only listens on hears its channel and takes
        // no message (chunk WS2b): it holds no `input:`, `output:` or
        // `run:`.
        if input_member.is_none()
            && run_member.is_none()
            && output_member.is_none()
            && let Some(member) = &subscribe_member
        {
            return self.listening_route(
                (prefix, own),
                member,
                &items,
                (&label, head_span),
                rate_limit,
                entry,
            );
        }
        let Some(input_member) = input_member else {
            let key_span = |reader: &Self, member: &ast::Member| {
                member
                    .member_key()
                    .map_or_else(|| reader.span(member), |key| reader.span(&key))
            };
            let (at, why) = match (&run_member, &output_member) {
                (Some(member), _) => (
                    key_span(self, member),
                    "runs an action but takes no message",
                ),
                (None, Some(member)) => {
                    (key_span(self, member), "names a reply but takes no message")
                }
                (None, None) => (head_span.clone(), "takes no message and hears no channel"),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{label}` {why}"),
                )
                .at(at, "no `input:`")
                .reason(format!(
                    "{HOLDS} A socket that takes messages says what each is with `input:`, and one the client only listens on hears a channel, with no `output:` and no `run:`."
                ))
                .next("Add `input: <Input>`, the type of each message, for `run:` to take as `input`"),
            );
            return None;
        };
        let input = self.socket_input(&input_member, &label);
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
        if !self.runs_an_action(&run_member, &label, None) {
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
        // Its reply's type, named as a `POST`'s is, and exactly what the
        // action returns.
        let Some(output_member) = output_member else {
            let next = if sig.result.has_error() {
                "Add `output: <Output>`, or `output: Unit` for a reply with no `data`".to_string()
            } else {
                format!("Add `output: {}`, what `{}` returns", sig.result, run.name)
            };
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{label}` takes a message but names no reply"),
                )
                .at(head_span, "no `output:`")
                .reason(format!(
                    "Each message gets a reply, so a socket that takes messages names the reply's type with `output:`, as a `POST` names its response's, and `Unit` for a reply with no `data`. {HOLDS}"
                ))
                .next(next),
            );
            return None;
        };
        let reply = self.socket_output(&output_member, &label)?;
        if reply != sig.result && !sig.result.has_error() {
            let span = output_member
                .value()
                .map_or_else(|| self.span(&output_member), |v| self.span(&v));
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_OUTPUT_MISMATCH,
                    format!("`{label}` sends `{reply}`, but `{}` returns `{}`", run.name, sig.result),
                )
                .at(span.clone(), format!("not `{}`", sig.result))
                .reason("A socket's `output:` is exactly what its action returns, so the route shows each reply's contract and never sends a field its type doesn't declare.")
                .next(format!("Write `output: {}`", sig.result))
                .edit(span, sig.result.to_string()),
            );
            return None;
        }
        let output = (reply != Ty::Prim(Prim::Unit)).then_some(reply);
        let subscribe = match &subscribe_member {
            Some(member) => Some(self.subscription(member, &segments, &label)?),
            None => None,
        };
        let opened = self.hook(
            Hook::Opened,
            items.get("opened").cloned(),
            &segments,
            &label,
        );
        let closed = self.hook(
            Hook::Closed,
            items.get("closed").cloned(),
            &segments,
            &label,
        );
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
            run: Some(run),
            opened,
            closed,
            subscribe,
            settle: None,
            sends: None,
            immutable: false,
            fails: sig.fails.clone(),
            doc: crate::graph::text::doc(entry.syntax()),
        })
    }

    /// A `WEBSOCKET` route the client only listens on (area 7, "What a
    /// WebSocket route holds"; chunk WS2b): `subscribe:`, with its
    /// `opened:` and `closed:`, `authentication:` and `rate_limit:`, and
    /// nothing a message would run. A message holding `data` is answered
    /// with a `failure`, `invalid_request`, and the socket stays open.
    fn listening_route(
        &mut self,
        (prefix, own): (Option<&[Segment]>, Option<Vec<Segment>>),
        subscribe: &ast::Member,
        items: &Items,
        (label, head_span): (&str, Span),
        rate_limit: Option<limit::Written>,
        entry: &ast::RouteEntry,
    ) -> Option<RouteModel> {
        let before = self.out.len();
        let segments = {
            let mut all = prefix?.to_vec();
            all.extend(own?);
            all
        };
        let subscribe = self.subscription(subscribe, &segments, label);
        let opened = self.hook(Hook::Opened, items.get("opened").cloned(), &segments, label);
        let closed = self.hook(Hook::Closed, items.get("closed").cloned(), &segments, label);
        let subscribe = subscribe?;
        if self.out.len() > before {
            return None;
        }
        self.spans.push((label.to_string(), head_span));
        let key = self.lookup.registry().key(Kind::Route, label, None);
        Some(RouteModel {
            key,
            method: HttpMethod::Get,
            socket: true,
            segments,
            input: None,
            status: SuccessStatus::NoContent,
            output: None,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            authentication: self.authentication,
            caller: self.caller.as_ref().map(|(kind, _)| *kind),
            confirm: false,
            bot_check: false,
            rate_limit,
            run: None,
            opened,
            closed,
            subscribe: Some(subscribe),
            settle: None,
            sends: None,
            immutable: false,
            fails: Vec::new(),
            doc: crate::graph::text::doc(entry.syntax()),
        })
    }

    /// `subscribe:`, `member`: a channel and, for one with a key, where
    /// its key comes from, a placeholder or the caller (area 7, "What a
    /// WebSocket route holds"): `LampCommands(lamp)`. `None` once a
    /// problem is reported.
    fn subscription(
        &mut self,
        member: &ast::Member,
        segments: &[Segment],
        label: &str,
    ) -> Option<super::Subscribe> {
        let value = member.value()?;
        let span = self.span(&value);
        let invalid = |reader: &mut Self, why: String, at: Span, next: String| {
            reader.out.push(
                Diagnostic::new(&rule::ROUTE_WEBSOCKET_INVALID, format!("`{label}` {why}"))
                    .at(at, "not a channel")
                    .reason(format!(
                        "`subscribe:` names the channel whose messages go to the client and, for a channel with a key, the placeholder or the caller its key is: `subscribe: <Channel>(<placeholder>)`. {HOLDS}"
                    ))
                    .next(next),
            );
        };
        let (head, args) = match &value {
            Expr::CallExpr(call) => (call.expr(), Some(call.clone())),
            other => (Some(other.clone()), None),
        };
        let Some(head) = head else {
            invalid(
                self,
                "subscribes to nothing".to_string(),
                span,
                "Name a channel, `subscribe: <Channel>(key)`".to_string(),
            );
            return None;
        };
        let mut problems = Vec::new();
        self.names.type_expr(&head, Want::Type, &mut problems);
        if !problems.is_empty() {
            self.out.extend(problems);
            return None;
        }
        let written = tree::written(head.syntax());
        let ty = self.lookup.resolve(&TypeRef::from_expr(&head));
        let channel = match &ty {
            Ty::Error => return None,
            Ty::Named(name)
                if matches!(self.lookup.def(name), Some(crate::types::Def::Channel)) =>
            {
                name.clone()
            }
            _ => {
                let at = self.span(&head);
                invalid(
                    self,
                    format!("subscribes to `{written}`, which isn't a channel"),
                    at,
                    "Name a channel, a `type <Name> = Channel { ... }` in a domain's `channels/` folder".to_string(),
                );
                return None;
            }
        };
        let channels = crate::channels::analysis(self.db, self.project);
        let facts = channels.get(&channel)?;
        let given: Vec<Expr> = args
            .iter()
            .flat_map(|call| call.arg_list())
            .flat_map(|list| list.args())
            .filter_map(|arg| arg.expr())
            .collect();
        let Some(key_ty) = facts.key_ty() else {
            if !given.is_empty() || args.is_some() {
                invalid(
                    self,
                    format!("gives `{written}` a key, which it has none of"),
                    span,
                    format!("Write `subscribe: {written}`"),
                );
                return None;
            }
            return Some(super::Subscribe { channel, key: None });
        };
        let [key] = given.as_slice() else {
            invalid(
                self,
                format!("doesn't say which `{written}` key its client hears"),
                span,
                format!(
                    "Write `subscribe: {written}(<placeholder>)`, the placeholder holding the `{key_ty}`"
                ),
            );
            return None;
        };
        let params: Vec<(&str, &Ty)> = segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Param { name, ty } => Some((name.as_str(), ty)),
                Segment::Fixed(_) => None,
            })
            .collect();
        let mut used = std::collections::BTreeSet::new();
        let (arg, ty) = self.argument(key, &params, None, &mut used)?;
        if !ty.has_error() && !self.lookup.assignable(&ty, &key_ty) {
            let at = self.span(key);
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{label}` hears `{written}` at a `{ty}`, and its key is a `{key_ty}`"),
                )
                .at(at, format!("not a `{key_ty}`"))
                .reason(format!(
                    "`{written}` is keyed by `{key_ty}`, so the socket names the record whose messages it hears with a placeholder or a field of the caller of that type. {HOLDS}"
                ))
                .next(format!("Pass a `{key_ty}`, such as a placeholder `{{<name>: {key_ty}}}` in the path")),
            );
            return None;
        }
        Some(super::Subscribe {
            channel,
            key: Some(arg),
        })
    }

    /// `opened:` or `closed:`, as `hook` says, `member`: an action, run
    /// with the path's placeholders, `socket_id`, the caller and, for
    /// `closed:`, `close`. `None` when the route has none, or it has a
    /// problem, which is reported.
    fn hook(
        &mut self,
        hook: Hook,
        member: Option<ast::Member>,
        segments: &[Segment],
        label: &str,
    ) -> Option<Run> {
        let member = member?;
        let what = format!("`{label}`'s `{}:`", hook.item());
        if !self.runs_an_action(&member, &what, Some(hook)) {
            return None;
        }
        self.hook = Some((hook, what.clone()));
        let run = self.run(HttpMethod::Post, &member, segments, None, &what);
        self.hook = None;
        run
    }

    /// What `opened:` or `closed:`'s argument `root` is when the route
    /// alone has nothing by that name: `socket_id`, `close` for `closed:`,
    /// and `input`, which neither has. `None` for anything else, read as
    /// `run:`'s arguments are; `Err` once a problem is reported.
    pub(super) fn hook_argument(
        &mut self,
        hook: Hook,
        what: &str,
        root: &str,
        first: &ast::NameRef,
    ) -> Option<Result<(ArgRoot, Ty), ()>> {
        let refused = match root {
            jadpo_std::http::SOCKET_ID => {
                return Some(Ok((ArgRoot::SocketId, Ty::Prim(Prim::SocketId))));
            }
            jadpo_std::http::SOCKET_CLOSE_ARG if hook == Hook::Closed => {
                return Some(Ok((
                    ArgRoot::Close,
                    Ty::Opaque(jadpo_std::http::SOCKET_CLOSE.to_string(), Vec::new()),
                )));
            }
            jadpo_std::http::SOCKET_CLOSE_ARG => (
                "passes `close`, but the socket hasn't ended",
                "Pass `close` from `closed:`, which runs once the socket has ended",
            ),
            "input" => (
                "passes `input`, but no message comes with it",
                "Take the message in `run:`, which runs for each one, and pass only the placeholders, `socket_id` and the caller here",
            ),
            _ => return None,
        };
        let (why, next) = refused;
        let span = self.span(first);
        self.out.push(
            Diagnostic::new(&rule::ROUTE_WEBSOCKET_INVALID, format!("{what} {why}"))
                .at(span, format!("not `{}:`'s", hook.item()))
                .reason(format!("{HOOKS} {HOLDS}"))
                .next(next),
        );
        Some(Err(()))
    }

    /// A route's item a socket doesn't take.
    fn not_a_socket_item(&mut self, key: &ast::MemberKey, written: &str, label: &str) {
        let span = self.span(key);
        let why = match written {
            "status" | "sends" | "cache" | "settle" => {
                "Each message's reply is sent as a frame of JSON, of the route's `output:` type; a socket has no status or response of its own to describe."
            }
            "deadline" => "Each message's action runs within the deadline a `POST`'s does.",
            _ => {
                "A socket's messages are sent by a device or a page that keeps it open, with no person to confirm each one or a challenge token beside it."
            }
        };
        self.out.push(
            Diagnostic::new(
                &rule::ROUTE_WEBSOCKET_INVALID,
                format!("`{label}` can't hold `{written}:`"),
            )
            .at(span, "not a socket's")
            .reason(format!("{why} {HOLDS}"))
            .next(format!("Remove `{written}:`")),
        );
    }

    /// `input:`: an `Input`, checked as a request's body is, with no
    /// field read from a header, since a message has none.
    fn socket_input(&mut self, member: &ast::Member, label: &str) -> Option<String> {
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
                        format!("`{label}` takes `{other}`, which isn't an `Input`"),
                    )
                    .at(span, "not an `Input`")
                    .reason(format!(
                        "Each message's `data` is checked as a request's body is, against an `Input`, the only type whose fields a client may leave out or have filled by default. {HOLDS}"
                    ))
                    .next("Declare `type <Name> = Input { ... }` and take it here"),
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
                .reason("A socket's message is one JSON frame, `{\"id\": ..., \"data\": {...}}`, and `input:` is its `data`; only the upgrade has headers, and they sign the caller in.")
                .next(format!("Take `{}` in the message, without `header:`", field.name)),
            );
            return None;
        }
        Some(name)
    }

    /// `output:`: `Unit`, for a reply with no `data`, or what a route's
    /// `output:` may be, but for a model's answer streamed, which a reply's
    /// one frame can't carry.
    fn socket_output(&mut self, member: &ast::Member, label: &str) -> Option<Ty> {
        let value = member.value()?;
        if self.lookup.resolve(&TypeRef::from_expr(&value)) == Ty::Prim(Prim::Unit) {
            return Some(Ty::Prim(Prim::Unit));
        }
        let ty = self.output(member)?;
        if super::streams(&ty) {
            let span = self.span(&value);
            self.out.push(
                Diagnostic::new(
                    &rule::ROUTE_WEBSOCKET_INVALID,
                    format!("`{label}` can't stream a model's answer as a reply"),
                )
                .at(span, "a stream")
                .reason(format!(
                    "Each message's reply is one frame, sent once its action has finished, so it can't carry an answer that comes a piece at a time. {HOLDS}"
                ))
                .next("Stream the answer from a `POST` route, and reply here with an `Output`"),
            );
            return None;
        }
        Some(ty)
    }

    /// Whether `run:` names an action: a socket's message writes, as a
    /// `POST`'s request does, so a query or a function is
    /// `route.websocket_invalid`. Anything else wrong with the call is
    /// reported where `run:` is read.
    fn runs_an_action(&mut self, member: &ast::Member, label: &str, hook: Option<Hook>) -> bool {
        let Some(Expr::CallExpr(call)) = member.value() else {
            return true;
        };
        let span = self.run_span(member);
        if self.generated(&call).is_some() {
            let written = call
                .expr()
                .map(|callee| tree::written(callee.syntax()))
                .unwrap_or_default();
            self.not_an_action(span, (label, hook), &written, "a generated operation");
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
                self.not_an_action(span, (label, hook), &name, &what);
                false
            }
        }
    }

    /// `run:`, or with `hook` `opened:` or `closed:`, of the route
    /// `label`, running `name`, which isn't an action.
    fn not_an_action(
        &mut self,
        span: Span,
        (label, hook): (&str, Option<Hook>),
        name: &str,
        what: &str,
    ) {
        let (label, why) = match hook {
            // A hook's label names it already.
            Some(_) => (
                label.to_string(),
                format!(
                    "{HOOKS} Each is a named action: it owns its writes and its transaction. {HOLDS}"
                ),
            ),
            None => (
                format!("`{label}`"),
                format!(
                    "Each message a socket receives runs a named action, as a `POST`'s request does: it owns the message's writes and its transaction, and what it returns is the reply. {HOLDS}"
                ),
            ),
        };
        self.out.push(
            Diagnostic::new(
                &rule::ROUTE_WEBSOCKET_INVALID,
                format!("{label} runs `{name}`, which is {what}"),
            )
            .at(span, format!("{what} here"))
            .reason(why)
            .next(format!(
                "Run an action here, calling `{name}` from it if it is needed"
            )),
        );
    }
}
