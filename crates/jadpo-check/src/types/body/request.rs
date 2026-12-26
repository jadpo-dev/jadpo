//! `request { ... }` in a route test (area 13, "Kinds of test"; area 7):
//! a request through the real HTTP boundary, without a network. Its
//! `method:` is an `HttpMethod` and its `path:` the route's path as `jadpo
//! routes` prints it, placeholders by name (`"/todos/{todo_id}"`), each
//! given in `params:`, typed by the placeholder; `input:` is the route's
//! `Input`. It gives a `Response`: `status`, the failure's `code` (`none`
//! on success) and the route's `output` (`none` unless it succeeded); a
//! streaming route's gives `pieces`, each `piece` event's text, in place
//! of `output`, and `code` the `error` event's that ended it (chunk 5.5v6).
//! `as:` signs in as a caller (area 8) through the route's real
//! authentication: a user with a browser session. Every request but a
//! `GET` sends a fresh `Idempotency-Key`, as a real client would, or the
//! text `idempotency_key:` gives, to test repeats and refusals (area 13,
//! chunk 4.7).

use jadpo_diag::{Diagnostic, rule};
use jadpo_std::HttpMethod;
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::ty::{Prim, Ty};
use super::Body;
use super::facts::node_key;
use crate::lookups::Name;
use crate::routes::{Segment, path_text};
use crate::tree::{self, dotted};

/// The type a request gives: `Response`, carrying the route's output.
pub(crate) const RESPONSE: &str = "Response";

/// The type a route test's `socket { }` gives (area 7, "Sockets in a
/// route test"): carrying the route's `input:` and `output:` types.
pub(crate) const TEST_SOCKET: &str = "TestSocket";

/// What a `socket` block holds: a `request`'s, but for its method, which
/// is the socket's, its input and its key, which each message gives.
const SOCKET_ITEMS: [&str; 6] = ["path", "params", "as", "sign_in", "strength", "scopes"];

/// The output type a `request { link: }` carries in its `Response`: not a
/// route's, so its members are the bytes it read (area 13, "Route tests").
const DOWNLOADED: &str = "FileDownload";

/// The output type a `request { upload: }` carries in its `Response`:
/// nothing comes back but its status (area 13, "Route tests").
const SENT: &str = "FileSent";

/// What the walk decided about one request, for the typed body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RequestFact {
    pub route: jadpo_graph::Key,
    /// The route's placeholders, in its order.
    pub params: Vec<String>,
    /// `scopes:`: the scope-tokens its user's external token carries,
    /// joined by spaces as a `scope` claim joins them (chunk N2).
    pub scopes: Option<String>,
}

/// What a `request` block holds.
const ITEMS: [&str; 9] = [
    "method",
    "path",
    "params",
    "input",
    "idempotency_key",
    "as",
    "sign_in",
    "strength",
    "scopes",
];

impl Body<'_> {
    /// The type of `response.<field>`; `None` when `receiver` isn't a
    /// response.
    pub(super) fn response_field(&mut self, receiver: &Ty, field: &str) -> Option<Option<Ty>> {
        let Ty::Opaque(name, args) = receiver.strip_nullable() else {
            return None;
        };
        if name != RESPONSE {
            return None;
        }
        Some(
            response_members(args)
                .into_iter()
                .find(|(name, _)| *name == field)
                .map(|(_, ty)| ty),
        )
    }

    pub(super) fn request(&mut self, record: &ast::RecordExpr) -> Ty {
        self.request_like(record, false)
    }

    /// `socket { path: }` in a route test (area 7, "Sockets in a route
    /// test"; chunk WS1): the `WEBSOCKET` route at `path:` opened as the
    /// test's caller, as a request is sent. It gives a `TestSocket`, whose
    /// `.send(message)` gives a `Response`.
    pub(super) fn socket(&mut self, record: &ast::RecordExpr) -> Ty {
        self.request_like(record, true)
    }

    fn request_like(&mut self, record: &ast::RecordExpr, socket: bool) -> Ty {
        let span = record
            .expr()
            .map_or_else(|| self.span(record), |head| self.span(&head));
        if socket && !self.test {
            self.out.push(
                Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, "`socket` is only for route tests")
                    .at(span, "outside a test")
                    .reason("A route test opens a WebSocket route through the real HTTP boundary; application code calls the action the route runs instead.")
                    .next("Call the action itself"),
            );
            self.skip_members(record);
            return Ty::Error;
        }
        if !self.test {
            self.out.push(
                Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, "`request` is only for route tests")
                    .at(span, "outside a test")
                    .reason("A route test sends a request through the real HTTP boundary; application code calls the action or query a route runs instead.")
                    .next("Call the action or query itself"),
            );
            self.skip_members(record);
            return Ty::Error;
        }
        if !socket
            && let Some((_, link)) = tree::members(record.member_list())
                .into_iter()
                .find(|(key, _)| tree::name_text(key).as_deref() == Some("link"))
        {
            return self.download_request(record, &link);
        }
        if !socket
            && let Some((_, slot)) = tree::members(record.member_list())
                .into_iter()
                .find(|(key, _)| tree::name_text(key).as_deref() == Some("upload"))
        {
            return self.upload_request(record, &slot);
        }
        let mut method = None;
        let mut path = None;
        let mut params: Vec<(String, Expr, jadpo_diag::Span)> = Vec::new();
        let mut input = None;
        let mut caller: Option<(Expr, jadpo_diag::Span)> = None;
        let mut sent_key: Option<(Expr, jadpo_diag::Span)> = None;
        // How `as:`'s user signed in (chunk A10): by magic link with one
        // factor unless these say otherwise.
        let mut ways: Vec<(&str, Expr, jadpo_diag::Span)> = Vec::new();
        // `scopes:`: the scopes `as:`'s user's token carries (chunk N2).
        let mut scopes: Option<(Option<Expr>, jadpo_diag::Span)> = None;
        // Each item, and each placeholder in `params:`, is given once, so
        // there is never a question of which counts (area 13).
        let mut given: Vec<(String, jadpo_diag::Span)> = Vec::new();
        let mut repeated = false;
        for (key, member) in tree::members(record.member_list()) {
            let Some(item) = tree::name_text(&key) else {
                continue;
            };
            let key_span = self.span(&key);
            if socket && !SOCKET_ITEMS.contains(&item.as_str()) {
                let near = jadpo_diag::nearest(&item, SOCKET_ITEMS.iter().copied());
                let reason = match item.as_str() {
                    "method" => {
                        " A socket opens with a `GET` asking to upgrade, so it names no method."
                            .to_string()
                    }
                    "input" | "idempotency_key" => {
                        " Each message gives its own, through `.send(message)`.".to_string()
                    }
                    _ => near.map_or_else(String::new, |near| format!(" Did you mean `{near}`?")),
                };
                self.out.push(
                    Diagnostic::new(
                        &rule::SEMANTIC_REQUEST_INVALID,
                        format!("`{item}` isn't something a socket holds"),
                    )
                    .at(key_span, "not a socket's")
                    .reason(format!(
                        "A route test's socket holds `path:`, `params:`, `as:`, and with `as:` `sign_in:`, `strength:` and `scopes:`.{reason}"
                    ))
                    .next(match near {
                        Some(near) if !matches!(item.as_str(), "method" | "input" | "idempotency_key") => {
                            format!("Use `{near}` instead of `{item}`")
                        }
                        _ => format!("Remove `{item}:`"),
                    }),
                );
                self.skip_member(&member);
                return Ty::Error;
            }
            if ITEMS.contains(&item.as_str()) {
                if let Some((_, first)) = given.iter().find(|(seen, _)| *seen == item) {
                    repeated = true;
                    let what = if socket {
                        "A socket gives each of `path:`, `params:`, `as:`, `sign_in:`, `strength:` and `scopes:` once, so there is never a question of which counts."
                    } else {
                        "A request gives each of `method:`, `path:`, `params:`, `input:`, `idempotency_key:`, `as:`, `sign_in:`, `strength:` and `scopes:` once, so there is never a question of which counts."
                    };
                    self.out.push(duplicate(
                        format!("`{item}:` is given twice"),
                        key_span,
                        first.clone(),
                        what,
                        format!("Remove one `{item}:`"),
                    ));
                    self.skip_member(&member);
                    continue;
                }
                given.push((item.clone(), key_span.clone()));
            }
            match item.as_str() {
                "method" => {
                    let written = member.value().and_then(|value| {
                        let (first, rest) = dotted(&value)?;
                        let [variant] = rest.as_slice() else {
                            return None;
                        };
                        (tree::name_ref_text(&first)? == HttpMethod::NAME).then_some(())?;
                        HttpMethod::from_name(&tree::name_ref_text(variant)?)
                    });
                    if written.is_none() {
                        self.out.push(
                            Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, "`method:` takes an `HttpMethod`")
                                .at(key_span, "not an `HttpMethod`")
                                .reason("A request's method is `HttpMethod.get`, `.post`, `.put`, `.patch` or `.delete`.")
                                .next("Write the method as `HttpMethod.<method>`"),
                        );
                        return Ty::Error;
                    }
                    method = written;
                }
                "path" => match member.value() {
                    Some(value @ Expr::Literal(_)) => {
                        match crate::types::Const::from_expr(&value) {
                            crate::types::Const::Str(text) => {
                                path = Some((text, self.span(&value)))
                            }
                            _ => {
                                self.request_problem(
                                    key_span,
                                    "`path:` takes the route's path as text",
                                );
                                return Ty::Error;
                            }
                        }
                    }
                    _ => {
                        self.request_problem(key_span, "`path:` takes the route's path as text");
                        return Ty::Error;
                    }
                },
                "params" => {
                    for (name, param) in tree::members(member.block()) {
                        let (Some(text), Some(value)) = (tree::name_text(&name), param.value())
                        else {
                            continue;
                        };
                        let name_span = self.span(&name);
                        if let Some((_, _, first)) = params.iter().find(|(seen, ..)| *seen == text)
                        {
                            repeated = true;
                            self.out.push(duplicate(
                                format!("`{text}` is given twice in `params:`"),
                                name_span,
                                first.clone(),
                                "A request gives each placeholder's value once, so there is never a question of which counts.",
                                format!("Remove one `{text}:`"),
                            ));
                            self.infer(&value);
                            continue;
                        }
                        params.push((text, value, name_span));
                    }
                }
                "input" => input = member.value(),
                "idempotency_key" => {
                    if let Some(value) = member.value() {
                        sent_key = Some((value, key_span));
                    }
                }
                "as" => {
                    if let Some(value) = member.value() {
                        caller = Some((value, key_span));
                    }
                }
                "scopes" => scopes = Some((member.value(), key_span)),
                "sign_in" | "strength" => {
                    if let Some(value) = member.value() {
                        let word = if item == "sign_in" {
                            "sign_in"
                        } else {
                            "strength"
                        };
                        ways.push((word, value, key_span));
                    }
                }
                other => {
                    let near = jadpo_diag::nearest(other, ITEMS.iter().copied());
                    self.out.push(
                        Diagnostic::new(
                            &rule::SEMANTIC_REQUEST_INVALID,
                            format!("`{other}` isn't something a request holds"),
                        )
                        .at(key_span, "unknown item")
                        .reason(format!(
                            "A request holds `method:`, `path:`, `params:`, `input:`, `idempotency_key:`, `as:`, and with `as:` `sign_in:`, `strength:` and `scopes:`.{}",
                            near.map_or_else(String::new, |near| format!(
                                " Did you mean `{near}`?"
                            ))
                        ))
                        .next(match near {
                            Some(near) => format!("Use `{near}` instead of `{other}`"),
                            None => format!("Remove `{other}`"),
                        }),
                    );
                    return Ty::Error;
                }
            }
        }
        // A socket's `GET` is the socket's own (area 7, "Opening the
        // socket").
        let method = if socket {
            Some(HttpMethod::Get)
        } else {
            method
        };
        let (Some(method), Some((path, path_span))) = (method, path) else {
            if socket {
                self.request_problem(span, "A socket needs its `path:`");
            } else {
                self.request_problem(span, "A request needs its `method:` and `path:`");
            }
            return Ty::Error;
        };
        // The one route it names, by label, so the test depends on that
        // route alone; only a mistake reads them all, to list the paths.
        let word = if socket {
            jadpo_std::http::WEBSOCKET
        } else {
            method.word()
        };
        let label = format!("{word} {path}");
        let found = crate::routes::route_at(self.db, self.project, Name::new(self.db, label))
            .clone()
            .filter(|route| route.socket == socket);
        let found = match (found, socket) {
            (Some(route), _) => Some(route),
            (None, true) => None,
            (None, false) => generated_magic_link(self.db, self.project, method, &path)
                .or_else(|| generated_privacy(self.db, self.project, method, &path))
                .or_else(|| generated_unsubscribe(self.db, self.project, method, &path)),
        };
        let Some(route) = found else {
            let groups = crate::routes::groups(self.db, self.project);
            let paths: Vec<String> = groups
                .routes()
                .filter(|(_, route)| route.method == method && route.socket == socket)
                .map(|(_, route)| format!("`{}`", route.path()))
                .collect();
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_REQUEST_ROUTE_UNKNOWN,
                    format!("No route answers `{word} {path}`"),
                )
                .at(path_span, "no such route")
                .reason(if paths.is_empty() {
                    format!("The project has no `{word}` route.")
                } else if socket {
                    format!(
                        "A socket names a `WEBSOCKET` route by its path as `jadpo routes` prints it, placeholders by name; the `WEBSOCKET` routes are {}.",
                        crate::and_list(&paths)
                    )
                } else {
                    format!(
                        "A request names a route by its method and its path as `jadpo routes` prints it, placeholders by name; the `{word}` routes are {}.",
                        crate::and_list(&paths)
                    )
                })
                .next("Write the path of the route this test exercises, as `jadpo routes` lists it"),
            );
            return Ty::Error;
        };
        // Each placeholder is given once, typed by the route.
        let mut ok = !repeated;
        let mut order = Vec::new();
        for segment in &route.segments {
            let Segment::Param { name, ty } = segment else {
                continue;
            };
            order.push(name.clone());
            match params.iter().find(|(given, ..)| given == name) {
                Some((_, value, _)) => {
                    let value = value.clone();
                    self.check(&value, ty);
                }
                None => {
                    ok = false;
                    self.request_problem(
                        path_span.clone(),
                        &format!(
                            "`{}` needs `{name}` in `params:`",
                            path_text(&route.segments)
                        ),
                    );
                }
            }
        }
        for (given, value, name_span) in &params {
            if !order.contains(given) {
                ok = false;
                let _ = value;
                self.request_problem(
                    name_span.clone(),
                    &format!(
                        "`{}` has no placeholder `{given}`",
                        path_text(&route.segments)
                    ),
                );
            }
        }
        // A socket's input is each message's.
        let input_of = if socket { None } else { route.input.clone() };
        match (&input_of, input) {
            (Some(ty), Some(value)) => {
                // A generated magic-link route's input is built in.
                let expected = if jadpo_std::http::magic_link_input(ty) {
                    Ty::Opaque(ty.clone(), Vec::new())
                } else {
                    Ty::Named(ty.clone())
                };
                self.check(&value, &expected)
            }
            (Some(ty), None) => {
                ok = false;
                self.request_problem(
                    span.clone(),
                    &format!("`{}` takes an `input:` of type `{ty}`", route.label()),
                );
            }
            (None, Some(value)) => {
                ok = false;
                self.request_problem(
                    self.span(&value),
                    &format!("`{}` takes no input", route.label()),
                );
            }
            (None, None) => {}
        }
        if let Some((value, key_span)) = sent_key {
            // A `GET` changes nothing, so the runtime reads no key for it
            // (area 7, "Idempotent writes").
            if method == HttpMethod::Get {
                ok = false;
                self.infer(&value);
                self.request_problem(
                    key_span,
                    &format!("`{}` reads no `Idempotency-Key`", route.label()),
                );
            } else {
                self.check(&value, &Ty::Prim(Prim::Text));
            }
        }
        let mut user_signs_in = false;
        if let Some((value, key_span)) = caller {
            let ty = self.infer(&value);
            match super::identity::caller_kind(&ty) {
                _ if ty.has_error() => ok = false,
                _ if !route.needs_caller => {
                    ok = false;
                    self.request_problem(
                        key_span,
                        &format!(
                            "`{}` reads no credential, so no one signs in to call it",
                            route.label()
                        ),
                    );
                }
                Some(kind) => {
                    // A caller signs in through a method that signs its
                    // kind in: a browser session or an API token for a
                    // user, a service key for a service (area 8).
                    let identity = self.identity();
                    let signs_in = match kind {
                        jadpo_std::http::PrincipalKind::User => identity.sessions_store().is_some(),
                        jadpo_std::http::PrincipalKind::Service => identity.keys_store().is_some(),
                    };
                    user_signs_in = signs_in && kind == jadpo_std::http::PrincipalKind::User;
                    if !signs_in {
                        ok = false;
                        let (methods, declare) = match kind {
                            jadpo_std::http::PrincipalKind::User => (
                                "a browser session or an API token",
                                "`browser_session:` or `api_token:`",
                            ),
                            jadpo_std::http::PrincipalKind::Service => {
                                ("a service key", "`service_key:`")
                            }
                        };
                        self.out.push(
                            Diagnostic::new(
                                &rule::SEMANTIC_REQUEST_INVALID,
                                format!("Nothing signs a {} in for `as:`", kind.name()),
                            )
                            .at(key_span, "nothing to sign in with")
                            .reason(format!(
                                "A request signs in as its caller through the application's real authentication: a {} with {methods}, which `authentication {{ }}` doesn't declare.",
                                kind.name()
                            ))
                            .next(format!("Declare {declare} in `authentication.jadpo`")),
                        );
                    }
                }
                None => {
                    ok = false;
                    self.out.push(
                        Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, format!("`as:` takes a caller, not a `{ty}`"))
                            .at(self.span(&value), format!("a `{ty}`"))
                            .reason("A request signs in as a caller made with `Principal.user(user)` or `Principal.service(service)`, through the route's real authentication.")
                            .next("Pass a `Principal.user`, made from the user's record with `Principal.user(user)`"),
                    );
                }
            }
        }
        // `sign_in:` and `strength:` say how `as:`'s user signed in, so
        // each needs a user signing in (chunk A10).
        for (word, value, key_span) in std::mem::take(&mut ways) {
            let expected = if word == "sign_in" {
                jadpo_std::SignInMethod::NAME
            } else {
                jadpo_std::AuthenticationStrength::NAME
            };
            self.check(&value, &Ty::Named(expected.to_string()));
            if !user_signs_in && ok {
                ok = false;
                self.out.push(
                    Diagnostic::new(
                        &rule::SEMANTIC_REQUEST_INVALID,
                        format!("`{word}:` says how `as:`'s user signed in, and this request signs no user in"),
                    )
                    .at(key_span, "no user signs in")
                    .reason("A request signs in as `as:`'s caller; `sign_in:` and `strength:` say which way in and how strongly a user did, for a role that needs one (Policy). Without them the user signed in by magic link with one factor.")
                    .next("Give `as: Principal.user(...)`, or remove this line"),
                );
            }
        }
        // `scopes:` says which scopes `as:`'s user's token carries, so it
        // needs a user signing in, through a way in that narrows (chunk N2).
        let mut carried = None;
        if let Some((value, key_span)) = scopes {
            match self.request_scopes(value.as_ref(), &key_span) {
                Some(_) if !user_signs_in && ok => {
                    ok = false;
                    self.out.push(
                        Diagnostic::new(
                            &rule::SEMANTIC_REQUEST_INVALID,
                            "`scopes:` says which scopes `as:`'s user's token carries, and this request signs no user in",
                        )
                        .at(key_span, "no user signs in")
                        .reason("With `scopes:`, `as:`'s user signs in with an external token carrying those scopes, narrowed as a token issued to another application is (Policy, \"Scopes\").")
                        .next("Give `as: Principal.user(...)`, or remove this line"),
                    );
                }
                Some(tokens) => carried = Some(tokens.join(" ")),
                None => ok = false,
            }
        }
        if !ok {
            return Ty::Error;
        }
        self.facts.requests.insert(
            node_key(record.syntax()),
            RequestFact {
                route: route.key.clone(),
                params: order,
                scopes: carried,
            },
        );
        let output = route.output.clone().unwrap_or(Ty::Prim(Prim::Unit));
        if socket {
            // A socket the client only listens on takes no message (chunk
            // WS2b): `Unit` stands for none.
            let receives = match &route.input {
                Some(input) => Ty::Named(input.clone()),
                None if route.listens() => Ty::Prim(Prim::Unit),
                None => Ty::Error,
            };
            // What it hears of its route's channel (chunk WS2).
            let heard = match &route.subscribe {
                Some(channel) => crate::channels::analysis(self.db, self.project)
                    .get(channel)
                    .map_or(Ty::Error, crate::channels::ChannelFacts::message_ty),
                None => Ty::Prim(Prim::Unit),
            };
            return Ty::Opaque(TEST_SOCKET.to_string(), vec![receives, output, heard]);
        }
        Ty::Opaque(RESPONSE.to_string(), vec![output])
    }

    /// `scopes: [OAuthScope.todos_read]`'s scope-tokens (chunk N2): each a
    /// scope `external_token: { scopes: }` declares, given once, in a
    /// list, which may be empty for a token carrying none. `None` when it
    /// isn't, once reported.
    fn request_scopes(
        &mut self,
        value: Option<&Expr>,
        key_span: &jadpo_diag::Span,
    ) -> Option<Vec<String>> {
        let identity = self.identity();
        if !identity.external_narrows() {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_REQUEST_INVALID,
                    "`scopes:` gives a token's scopes, and no way in narrows its tokens",
                )
                .at(key_span.clone(), "nothing to narrow")
                .reason("`scopes:` signs `as:`'s user in with an external token carrying those scopes, and `external_token:` declares no `scopes:`, so no token is narrowed.")
                .next("Declare the scopes in `external_token: { scopes: }`, or remove this line"),
            );
            return None;
        }
        let Some(Expr::ListExpr(list)) = value else {
            let at = value.map_or_else(|| key_span.clone(), |value| self.span(value));
            self.scopes_problem(
                at,
                "`scopes:` takes a list of scopes, `[OAuthScope.<name>]`",
            );
            return None;
        };
        let mut out: Vec<String> = Vec::new();
        let mut named: Vec<String> = Vec::new();
        for item in list.exprs() {
            let at = self.span(&item);
            let name = dotted(&item).and_then(|(first, rest)| {
                let [only] = rest.as_slice() else {
                    return None;
                };
                (tree::name_ref_text(&first)?.as_str()
                    == jadpo_std::standard::security::OAUTH_SCOPE)
                    .then(|| tree::name_ref_text(only))?
            });
            let Some(name) = name else {
                self.scopes_problem(at, "`scopes:` lists scopes, each `OAuthScope.<name>`");
                return None;
            };
            let external = identity
                .external_scopes
                .iter()
                .flatten()
                .find(|scope| scope.name == name);
            let Some(scope) = external else {
                self.scopes_problem(
                    at,
                    &format!("`OAuthScope.{name}` isn't a scope `external_token:` declares"),
                );
                return None;
            };
            if named.contains(&name) {
                self.scopes_problem(at, &format!("`OAuthScope.{name}` is listed twice"));
                return None;
            }
            named.push(name);
            out.push(scope.token.clone());
        }
        Some(out)
    }

    fn scopes_problem(&mut self, span: jadpo_diag::Span, message: &str) {
        self.out.push(
            Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, message.to_string())
                .at(span, "not a declared scope")
                .reason("`scopes:` lists the scopes `as:`'s user's external token carries, each once, as `OAuthScope.<name>` naming a scope `external_token: { scopes: }` declares; `[]` is a token carrying none.")
                .next("List the token's scopes as `[OAuthScope.<name>]`"),
        );
    }

    /// `request { method: HttpMethod.get link: ... range: ... }`: a file's
    /// signed link, as a client follows it (area 16, "Downloading"). `link:`
    /// is the `File` an output holds, or a link written as text, to test
    /// one that was altered.
    fn download_request(&mut self, record: &ast::RecordExpr, link: &ast::Member) -> Ty {
        let mut ok = true;
        let mut method = false;
        for (key, member) in tree::members(record.member_list()) {
            let word = tree::name_text(&key).unwrap_or_default();
            let span = self.span(&key);
            match word.as_str() {
                "link" => {}
                "method" => {
                    let is_get = member.value().and_then(|value| dotted(&value)).is_some_and(
                        |(first, rest)| {
                            tree::name_ref_text(&first).as_deref() == Some(HttpMethod::NAME)
                                && matches!(rest.as_slice(), [only] if tree::name_ref_text(only).as_deref() == Some("get"))
                        },
                    );
                    if is_get {
                        method = true;
                    } else {
                        ok = false;
                        self.request_problem(
                            span,
                            "A file's link is followed with `method: HttpMethod.get`",
                        );
                    }
                }
                "range" => {
                    if let Some(value) = member.value() {
                        self.check(&value, &Ty::Prim(Prim::Text));
                    }
                }
                other => {
                    ok = false;
                    self.request_problem(
                        span,
                        &format!(
                            "A request with `link:` holds `method:` and `range:`, not `{other}:`"
                        ),
                    );
                    self.skip_member(&member);
                }
            }
        }
        if !method {
            ok = false;
            let span = self.span(link);
            self.request_problem(span, "A request needs its `method:`");
        }
        let Some(value) = link.value() else {
            return Ty::Error;
        };
        let linked = self.infer(&value);
        let is_file = matches!(
            linked.strip_nullable(),
            Ty::Opaque(name, _) if name == jadpo_std::files::FILE
        ) || matches!(linked.strip_nullable(), Ty::Prim(Prim::Text));
        if !linked.has_error() && !is_file {
            ok = false;
            let span = self.span(&value);
            self.request_problem(
                span,
                "`link:` takes a `File` from a response's output, or a link as text",
            );
        }
        if !ok || linked.has_error() {
            return Ty::Error;
        }
        self.facts.downloads.insert(node_key(record.syntax()));
        Ty::Opaque(
            RESPONSE.to_string(),
            vec![Ty::Opaque(DOWNLOADED.to_string(), Vec::new())],
        )
    }

    /// `request { method: HttpMethod.put upload: ... body: ... }`: a file
    /// sent to a slot's address, as a client sends one (area 16,
    /// "Uploading"). `upload:` is the `UploadSlot` a response gave, or an
    /// address as text, to test one that was altered; `content_type:`,
    /// `content_encoding:` and `file_name:` are what it says of itself;
    /// `part:` is which part of a slot in parts it is, and `dropped: true`
    /// ends the body's connection before its last byte.
    fn upload_request(&mut self, record: &ast::RecordExpr, slot: &ast::Member) -> Ty {
        let mut ok = true;
        let mut method = false;
        let mut body = false;
        for (key, member) in tree::members(record.member_list()) {
            let word = tree::name_text(&key).unwrap_or_default();
            let span = self.span(&key);
            match word.as_str() {
                "upload" => {}
                "method" => {
                    let is_put = member.value().and_then(|value| dotted(&value)).is_some_and(
                        |(first, rest)| {
                            tree::name_ref_text(&first).as_deref() == Some(HttpMethod::NAME)
                                && matches!(rest.as_slice(), [only] if tree::name_ref_text(only).as_deref() == Some("put"))
                        },
                    );
                    if is_put {
                        method = true;
                    } else {
                        ok = false;
                        self.request_problem(
                            span,
                            "A file is sent to a slot with `method: HttpMethod.put`",
                        );
                    }
                }
                "body" => {
                    body = true;
                    if let Some(value) = member.value() {
                        self.check(&value, &Ty::Prim(Prim::Bytes));
                    }
                }
                "content_type" | "content_encoding" | "file_name" => {
                    if let Some(value) = member.value() {
                        self.check(&value, &Ty::Prim(Prim::Text));
                    }
                }
                "part" => {
                    if let Some(value) = member.value() {
                        self.check(&value, &Ty::Prim(Prim::Int));
                    }
                }
                "dropped" => {
                    if let Some(value) = member.value() {
                        self.check(&value, &Ty::Prim(Prim::Bool));
                    }
                }
                other => {
                    ok = false;
                    self.request_problem(
                        span,
                        &format!(
                            "A request with `upload:` holds `method:`, `body:`, `content_type:`, `content_encoding:`, `file_name:`, `part:` and `dropped:`, not `{other}:`"
                        ),
                    );
                    self.skip_member(&member);
                }
            }
        }
        if !method || !body {
            ok = false;
            let span = self.span(slot);
            self.request_problem(
                span,
                "A request with `upload:` needs its `method:` and `body:`",
            );
        }
        let Some(value) = slot.value() else {
            return Ty::Error;
        };
        let given = self.infer(&value);
        let is_slot = matches!(
            given.strip_nullable(),
            Ty::Opaque(name, _) if name == jadpo_std::files::UPLOAD_SLOT
        ) || matches!(given.strip_nullable(), Ty::Prim(Prim::Text));
        if !given.has_error() && !is_slot {
            ok = false;
            let span = self.span(&value);
            self.request_problem(
                span,
                "`upload:` takes an `UploadSlot` from a response's output, or an address as text",
            );
        }
        if !ok || given.has_error() {
            return Ty::Error;
        }
        self.facts.uploads.insert(node_key(record.syntax()));
        Ty::Opaque(
            RESPONSE.to_string(),
            vec![Ty::Opaque(SENT.to_string(), Vec::new())],
        )
    }

    fn request_problem(&mut self, span: jadpo_diag::Span, message: &str) {
        self.out.push(
            Diagnostic::new(&rule::SEMANTIC_REQUEST_INVALID, message.to_string())
                .at(span, "doesn't fit the route")
                .reason("A request gives the route's method, its path as `jadpo routes` prints it, each placeholder in `params:` and, when the route takes one, its `input:`; a request but a `GET` may give the `Idempotency-Key` it sends in `idempotency_key:`.")
                .next("Give the request what its route takes"),
        );
    }

    /// The values inside a request already reported, read so their names
    /// count as used.
    fn skip_members(&mut self, record: &ast::RecordExpr) {
        for (_, member) in tree::members(record.member_list()) {
            self.skip_member(&member);
        }
    }

    /// One item already reported, its value or its block's values read so
    /// their names count as used.
    fn skip_member(&mut self, member: &ast::Member) {
        // `scopes:` names declared scopes, not values to read (chunk N2).
        if member
            .member_key()
            .is_some_and(|key| tree::written(key.syntax()) == "scopes")
        {
            return;
        }
        if let Some(value) = member.value() {
            self.infer(&value);
        }
        for (_, inner) in tree::members(member.block()) {
            if let Some(value) = inner.value() {
                self.infer(&value);
            }
        }
    }
}

/// An item or placeholder a request gives a second time.
fn duplicate(
    headline: String,
    again: jadpo_diag::Span,
    first: jadpo_diag::Span,
    reason: &str,
    next: String,
) -> Diagnostic {
    Diagnostic::new(&rule::SEMANTIC_REQUEST_ITEM_DUPLICATE, headline)
        .at(again, "given again")
        .also(first, "first given here")
        .reason(reason)
        .next(next)
}

/// The magic-link route the runtime generates at `method` and `path`
/// (area 8, "Magic links"), which a route test calls as it calls one of
/// the app's own (area 8, "In development and tests"): named by its graph
/// node, taking the built-in input the API record names
/// (`MagicLinkAsk`, `MagicLinkConfirmation`, `MagicLinkCode`) and
/// answering `MagicLinkConfirmed` or `MagicLinkToken`. Anyone may call
/// each, so none signs in with `as:`.
fn generated_magic_link(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    method: HttpMethod,
    path: &str,
) -> Option<crate::routes::RouteShape> {
    use jadpo_std::http::MagicLinkStep;
    let generated = crate::routes::generated::generating(db, project);
    let (path_segments, api_tokens) = generated.values().flatten().find_map(|what| match what {
        crate::routes::generated::Generating::MagicLink { path, api_tokens } => {
            Some((path.clone(), *api_tokens))
        }
        _ => None,
    })?;
    let step = MagicLinkStep::ALL.into_iter().find(|step| {
        (*step != MagicLinkStep::Redeem || api_tokens)
            && step.method() == method
            && format!("/{}", step.segments(&path_segments).join("/")) == path
    })?;
    let label = format!("{} {path}", method.word());
    Some(crate::routes::RouteShape {
        key: crate::graph::registry(db, project).key(
            jadpo_graph::Kind::GeneratedRoute,
            &label,
            None,
        ),
        method,
        segments: step
            .segments(&path_segments)
            .into_iter()
            .map(Segment::Fixed)
            .collect(),
        input: Some(step.input().to_string()),
        output: step
            .output()
            .map(|output| Ty::Opaque(output.to_string(), Vec::new())),
        needs_caller: false,
        socket: false,
        subscribe: None,
        listens: false,
    })
}

/// A bulk email's unsubscribe (area 16, "Bulk mail"; chunk L2e), which a
/// route test calls with the token `email.sent` gives, open to anyone.
fn generated_unsubscribe(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    method: HttpMethod,
    path: &str,
) -> Option<crate::routes::RouteShape> {
    let generated = crate::routes::generated::generating(db, project);
    generated
        .values()
        .flatten()
        .find(|what| matches!(what, crate::routes::generated::Generating::Unsubscribe))?;
    let segments = jadpo_std::email::UNSUBSCRIBE_PATH;
    if method != HttpMethod::Post || format!("/{}", segments.join("/")) != path {
        return None;
    }
    let label = format!("{} {path}", method.word());
    Some(crate::routes::RouteShape {
        key: crate::graph::registry(db, project).key(
            jadpo_graph::Kind::GeneratedRoute,
            &label,
            None,
        ),
        method,
        segments: segments
            .iter()
            .map(|text| Segment::Fixed(text.to_string()))
            .collect(),
        input: Some(jadpo_std::email::EMAIL_UNSUBSCRIBE.to_string()),
        output: None,
        needs_caller: false,
        socket: false,
        subscribe: None,
        listens: false,
    })
}

/// The routes `privacy:` generates (area 15, "Data requests"), which a
/// route test calls as it calls one of the app's own, named by its graph
/// node and taking the built-in input the API record names. The two a
/// signed-in person calls need a caller; the rest are open to anyone.
fn generated_privacy(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    method: HttpMethod,
    path: &str,
) -> Option<crate::routes::RouteShape> {
    use jadpo_std::http::PrivacyStep;
    let generated = crate::routes::generated::generating(db, project);
    let (path_segments, self_service) =
        generated.values().flatten().find_map(|what| match what {
            crate::routes::generated::Generating::Privacy { path, self_service } => {
                Some((path.clone(), *self_service))
            }
            _ => None,
        })?;
    let step = PrivacyStep::ALL.into_iter().find(|step| {
        (self_service || !step.self_service())
            && step.method() == method
            && format!("/{}", step.segments(&path_segments).join("/")) == path
    })?;
    let label = format!("{} {path}", method.word());
    Some(crate::routes::RouteShape {
        key: crate::graph::registry(db, project).key(
            jadpo_graph::Kind::GeneratedRoute,
            &label,
            None,
        ),
        method,
        segments: step
            .segments(&path_segments)
            .into_iter()
            .map(Segment::Fixed)
            .collect(),
        input: step.input().map(str::to_string),
        output: step
            .output()
            .map(|output| Ty::Opaque(output.to_string(), Vec::new())),
        needs_caller: step.authentication().needs_caller(),
        socket: false,
        subscribe: None,
        listens: false,
    })
}

/// A route test's response's fields (`status`, `code`, `output`), with
/// their types for a response whose output is `args`' one.
pub(super) fn response_members(args: &[Ty]) -> Vec<(&'static str, Ty)> {
    // A file sent to a slot's address: its status, and nothing back.
    if matches!(args.first(), Some(Ty::Opaque(name, _)) if name == SENT) {
        return vec![
            ("status", Ty::Prim(Prim::Int)),
            ("code", Ty::Prim(Prim::Text).nullable()),
        ];
    }
    // A file's link followed: the bytes it read in place of an output.
    if matches!(args.first(), Some(Ty::Opaque(name, _)) if name == DOWNLOADED) {
        return vec![
            ("status", Ty::Prim(Prim::Int)),
            ("code", Ty::Prim(Prim::Text).nullable()),
            ("body", Ty::Prim(Prim::Bytes).nullable()),
        ];
    }
    // A streaming route's: the text of each `piece` event in place of an
    // output, and `code` the `error` event's (area 7, "Streaming a
    // model's answer"; chunk 5.5v6).
    if args.first().is_some_and(crate::routes::streams) {
        return vec![
            ("status", Ty::Prim(Prim::Int)),
            ("code", Ty::Prim(Prim::Text).nullable()),
            ("pieces", Ty::List(Box::new(Ty::Prim(Prim::Text)))),
        ];
    }
    vec![
        ("status", Ty::Prim(Prim::Int)),
        ("code", Ty::Prim(Prim::Text).nullable()),
        (
            "output",
            match args.first() {
                Some(output) => output.clone().nullable(),
                None => Ty::Error,
            },
        ),
    ]
}
