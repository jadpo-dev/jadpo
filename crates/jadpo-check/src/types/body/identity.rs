//! Area 8 in bodies: a caller made from its record in a test, fixture or
//! seed (`Principal.user(user)`, question 10), reading a caller's fields
//! (`caller.id`, `caller.subject`, `caller.strength`, question 2), and an
//! action starting or ending the request's session (`sessions.start(user_id)`,
//! `sessions.end()`, question 9).

use jadpo_diag::{Diagnostic, rule};
use jadpo_std::http::{ISSUED_KEY, ISSUED_TOKEN, PrincipalKind, SessionOp};
use jadpo_syntax::ast::{self, AstNode};

use super::facts::{Reach, node_key};
use super::{Body, CallKind, Context};
use crate::identity::{PRINCIPAL, PRINCIPAL_FIELDS};
use crate::types::ty::{Prim, Ty};

/// The kind of caller a type is: `Principal.user` is a user.
pub(super) fn caller_kind(ty: &Ty) -> Option<PrincipalKind> {
    match ty.strip_nullable() {
        Ty::Opaque(name, _) => [PrincipalKind::User, PrincipalKind::Service]
            .into_iter()
            .find(|kind| kind.type_name() == name),
        _ => None,
    }
}

/// The fields of the built-in objects sign-in gives code (area 8, area
/// 16): `FirstSignIn`, which the runtime gives `on_first_sign_in:`'s
/// action (the way in, the address and whether it was proved, the
/// provider's or token's subject and the name a provider's profile gives);
/// `MagicLinkRequest`, which `magic_link: { send: }`'s action is given; and
/// `MagicLinkEmail`, which the application's own sign-in email picks from.
pub(crate) fn first_sign_in_fields(
    identity: &crate::identity::Identity,
    ty: &Ty,
) -> Option<Vec<(&'static str, Ty)>> {
    match ty.strip_nullable() {
        Ty::Opaque(name, args) if args.is_empty() => sign_in_object_fields(identity, name),
        _ => None,
    }
}

/// The fields of the built-in sign-in object called `name`: with
/// `MagicLinkRedeemed`, which `magic_links.redeem` gives, the user's `id`
/// typed as the user entity's.
pub(crate) fn sign_in_object_fields(
    identity: &crate::identity::Identity,
    name: &str,
) -> Option<Vec<(&'static str, Ty)>> {
    use jadpo_std::email::{
        MAGIC_LINK_EMAIL_TYPE, MAGIC_LINK_EMAIL_TYPE_FIELDS, MAGIC_LINK_REQUEST,
    };
    match name {
        // What a test's provider says about the person (chunk A7b).
        jadpo_std::http::TEST_ACCOUNT => Some(vec![
            ("subject", Ty::Prim(Prim::Text)),
            ("email", Ty::Prim(Prim::Email).nullable()),
            ("email_verified", Ty::Prim(Prim::Bool)),
            ("name", Ty::Prim(Prim::Text).nullable()),
            // The company the account belongs to, which the provider's ID
            // token names (Google's `hd`, Microsoft's `tid`), and how
            // strongly the person signed in, its `amr` (chunk A10).
            ("organisation", Ty::Prim(Prim::Text).nullable()),
            (
                "strength",
                Ty::Named(jadpo_std::AuthenticationStrength::NAME.to_string()).nullable(),
            ),
        ]),
        // How a socket ended, which `closed:` passes on (area 7, "When a
        // socket opens and closes").
        jadpo_std::http::SOCKET_CLOSE => Some(vec![
            ("code", Ty::Prim(Prim::Int)),
            ("reason", Ty::Prim(Prim::Text)),
        ]),
        jadpo_std::http::FIRST_SIGN_IN => Some(vec![
            ("method", method()),
            ("address", Ty::Prim(Prim::Email).nullable()),
            ("address_verified", Ty::Prim(Prim::Bool)),
            ("subject", Ty::Prim(Prim::Text).nullable()),
            ("name", Ty::Prim(Prim::Text).nullable()),
        ]),
        MAGIC_LINK_EMAIL_TYPE => Some(
            MAGIC_LINK_EMAIL_TYPE_FIELDS
                .iter()
                .map(|(field, builtin)| (*field, Ty::Prim(*builtin)))
                .collect(),
        ),
        MAGIC_LINK_REQUEST => Some(vec![
            ("address", Ty::Prim(Prim::Email)),
            ("sign_in_link", Ty::Prim(Prim::Url)),
            ("code", Ty::Prim(Prim::SignInCode)),
            ("expires_at", Ty::Prim(Prim::Instant)),
            ("locale", Ty::Named(jadpo_std::LOCALE.to_string())),
        ]),
        // What a privacy email's built-in types hold (area 16, "Every
        // built-in email").
        name if jadpo_std::email::privacy_type_fields(name).is_some() => Some(
            jadpo_std::email::privacy_type_fields(name)
                .unwrap_or_default()
                .iter()
                .map(|(field, filled)| (*field, crate::types::table::filled_ty(*filled)))
                .collect(),
        ),
        // What the generated privacy routes are sent and answer (area 15).
        jadpo_std::http::PRIVACY_ASK => Some(vec![
            ("address", Ty::Prim(Prim::Email)),
            (
                "locale",
                Ty::Named(jadpo_std::LOCALE.to_string()).nullable(),
            ),
        ]),
        jadpo_std::http::PRIVACY_CONFIRMATION => Some(vec![
            ("token", Ty::Prim(Prim::SignInToken).nullable()),
            (
                "kind",
                Ty::Named(jadpo_std::PrivacyRequestKind::NAME.to_string()),
            ),
        ]),
        jadpo_std::http::PRIVACY_CANCELLATION => {
            Some(vec![("token", Ty::Prim(Prim::SignInToken).nullable())])
        }
        jadpo_std::http::PRIVACY_DOWNLOAD => {
            Some(vec![("token", Ty::Prim(Prim::SignInToken).nullable())])
        }
        // What a route test sends a bulk email's unsubscribe (chunk L2e).
        jadpo_std::email::EMAIL_UNSUBSCRIBE => {
            Some(vec![("token", Ty::Prim(Prim::Text).nullable())])
        }
        jadpo_std::http::PRIVACY_REQUEST_ACCEPTED => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            (
                "kind",
                Ty::Named(jadpo_std::PrivacyRequestKind::NAME.to_string()),
            ),
            ("deadline", Ty::Prim(Prim::Instant)),
        ]),
        // A data request's events (area 15, "Deadlines and events").
        jadpo_std::http::PRIVACY_REQUEST_RECEIVED => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("user_id", user_id(identity)),
            (
                "kind",
                Ty::Named(jadpo_std::PrivacyRequestKind::NAME.to_string()),
            ),
            (
                "source",
                Ty::Named(jadpo_std::PrivacyRequestSource::NAME.to_string()),
            ),
            ("deadline", Ty::Prim(Prim::Instant)),
        ]),
        jadpo_std::http::PRIVACY_ERASURE_SCHEDULED => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("user_id", user_id(identity)),
            ("erases_at", Ty::Prim(Prim::Instant)),
            ("cancel_link", Ty::Prim(Prim::Url)),
        ]),
        jadpo_std::http::PRIVACY_EXPORT_READY => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("user_id", user_id(identity)),
            ("download_link", Ty::Prim(Prim::Url)),
            ("expires_at", Ty::Prim(Prim::Instant)),
        ]),
        jadpo_std::http::PRIVACY_ERASURE_COMPLETED => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("user_id", user_id(identity)),
            ("completed_at", Ty::Prim(Prim::Instant)),
        ]),
        jadpo_std::http::PRIVACY_REQUEST_OVERDUE => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("user_id", user_id(identity)),
            (
                "kind",
                Ty::Named(jadpo_std::PrivacyRequestKind::NAME.to_string()),
            ),
            ("deadline", Ty::Prim(Prim::Instant)),
        ]),
        // What acting as an OAuth provider gives code (area 8, "Acting as
        // an OAuth provider").
        jadpo_std::oauth::OAUTH_REQUEST => Some(vec![
            ("request_id", Ty::Prim(Prim::Uuid)),
            ("client_id", Ty::Prim(Prim::Uuid)),
            ("client_name", Ty::Prim(Prim::Text)),
            ("redirect_host", Ty::Prim(Prim::Text)),
            (
                "scopes",
                Ty::List(Box::new(Ty::Opaque(
                    jadpo_std::oauth::OAUTH_REQUESTED_SCOPE.to_string(),
                    Vec::new(),
                ))),
            ),
            ("openid", Ty::Prim(Prim::Bool)),
        ]),
        jadpo_std::oauth::OAUTH_REQUESTED_SCOPE => Some(vec![
            ("token", Ty::Prim(Prim::Text)),
            ("description", Ty::Prim(Prim::Text)),
        ]),
        jadpo_std::oauth::OAUTH_REDIRECT => Some(vec![("address", Ty::Prim(Prim::Url))]),
        jadpo_std::oauth::REGISTERED_CLIENT => Some(vec![
            ("client_id", Ty::Prim(Prim::Uuid)),
            ("client_secret", Ty::Prim(Prim::ClientSecret).nullable()),
        ]),
        jadpo_std::oauth::ISSUED_CLIENT => Some(vec![
            ("client_id", Ty::Prim(Prim::Uuid)),
            ("name", Ty::Prim(Prim::Text)),
            ("redirect_uris", Ty::List(Box::new(Ty::Prim(Prim::Url)))),
            ("confidential", Ty::Prim(Prim::Bool)),
            ("registered_at", Ty::Prim(Prim::Instant)),
            ("service_id", service_id(identity).nullable()),
        ]),
        jadpo_std::http::MAGIC_LINK_REDEEMED => Some(vec![
            ("user_id", user_id(identity)),
            ("return_to", Ty::Prim(Prim::Text)),
        ]),
        // The events every sign-in publishes (area 8, "Events"; chunk
        // 7.3b4), in the order `test_built_fields` lists them.
        jadpo_std::http::SIGNED_IN => Some(vec![
            ("user_id", user_id(identity)),
            ("method", method()),
            ("first_time", Ty::Prim(Prim::Bool)),
        ]),
        jadpo_std::http::SIGN_IN_REFUSED => Some(vec![
            ("method", method()),
            (
                "reason",
                Ty::Named(jadpo_std::SignInRefusal::NAME.to_string()),
            ),
            ("user_id", user_id(identity).nullable()),
        ]),
        jadpo_std::http::SIGN_IN_CODES_DISABLED => Some(vec![
            ("user_id", user_id(identity).nullable()),
            ("until", Ty::Prim(Prim::Instant)),
        ]),
        // What a route test sends the generated magic-link routes, and
        // what the confirmation and the redemption answer (area 8, "In
        // development and tests"), as the API record names them.
        jadpo_std::http::MAGIC_LINK_ASK => Some(vec![
            ("address", Ty::Prim(Prim::Email)),
            ("return_to", Ty::Prim(Prim::Text).nullable()),
            (
                "locale",
                Ty::Named(jadpo_std::LOCALE.to_string()).nullable(),
            ),
        ]),
        jadpo_std::http::MAGIC_LINK_CONFIRMATION => Some(vec![
            ("token", Ty::Prim(Prim::SignInToken).nullable()),
            ("address", Ty::Prim(Prim::Email).nullable()),
            ("code", Ty::Prim(Prim::SignInCode).nullable()),
        ]),
        jadpo_std::http::MAGIC_LINK_CODE => Some(vec![
            ("address", Ty::Prim(Prim::Email)),
            ("code", Ty::Prim(Prim::SignInCode)),
        ]),
        jadpo_std::http::MAGIC_LINK_CONFIRMED => Some(vec![("return_to", Ty::Prim(Prim::Text))]),
        jadpo_std::http::MAGIC_LINK_TOKEN => Some(vec![("token", Ty::Prim(Prim::ApiToken))]),
        // A grant its provider no longer honours (area 11, "Calling with a
        // grant"; chunk K12b): its connection's name and its owner's `id`.
        jadpo_std::http::GRANT_REVOKED => Some(vec![
            ("connection", Ty::Prim(Prim::Text)),
            ("owner_id", Ty::Prim(Prim::Uuid)),
        ]),
        // A passkey's own events (chunk 5.5z2).
        jadpo_std::http::PASSKEY_ADDED | jadpo_std::http::PASSKEY_REMOVED => Some(vec![
            ("user_id", user_id(identity)),
            ("passkey_id", Ty::Prim(Prim::Uuid)),
        ]),
        _ => None,
    }
}

/// The user entity's `id`, as a sign-in object names its user.
fn user_id(identity: &crate::identity::Identity) -> Ty {
    identity
        .variant(PrincipalKind::User)
        .map_or(Ty::Prim(Prim::Uuid), |variant| {
            Ty::Field(variant.entity.clone(), vec!["id".to_string()])
        })
}

/// The principal's service entity's `id`, or a `Uuid` when it declares
/// none.
fn service_id(identity: &crate::identity::Identity) -> Ty {
    identity
        .variant(PrincipalKind::Service)
        .map_or(Ty::Prim(Prim::Uuid), |variant| {
            Ty::Field(variant.entity.clone(), vec!["id".to_string()])
        })
}

fn method() -> Ty {
    Ty::Named(jadpo_std::SignInMethod::NAME.to_string())
}

impl Body<'_> {
    /// `caller.<field>` for a caller of kind `kind`; `None` when `receiver`
    /// isn't a caller.
    pub(super) fn caller_field(
        &mut self,
        receiver: &Ty,
        name: &ast::NameRef,
        node: &ast::FieldExpr,
    ) -> Option<Ty> {
        let field = super::text(name);
        let span = self.span(name);
        let listed: Vec<String> = PRINCIPAL_FIELDS.iter().map(|f| format!("`{f}`")).collect();
        if let Ty::Opaque(whole, _) = receiver.strip_nullable()
            && whole == PRINCIPAL
        {
            self.out.push(
                Diagnostic::new(&rule::TYPE_UNKNOWN_FIELD, format!("`Principal` has no field `{field}`"))
                    .at(span, "either kind of caller")
                    .reason(format!(
                        "A `Principal` is a user or a service, whose fields are typed by its entity, so code takes the kind it needs, `Principal.user`, and reads its {}.",
                        crate::and_list(&listed)
                    ))
                    .next("Take a `Principal.user` or a `Principal.service` instead"),
            );
            return Some(Ty::Error);
        }
        let kind = caller_kind(receiver)?;
        let found = self.identity().field_type(kind, &field);
        let Some(ty) = found else {
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_UNKNOWN_FIELD,
                    format!("`{}` has no field `{field}`", kind.type_name()),
                )
                .at(span, "not a caller's field")
                .reason(format!(
                    "A caller's fields are {}; a role, a tenant or an email is read from its entity, by its `id`.",
                    crate::and_list(&listed)
                ))
                .next("Read the field from the caller's record, found by its `id`"),
            );
            return Some(Ty::Error);
        };
        self.facts.fields.insert(
            node_key(node.syntax()),
            (kind.type_name().to_string(), vec![field]),
        );
        Some(ty)
    }

    /// `Principal.user(record)`: a caller made from its entity's record,
    /// only in tests, fixtures and seeds, since application code gets a
    /// caller only by signing in (area 8, question 10).
    pub(super) fn caller_call(
        &mut self,
        kind: PrincipalKind,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        if self.context != Context::Test {
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_PRINCIPAL_CONSTRUCTION,
                    format!("{} can't make a caller", super::capital(self.context.with_a())),
                )
                .at(span, "made from a record")
                .reason(format!(
                    "A caller only comes from signing in; tests, fixtures and seeds make one from a record with `{written}(...)`, and application code takes it as a parameter a route passes."
                ))
                .next(format!(
                    "Take a `{}` parameter, which the route passes as `current_principal.{}`",
                    kind.type_name(),
                    kind.name()
                )),
            );
            self.args_only(call);
            return (Ty::Error, CallKind::Other, Reach::Unknown);
        }
        let identity = self.identity();
        let Some(variant) = identity.variant(kind) else {
            if !identity.written.contains(&kind) {
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_AUTH_PRINCIPAL_VARIANT_UNKNOWN,
                        format!("`principal {{ }}` declares no `{}:`", kind.name()),
                    )
                    .at(span, "not declared")
                    .reason(format!(
                        "A caller is made from the record of the entity the principal's `{}:` names; it declares {}.",
                        kind.name(),
                        identity.kinds_line()
                    ))
                    .next(format!("Declare `{}: {{ subject: <Entity>.<field> }}` in `principal {{ }}`", kind.name())),
                );
            }
            self.args_only(call);
            return (Ty::Error, CallKind::Other, Reach::Unknown);
        };
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let record = Ty::Named(variant.entity.clone());
        match args.as_slice() {
            [arg] if arg.name().is_none() => {
                if let Some(value) = arg.expr() {
                    self.check(&value, &record);
                }
            }
            _ => {
                let at = call
                    .arg_list()
                    .map_or_else(|| self.span(call), |list| self.span(&list));
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_ARGUMENT_COUNT,
                        format!("`{written}` takes one `{}`", variant.entity),
                    )
                    .at(at, format!("{} given", args.len()))
                    .reason(format!(
                        "A {} caller is made from its record, a `{}`.",
                        kind.name(),
                        variant.entity
                    ))
                    .next(format!("Pass the `{}` record", variant.entity)),
                );
                self.args_only(call);
                return (Ty::Error, CallKind::Other, Reach::Unknown);
            }
        }
        (
            Ty::Opaque(kind.type_name().to_string(), Vec::new()),
            CallKind::Pure(format!("{written}(...)")),
            Reach::Caller(kind),
        )
    }

    /// `sessions.start(user_id)`, `sessions.end()`, `sessions.issue_token`,
    /// `.tokens` and `.revoke_token`, and the service entity's
    /// `issue_key`, `keys` and `revoke_key`: only in an action, which keeps
    /// what they write in its transaction; for a session, the runtime sets
    /// or clears its cookies on the route's response (area 8, question 9).
    pub(super) fn session_call(
        &mut self,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        if op.magic_link() {
            return self.magic_link_call(op, call, callee, written);
        }
        if op.test_passkey() {
            return self.test_passkey_call(op, call, callee, written);
        }
        if op == SessionOp::TestProviderSignIn {
            return self.test_provider_call(call, callee, written);
        }
        let span = self.span(callee);
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if self.context != Context::Action {
            let who = super::capital(self.context.with_a());
            let does = match op {
                SessionOp::Start => "starts the session of the request a route answers".to_string(),
                SessionOp::End => "ends the session of the request a route answers".to_string(),
                SessionOp::Tokens | SessionOp::BrowserSessions | SessionOp::Keys => format!(
                    "reads the {} the runtime keeps, which an action reads, or a `GET` route that runs it",
                    match op {
                        SessionOp::Tokens => "tokens",
                        SessionOp::BrowserSessions => "browser sessions",
                        _ => "keys",
                    }
                ),
                SessionOp::RevokeBrowserSession => "writes the browser sessions the runtime keeps, in the transaction of the action that calls it".to_string(),
                _ => format!(
                    "writes the {} the runtime keeps, in the transaction of the action that calls it",
                    if op.on_service() { "keys" } else { "tokens" }
                ),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_SESSIONS_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(if op.reads_only() {
                    format!("`{written}` {does}.")
                } else {
                    format!("`{written}` {does}, so only an action calls it.")
                })
                .next(match op {
                    SessionOp::Start | SessionOp::End => {
                        format!("Call `{written}` in the action a sign-in or sign-out route runs")
                    }
                    SessionOp::Tokens | SessionOp::BrowserSessions | SessionOp::Keys => {
                        format!("Call `{written}` in an action, or run it from a `GET` route")
                    }
                    _ => format!("Call `{written}` in an action"),
                }),
            );
            return failed(self);
        }
        let identity = self.identity();
        let method = op.method();
        let kind = if op.on_service() {
            PrincipalKind::Service
        } else {
            PrincipalKind::User
        };
        // `sessions.end()` ends a browser session or an API token.
        let available = match op {
            SessionOp::End => identity.sessions_store().is_some(),
            _ => identity.built(method),
        };
        let declared = identity.methods.iter().any(|m| {
            m.method == method
                || (op == SessionOp::End && m.method == jadpo_std::AuthenticationMethod::ApiToken)
        });
        let variant = identity.variant(kind).cloned().filter(|_| available);
        let Some(variant) = variant else {
            // Nothing to issue for: what is missing is reported where it
            // is declared, or here when nothing is.
            if !declared {
                self.out.push(crate::identity::needs_method(
                    written,
                    method,
                    op == SessionOp::End,
                    span,
                ));
            }
            return failed(self);
        };
        let entity = variant.entity.clone();
        let id = |of: &str| Ty::Field(of.to_string(), vec!["id".to_string()]);
        // Each parameter's name, how a message describes it, and its type.
        type Param<'a> = (&'a str, &'a str, Ty);
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::Start => (
                vec![("user", "the user's", id(&entity))],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::End => (Vec::new(), Ty::Prim(Prim::Unit)),
            SessionOp::IssueToken => (
                vec![("user", "the user's", id(&entity))],
                Ty::Prim(Prim::ApiToken),
            ),
            SessionOp::Tokens => (
                vec![("user", "the user's", id(&entity))],
                Ty::List(Box::new(Ty::Opaque(ISSUED_TOKEN.to_string(), Vec::new()))),
            ),
            SessionOp::RevokeToken => (
                vec![("token_id", "the token's", Ty::Prim(Prim::Uuid))],
                Ty::Prim(Prim::Unit),
            ),
            // A browser session lists as a token does: its `id`, when it
            // started and when it ends (chunk 10.13).
            SessionOp::BrowserSessions => (
                vec![("user", "the user's", id(&entity))],
                Ty::List(Box::new(Ty::Opaque(ISSUED_TOKEN.to_string(), Vec::new()))),
            ),
            SessionOp::RevokeBrowserSession => (
                vec![("session_id", "the session's", Ty::Prim(Prim::Uuid))],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::IssueKey => (
                vec![
                    ("service_id", "the service's", id(&entity)),
                    ("expires_at", "its expiry, an", Ty::Prim(Prim::Instant)),
                ],
                Ty::Prim(Prim::ServiceKey),
            ),
            SessionOp::Keys => (
                vec![("service_id", "the service's", id(&entity))],
                Ty::List(Box::new(Ty::Opaque(ISSUED_KEY.to_string(), Vec::new()))),
            ),
            SessionOp::RevokeKey => (
                vec![("key_id", "the key's", Ty::Prim(Prim::Uuid))],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::PrivacyRequest
            | SessionOp::PrivacyConfirm
            | SessionOp::PrivacyCancel
            | SessionOp::PrivacyDownload
            | SessionOp::PrivacyCreateRequest => {
                return self.privacy_call(op, call, callee, written);
            }
            SessionOp::MagicLinkRequest
            | SessionOp::MagicLinkRedeem
            | SessionOp::MagicLinkRedeemCode => {
                return self.magic_link_call(op, call, callee, written);
            }
            SessionOp::TestPasskeyRegister
            | SessionOp::TestPasskeySignIn
            | SessionOp::TestPasskeyConfirm => {
                return self.test_passkey_call(op, call, callee, written);
            }
            SessionOp::TestProviderSignIn => {
                return self.test_provider_call(call, callee, written);
            }
            SessionOp::OAuthRequest
            | SessionOp::OAuthApprove
            | SessionOp::OAuthDeny
            | SessionOp::RegisterClient
            | SessionOp::Clients
            | SessionOp::RevokeClient
            | SessionOp::RegisterServiceClient => {
                return self.oauth_call(op, call, callee, written);
            }
            // The webhooks entity's, checked by [`Self::webhook_call`].
            SessionOp::RegisterWebhook | SessionOp::Webhooks | SessionOp::RemoveWebhook => {
                return failed(self);
            }
        };
        // A token issued narrowed to some of the scopes `api_token: {
        // scopes: }` declares (chunk 10.13b): `scopes:`, after the user's
        // `id`.
        let mut args = args;
        if op == SessionOp::IssueToken
            && let Some(at) = args
                .iter()
                .position(|arg| Self::arg_name(arg).as_deref() == Some("scopes"))
        {
            let last = at + 1 == args.len();
            let arg = args.remove(at);
            self.issued_scopes(&arg, last, written);
        }
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            let takes = if takes.is_empty() {
                "nothing".to_string()
            } else {
                crate::and_list(&takes)
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(match op {
                    SessionOp::Start => format!(
                        "A session starts for one user, named by `{entity}.id`, once the action has checked who they are."
                    ),
                    SessionOp::End => "A session ends for the request it came with.".to_string(),
                    _ => format!("`{written}` takes {takes}, in that order."),
                })
                .next(match op {
                    SessionOp::End => "Call `sessions.end()`".to_string(),
                    _ => format!("Pass {takes}"),
                }),
            );
            return failed(self);
        }
        for (arg, (name, _, ty)) in args.iter().zip(&params) {
            let Some(value) = arg.expr() else { continue };
            match ty {
                // Any type built on it, as the standard library's
                // operations take them: an `Instant` or a `Uuid`.
                Ty::Prim(prim) => {
                    let inferred = (!super::is_literal(&value)).then(|| self.infer(&value));
                    self.built_on_argument(&value, inferred, &[*prim], written, name);
                }
                _ => self.check(&value, ty),
            }
        }
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Session(op),
        )
    }

    /// `oauth.request(request_id)`, `oauth.approve(request_id, user)` and
    /// `oauth.deny(request_id)`, which the app's own consent page calls,
    /// and `OAuthClient.register(name, redirect_uris, confidential:)`,
    /// `.list()` and `.revoke(client_id)` (area 8, "Acting as an OAuth
    /// provider"): only in an action, which keeps what they write in its
    /// transaction, with `oauth_provider:` declared.
    pub(super) fn oauth_call(
        &mut self,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        use jadpo_std::oauth::{ISSUED_CLIENT, OAUTH_REDIRECT, OAUTH_REQUEST, REGISTERED_CLIENT};
        let span = self.span(callee);
        let mut args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if self.context != Context::Action {
            let who = super::capital(self.context.with_a());
            let does = match op {
                SessionOp::OAuthRequest => {
                    "reads a client's request for access as the person's browser made it"
                }
                SessionOp::OAuthApprove | SessionOp::OAuthDeny => {
                    "decides a client's request for access, in the transaction of the action that calls it"
                }
                SessionOp::Clients => "reads the client applications the runtime keeps",
                _ => {
                    "writes the client applications the runtime keeps, in the transaction of the action that calls it"
                }
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_SESSIONS_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!("`{written}` {does}, so only an action calls it."))
                .next(if op.oauth() {
                    format!("Call `{written}` in the action the consent page's route runs")
                } else {
                    format!("Call `{written}` in an action")
                }),
            );
            return failed(self);
        }
        if self.identity().oauth().is_none() {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs `oauth_provider:`"),
                )
                .at(span, "no `oauth_provider:` declared")
                .reason("The `oauth` and `OAuthClient` operations act for the app as an OAuth provider, which `authentication { oauth_provider: }` declares, with a browser session at its origin and a field encryption key.")
                .next("Declare `oauth_provider: { issuer: config.<name>  consent: \"<path>\"  scopes: { ... } }` in `authentication.jadpo`"),
            );
            return failed(self);
        }
        // A confidential client is said so by name, so a reader never
        // guesses what a bare `true` means; the service it acts as with the
        // `client_credentials` grant, when it is tied to one, after it
        // (area 8, "Client credentials"). Each is written once, in that
        // order, after the name and the redirect URIs.
        let mut confidential: Option<ast::Arg> = None;
        let mut service: Option<ast::Arg> = None;
        let mut out_of_order = false;
        if op == SessionOp::RegisterClient {
            let named = |args: &[ast::Arg], name: &str| {
                args.iter()
                    .position(|arg| Self::arg_name(arg).as_deref() == Some(name))
            };
            if let Some(at) = named(&args, "service") {
                out_of_order |= at + 1 != args.len();
                service = Some(args.remove(at));
            }
            if let Some(at) = named(&args, "confidential") {
                out_of_order |= at + 1 != args.len();
                confidential = Some(args.remove(at));
            }
        }
        type Param<'a> = (&'a str, &'a str, Ty);
        let redirect = || Ty::Opaque(OAUTH_REDIRECT.to_string(), Vec::new());
        let request = ("request_id", "the request's", Ty::Prim(Prim::Uuid));
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::OAuthRequest => (
                vec![request],
                Ty::Opaque(OAUTH_REQUEST.to_string(), Vec::new()),
            ),
            SessionOp::OAuthApprove => (
                vec![
                    request,
                    (
                        "user",
                        "the signed-in",
                        Ty::Opaque(PrincipalKind::User.type_name().to_string(), Vec::new()),
                    ),
                ],
                redirect(),
            ),
            SessionOp::OAuthDeny => (vec![request], redirect()),
            SessionOp::RegisterClient => (
                vec![
                    ("name", "the client's name, a", Ty::Prim(Prim::Text)),
                    (
                        "redirect_uris",
                        "the addresses it is sent back to, a",
                        Ty::List(Box::new(Ty::Prim(Prim::Url))),
                    ),
                ],
                Ty::Opaque(REGISTERED_CLIENT.to_string(), Vec::new()),
            ),
            SessionOp::Clients => (
                Vec::new(),
                Ty::List(Box::new(Ty::Opaque(ISSUED_CLIENT.to_string(), Vec::new()))),
            ),
            _ => (
                vec![("client_id", "the client's", Ty::Prim(Prim::Uuid))],
                Ty::Prim(Prim::Unit),
            ),
        };
        let needs_confidential = op == SessionOp::RegisterClient;
        if args.len() != params.len()
            || args.iter().any(|arg| arg.name().is_some())
            || (needs_confidential && confidential.is_none())
            || out_of_order
        {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let mut takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            if needs_confidential {
                takes.push("`confidential:`, a `Bool`".to_string());
            }
            let given =
                args.len() + usize::from(confidential.is_some()) + usize::from(service.is_some());
            let takes = if takes.is_empty() {
                "nothing".to_string()
            } else {
                crate::and_list(&takes)
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{given} given"))
                .reason(if needs_confidential {
                    format!("`{written}` takes {takes}, in that order: `confidential: true` for a client that keeps a secret on its own server, `confidential: false` for one that runs where anyone can read it, such as an app on a phone. A confidential client may be tied to a service after it, with `service:` and the service's `id`.")
                } else {
                    format!("`{written}` takes {takes}, in that order.")
                })
                .next(format!("Pass {takes}")),
            );
            return failed(self);
        }
        for (arg, (name, _, ty)) in args.iter().zip(&params) {
            let Some(value) = arg.expr() else { continue };
            match ty {
                // A `Uuid`, or a type built on one.
                Ty::Prim(Prim::Uuid) => {
                    let inferred = (!super::is_literal(&value)).then(|| self.infer(&value));
                    self.built_on_argument(&value, inferred, &[Prim::Uuid], written, name);
                }
                _ => self.check(&value, ty),
            }
        }
        if let Some(value) = confidential.as_ref().and_then(ast::Arg::expr) {
            self.check(&value, &Ty::Prim(Prim::Bool));
        }
        let op = match service {
            Some(service) => match self.service_client(&service, written) {
                Some(()) => SessionOp::RegisterServiceClient,
                None => return failed(self),
            },
            None => op,
        };
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Session(op),
        )
    }

    /// `service:` on `OAuthClient.register` (area 8, "Client
    /// credentials"): the `id` of a record of the principal's service
    /// entity, which needs `principal { service: }`, kept in the user
    /// entity's store beside the clients; `None` once a mistake is
    /// reported.
    fn service_client(&mut self, service: &ast::Arg, written: &str) -> Option<()> {
        let identity = self.identity();
        let at = service
            .name()
            .map_or_else(|| self.span(service), |name| self.span(&name));
        let Some(variant) = identity.variant(PrincipalKind::Service).cloned() else {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_PRINCIPAL_REQUIRED,
                    format!("`{written}` ties a client to a service, but no `service:` is declared"),
                )
                .at(at, "no service to act as")
                .reason("A client tied to a service gets tokens that act as that service, a record of the entity the principal's `service:` names in `app.jadpo`, and nothing names one.")
                .next("Declare `service: { subject: <Entity>.<field> }` in `principal { }`, or remove `service:`"),
            );
            return None;
        };
        if identity.oauth_service().is_none() {
            self.out.push(
                Diagnostic::new(
                    &rule::TOOLCHAIN_NOT_BUILT_YET,
                    format!("`{written}` for a service kept in another database isn't built yet"),
                )
                .at(at, "decided, not built")
                .reason(format!(
                    "A client's tokens are kept beside its service's records and the clients, in the store of the user entity; `{}` is kept in another.",
                    variant.entity
                ))
                .next(format!(
                    "Keep `{}` in the user entity's database for now, or leave `service:` out",
                    variant.entity
                )),
            );
            return None;
        }
        if let Some(value) = service.expr() {
            self.check(
                &value,
                &Ty::Field(variant.entity.clone(), vec!["id".to_string()]),
            );
        }
        Some(())
    }

    /// `scopes: [OAuthScope.notes_read]` on `sessions.issue_token` (area
    /// 8, "API tokens"; chunk 10.13b): each a scope `api_token: { scopes:
    /// }` declares, given once, in a list of at least one, written after
    /// the user's `id`. Each scope is remembered as the scope-token it
    /// reads, which the token is issued carrying.
    fn issued_scopes(&mut self, arg: &ast::Arg, last: bool, written: &str) {
        let identity = self.identity();
        let value = arg.expr();
        let at = value.as_ref().map_or_else(
            || {
                arg.name()
                    .map_or_else(|| self.span(arg), |name| self.span(&name))
            },
            |value| self.span(value),
        );
        let problem = |body: &mut Self,
                       at: jadpo_diag::Span,
                       message: String,
                       label: &str,
                       reason: String,
                       next: String| {
            body.out.push(
                Diagnostic::new(&rule::TYPE_TOKEN_SCOPES_INVALID, message)
                    .at(at, label.to_string())
                    .reason(reason)
                    .next(next),
            );
        };
        let shape = format!(
            "`{written}(user_id, scopes: [OAuthScope.<name>])` narrows the token to the scopes listed, each one `api_token: {{ scopes: }}` declares, once; leave `scopes:` out for a token that may do whatever its person may."
        );
        if identity.issued_scopes.is_none() {
            problem(
                self,
                at,
                format!("`{written}` is given scopes, and `api_token:` declares none"),
                "no scopes declared",
                format!("{shape} `api_token:` in `authentication {{ }}` declares no `scopes:`, so there is nothing to narrow a token to."),
                "Declare the scopes in `api_token: { scopes: { <name>: \"<scope-token>\" } }`, or remove `scopes:`".to_string(),
            );
            return;
        }
        if !last {
            problem(
                self,
                at,
                format!("`scopes:` comes after the user's `id` in `{written}`"),
                "before the user",
                shape,
                format!("Write `{written}(user_id, scopes: [...])`"),
            );
            return;
        }
        let Some(ast::Expr::ListExpr(list)) = value else {
            problem(
                self,
                at,
                "`scopes:` takes a list of scopes, `[OAuthScope.<name>]`".to_string(),
                "not a list of scopes",
                shape,
                "List the token's scopes as `[OAuthScope.<name>]`".to_string(),
            );
            return;
        };
        let mut named: Vec<String> = Vec::new();
        let scope_ty = Ty::Named(jadpo_std::standard::security::OAUTH_SCOPE.to_string());
        for item in list.exprs() {
            let item_at = self.span(&item);
            let name = crate::tree::dotted(&item).and_then(|(first, rest)| {
                let [only] = rest.as_slice() else {
                    return None;
                };
                (crate::tree::name_ref_text(&first)?.as_str()
                    == jadpo_std::standard::security::OAUTH_SCOPE)
                    .then(|| crate::tree::name_ref_text(only))?
            });
            let Some(name) = name else {
                problem(
                    self,
                    item_at,
                    "`scopes:` lists scopes, each `OAuthScope.<name>`".to_string(),
                    "not a scope",
                    shape.clone(),
                    "List the token's scopes as `[OAuthScope.<name>]`".to_string(),
                );
                return;
            };
            let Some(scope) = identity.issued_scope(&name) else {
                let declared: Vec<String> = identity
                    .issued_scopes
                    .iter()
                    .flatten()
                    .map(|scope| format!("`OAuthScope.{}`", scope.name))
                    .collect();
                problem(
                    self,
                    item_at,
                    format!("`OAuthScope.{name}` isn't a scope `api_token:` declares"),
                    "not declared for API tokens",
                    format!(
                        "{shape} `api_token:` declares {}.",
                        crate::and_list(&declared)
                    ),
                    format!(
                        "Declare `{name}:` in `api_token: {{ scopes: }}`, or list a scope it declares"
                    ),
                );
                return;
            };
            if named.contains(&name) {
                problem(
                    self,
                    item_at,
                    format!("`OAuthScope.{name}` is listed twice"),
                    "listed again",
                    shape.clone(),
                    format!("Remove the second `OAuthScope.{name}`"),
                );
                return;
            }
            named.push(name);
            let key = node_key(item.syntax());
            self.facts.scope_tokens.insert(key, scope.token.clone());
            self.facts.types.insert(key, scope_ty.clone());
        }
        if named.is_empty() {
            problem(
                self,
                at,
                format!("`{written}` is given no scopes"),
                "empty",
                format!("{shape} A token narrowed to no scope could do nothing."),
                "List the scopes the token may use, or remove `scopes: []` for a token that may do whatever its person may".to_string(),
            );
            return;
        }
        self.facts
            .types
            .insert(node_key(list.syntax()), Ty::List(Box::new(scope_ty)));
    }

    /// `privacy.request(address, locale)`, `.confirm(token, kind)` and
    /// `.cancel(token)`, the operations `generate_routes: false` leaves the
    /// application to write its own routes over; and
    /// `privacy.create_request(user_id, kind, identity_check)`, staff's
    /// (area 15, "Changing the routes" and "Made by staff"). Only an
    /// action calls them, and each keeps every protection in the runtime.
    pub(super) fn privacy_call(
        &mut self,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if self.context != Context::Action {
            let who = super::capital(self.context.with_a());
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_SESSIONS_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!("`{written}` makes a data request as part of the action that calls it, so only an action calls it; a schedule or subscriber never makes one."))
                .next(format!("Call `{written}` in the action a route runs")),
            );
            return failed(self);
        }
        let privacy = crate::privacy::privacy(self.db, self.project);
        if !privacy.takes_requests() {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs `privacy:`"),
                )
                .at(span, "no `privacy:`")
                .reason("The `privacy` operations make data requests, which `application { privacy: }` turns on.")
                .next("Add `privacy: { generate_routes: false }` to `application { }`"),
            );
            return failed(self);
        }
        if op != SessionOp::PrivacyCreateRequest && privacy.generate_routes {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs `generate_routes: false`"),
                )
                .at(span, "the routes are generated")
                .reason("With its routes generated, the runtime answers data requests itself; `generate_routes: false` leaves the application to write its own over these operations, so each request is made one way.")
                .next("Add `generate_routes: false` to `privacy:`"),
            );
            return failed(self);
        }
        if op == SessionOp::PrivacyCreateRequest && !crate::privacy::granted(self.db, self.project)
        {
            self.out.push(
                Diagnostic::new(
                    &rule::POLICY_BINDING_INVALID,
                    format!("Nobody is granted `{written}`"),
                )
                .at(span, "no line under `actions:` grants it")
                .reason("A request made on someone's behalf starts an export or an erasure of their data, so `policy.jadpo` must say which role may make one.")
                .next("Add `privacy.create_request: [<Role>.<value>]` under `actions:` in `policy.jadpo`"),
            );
            return failed(self);
        }
        let identity = self.identity();
        let accepted = || {
            Ty::Opaque(
                jadpo_std::http::PRIVACY_REQUEST_ACCEPTED.to_string(),
                Vec::new(),
            )
        };
        let kind = || Ty::Named(jadpo_std::PrivacyRequestKind::NAME.to_string());
        type Param<'a> = (&'a str, &'a str, Ty);
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::PrivacyRequest => (
                vec![
                    ("address", "the address, an", Ty::Prim(Prim::Email)),
                    (
                        "locale",
                        "the email's",
                        Ty::Named(jadpo_std::LOCALE.to_string()),
                    ),
                ],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::PrivacyConfirm => (
                vec![
                    ("token", "the link's", Ty::Prim(Prim::SignInToken)),
                    ("kind", "what they ask, a", kind()),
                ],
                accepted(),
            ),
            SessionOp::PrivacyCancel => (
                vec![("token", "the link's", Ty::Prim(Prim::SignInToken))],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::PrivacyDownload => (
                vec![("token", "the link's", Ty::Prim(Prim::SignInToken))],
                Ty::Opaque(
                    jadpo_std::erasure::PERSONAL_DATA_EXPORT.to_string(),
                    Vec::new(),
                ),
            ),
            _ => (
                vec![
                    ("user_id", "the person's", user_id(&identity)),
                    ("kind", "what they ask, a", kind()),
                    (
                        "identity_check",
                        "how you checked who they are, a",
                        Ty::Prim(Prim::Text),
                    ),
                ],
                accepted(),
            ),
        };
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            let takes = crate::and_list(&takes);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(format!("`{written}` takes {takes}, in that order."))
                .next(format!("Pass {takes}")),
            );
            return failed(self);
        }
        for (arg, (_, _, ty)) in args.iter().zip(&params) {
            if let Some(value) = arg.expr() {
                self.check(&value, ty);
            }
        }
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Session(op),
        )
    }

    /// `magic_links.request(address, locale, return_to)`,
    /// `magic_links.redeem(token)` and `magic_links.redeem_code(address,
    /// code)`: magic links' generated operations, which the application's
    /// own routes call once `generate_routes: false` switches the generated
    /// ones off (area 8, "Writing the routes yourself"; chunk 7.3b3). Only
    /// an action calls them, as it calls `sessions.start`; each keeps every
    /// protection of the generated routes, in the runtime.
    pub(super) fn magic_link_call(
        &mut self,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if self.context != Context::Action {
            let who = super::capital(self.context.with_a());
            let does = if op == SessionOp::MagicLinkRequest {
                "asks for a link and a code, keeping the request in the transaction of the action that calls it"
            } else {
                "uses a link or a code once, starting no session itself"
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_SESSIONS_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!("`{written}` {does}, so only an action calls it."))
                .next(format!(
                    "Call `{written}` in the action a sign-in route runs"
                )),
            );
            return failed(self);
        }
        let identity = self.identity();
        let Some(magic) = identity.magic_links() else {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs magic links"),
                )
                .at(span, "no `magic_link:` declared")
                .reason("The `magic_links` operations ask for and use the links and codes `sign_in: { magic_link: }` sends, with a browser session's origin beside it, and `authentication { }` declares none.")
                .next("Declare `magic_link:` in `sign_in:`, with `generate_routes: false`"),
            );
            return failed(self);
        };
        if magic.generate_routes {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs `generate_routes: false`"),
                )
                .at(span, "the routes are generated")
                .reason("With its routes generated, the runtime asks for and uses magic links itself; `generate_routes: false` switches them off and leaves the application to write its own over these operations, so each link is asked for and used one way.")
                .next("Add `generate_routes: false` to `magic_link:`"),
            );
            return failed(self);
        }
        // Each parameter's name, how a message describes it, and its type.
        type Param<'a> = (&'a str, &'a str, Ty);
        let redeemed = Ty::Opaque(jadpo_std::http::MAGIC_LINK_REDEEMED.to_string(), Vec::new());
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::MagicLinkRequest => (
                vec![
                    ("address", "the address, an", Ty::Prim(Prim::Email)),
                    (
                        "locale",
                        "the email's",
                        Ty::Named(jadpo_std::LOCALE.to_string()),
                    ),
                    (
                        "return_to",
                        "the path to go back to, a",
                        Ty::Prim(Prim::Text).nullable(),
                    ),
                ],
                Ty::Prim(Prim::Unit),
            ),
            SessionOp::MagicLinkRedeem => (
                vec![("token", "the link's", Ty::Prim(Prim::SignInToken))],
                redeemed,
            ),
            _ => (
                vec![
                    ("address", "the address, an", Ty::Prim(Prim::Email)),
                    ("code", "the", Ty::Prim(Prim::SignInCode)),
                ],
                redeemed,
            ),
        };
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            let takes = crate::and_list(&takes);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(if op == SessionOp::MagicLinkRequest {
                    format!("`{written}` takes {takes}, in that order; pass `none` for the path when the person goes to `/`.")
                } else {
                    format!("`{written}` takes {takes}, in that order.")
                })
                .next(format!("Pass {takes}")),
            );
            return failed(self);
        }
        for (arg, (name, _, ty)) in args.iter().zip(&params) {
            let Some(value) = arg.expr() else { continue };
            match ty {
                // The path to go back to: text, or `none` for `/`.
                Ty::Nullable(_) => {
                    let found = self.infer(&value);
                    if found.has_error() || found == Ty::None {
                        continue;
                    }
                    if self.table.representation(&found) != Some(Prim::Text) {
                        let at = self.span(&value);
                        self.out.push(
                            Diagnostic::new(
                                &rule::TYPE_MISMATCH,
                                format!("`{found}` can't be used where a value built on `Text` is required"),
                            )
                            .at(at, format!("this is `{found}`"))
                            .reason(format!(
                                "`{written}`'s `{name}` is the path on the application's own site the person goes back to once signed in: text, or `none` for `/`."
                            ))
                            .next("Pass the path, a value built on `Text`, or `none`"),
                        );
                    }
                }
                // An `Email`, a `SignInToken` or a `SignInCode`, or a type
                // built on one, such as the user's address field.
                _ => self.check(&value, ty),
            }
        }
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Session(op),
        )
    }

    /// `test_passkeys.register(user, name)`, `test_passkeys.sign_in(
    /// passkey)` and `test_passkeys.confirm(passkey)`: a software
    /// authenticator driving the generated passkey routes for real (area 8,
    /// "In development and tests"; chunk 5.5z2).
    /// Only a test calls them, so only a test ever holds a `TestPasskey`.
    pub(super) fn test_passkey_call(
        &mut self,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if !self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_REQUEST_INVALID,
                    format!("`{written}` is only for route tests"),
                )
                .at(span, "outside a test")
                .reason("`test_passkeys` is a software authenticator a route test drives the generated passkey routes with; a real person's device answers them anywhere else, so application code never holds one.")
                .next(format!("Call `{written}` in a test, or remove it")),
            );
            return failed(self);
        }
        if self.identity().passkeys().is_none() {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs passkeys"),
                )
                .at(span, "no `passkey:` declared")
                .reason("`test_passkeys` signs in and adds passkeys through the routes `sign_in: { passkey: }` generates, and `authentication { }` declares none.")
                .next("Declare `passkey: {}` in `sign_in:`"),
            );
            return failed(self);
        }
        // Each parameter's name, how a message describes it, and its type.
        type Param<'a> = (&'a str, &'a str, Ty);
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::TestPasskeyRegister => (
                vec![
                    (
                        "user",
                        "the",
                        Ty::Opaque(PrincipalKind::User.type_name().to_string(), Vec::new()),
                    ),
                    ("name", "the passkey's", Ty::Prim(Prim::Text)),
                ],
                Ty::Opaque(jadpo_std::http::TEST_PASSKEY.to_string(), Vec::new()),
            ),
            // The next request to a route with `confirm:` is confirmed
            // with it (area 8, "Confirm one request with a passkey").
            SessionOp::TestPasskeyConfirm => (
                vec![(
                    "passkey",
                    "the device's",
                    Ty::Opaque(jadpo_std::http::TEST_PASSKEY.to_string(), Vec::new()),
                )],
                Ty::Prim(Prim::Unit),
            ),
            _ => (
                vec![(
                    "passkey",
                    "the device's",
                    Ty::Opaque(jadpo_std::http::TEST_PASSKEY.to_string(), Vec::new()),
                )],
                Ty::Opaque(
                    super::request::RESPONSE.to_string(),
                    vec![Ty::Prim(Prim::Unit)],
                ),
            ),
        };
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            let takes = crate::and_list(&takes);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(match op {
                    SessionOp::TestPasskeyRegister => format!("`{written}` adds a passkey for a user, signed in as `as:` signs in, under the name its person gives it: {takes}, in that order."),
                    SessionOp::TestPasskeyConfirm => format!("`{written}` confirms the next request to a route with `confirm:` with the passkey a device holds: {takes}."),
                    _ => format!("`{written}` signs in with the passkey a device holds: {takes}."),
                })
                .next(format!("Pass {takes}")),
            );
            return failed(self);
        }
        for (arg, (name, _, ty)) in args.iter().zip(&params) {
            let Some(value) = arg.expr() else { continue };
            match ty {
                // Text, or a type built on it.
                Ty::Prim(prim) => {
                    let inferred = (!super::is_literal(&value)).then(|| self.infer(&value));
                    self.built_on_argument(&value, inferred, &[*prim], written, name);
                }
                _ => self.check(&value, ty),
            }
        }
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Session(op),
        )
    }

    /// `test_providers.sign_in(method, account)` (area 8, "Providers";
    /// chunk A7b): only a test signs in through a provider this way.
    pub(super) fn test_provider_call(
        &mut self,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if !self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_REQUEST_INVALID,
                    format!("`{written}` is only for route tests"),
                )
                .at(span, "outside a test")
                .reason("`test_providers` signs a route test in through a provider's routes with the test run's local issuer as the provider; a real provider signs people in anywhere else, so application code never calls it.")
                .next(format!("Call `{written}` in a test, or remove it")),
            );
            return failed(self);
        }
        if self.identity().providers.is_empty() {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!("`{written}` needs a sign-in provider"),
                )
                .at(span, "no `providers:` declared")
                .reason("`test_providers` signs in through the routes each provider in `sign_in: { providers: }` generates, and `authentication { }` declares none.")
                .next("Declare `providers: [<connection>]` in `sign_in:`"),
            );
            return failed(self);
        }
        let params = [
            (
                "method",
                Ty::Named(jadpo_std::SignInMethod::NAME.to_string()),
            ),
            (
                "account",
                Ty::Opaque(jadpo_std::http::TEST_ACCOUNT.to_string(), Vec::new()),
            ),
        ];
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes a `SignInMethod` and a `TestAccount`"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(format!("`{written}` signs the person a `TestAccount` describes in through the provider a `SignInMethod` names, in that order."))
                .next("Pass `SignInMethod.<provider>` and a `TestAccount { ... }`"),
            );
            return failed(self);
        }
        for (arg, (_, ty)) in args.iter().zip(&params) {
            if let Some(value) = arg.expr() {
                self.check(&value, ty);
            }
        }
        (
            Ty::Opaque(
                super::request::RESPONSE.to_string(),
                vec![Ty::Prim(Prim::Unit)],
            ),
            CallKind::Effect(written.to_string()),
            Reach::Session(SessionOp::TestProviderSignIn),
        )
    }

    /// `Entity.issue_key(...)`, `Entity.keys(...)` or
    /// `Entity.revoke_key(...)`: the service entity's generated operations
    /// (area 8, question 7); on any other entity, no operation at all.
    pub(super) fn key_call(
        &mut self,
        entity: &str,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let identity = self.identity();
        let service = identity.variant(PrincipalKind::Service);
        if service.is_none_or(|variant| variant.entity != entity) {
            let span = self.span(callee);
            let message = format!("`{entity}` has no operation `{}`", op.name());
            self.out.push(
                Diagnostic::new(&rule::SEMANTIC_UNKNOWN_CALLEE, message)
                    .at(span, "not an operation")
                    .reason(match service {
                        Some(variant) => format!(
                            "`issue_key`, `keys` and `revoke_key` belong to the entity the principal's `service:` names, `{}`.",
                            variant.entity
                        ),
                        None => "`issue_key`, `keys` and `revoke_key` belong to the entity the principal's `service:` names, and `principal { }` declares none.".to_string(),
                    })
                    .next(match service {
                        Some(variant) => format!("Call `{}.{}`", variant.entity, op.name()),
                        None => format!(
                            "Declare `service: {{ subject: {entity}.<field> }}` in `principal {{ }}`"
                        ),
                    }),
            );
            self.args_only(call);
            return (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            );
        }
        self.session_call(op, call, callee, written)
    }

    /// `Entity.register_webhook(id, url)`, `Entity.webhooks(id)` or
    /// `Entity.remove_webhook(webhook_id)`: the operations generated on
    /// each entity whose `webhooks:` lists events (area 16, "Outgoing
    /// webhooks"; chunks C1b and C1c), as `Service.issue_key` is on the
    /// service's. Only an
    /// action calls them, which keeps what they write in its transaction;
    /// on any other entity they are no operation at all.
    pub(super) fn webhook_call(
        &mut self,
        entity: &str,
        op: SessionOp,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        let span = self.span(callee);
        let failed = |body: &mut Self| {
            body.args_only(call);
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        let holders = crate::policy::reach::webhooks_entities(self.db, self.project);
        if !holders.iter().any(|holder| holder == entity) {
            let message = format!("`{entity}` has no operation `{}`", op.name());
            let named: Vec<String> = holders.iter().map(|holder| format!("`{holder}`")).collect();
            self.out.push(
                Diagnostic::new(&rule::SEMANTIC_UNKNOWN_CALLEE, message)
                    .at(span, "not an operation")
                    .reason(match holders.as_slice() {
                        [] => "`register_webhook`, `webhooks` and `remove_webhook` belong to an entity whose `webhooks:` lists the events its records' addresses receive, and no entity has one.".to_string(),
                        _ => format!(
                            "`register_webhook`, `webhooks` and `remove_webhook` belong to an entity whose `webhooks:` lists the events its records' addresses receive: {}.",
                            crate::and_list(&named)
                        ),
                    })
                    .next(match holders.as_slice() {
                        [holder] => format!("Call `{holder}.{}`", op.name()),
                        _ => format!(
                            "Add `webhooks: {{ events: [<Event>] }}` to `{entity}`, listing the events its records' addresses receive"
                        ),
                    }),
            );
            return failed(self);
        }
        if self.context != Context::Action {
            let who = super::capital(self.context.with_a());
            let does = if op.reads_only() {
                "reads the addresses the runtime keeps".to_string()
            } else {
                "writes the addresses the runtime keeps, in the transaction of the action that calls it".to_string()
            };
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_AUTH_SESSIONS_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!("`{written}` {does}, so only an action calls it."))
                .next(format!("Call `{written}` in an action")),
            );
            return failed(self);
        }
        let args: Vec<ast::Arg> = call
            .arg_list()
            .iter()
            .flat_map(|list| list.args())
            .collect();
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        type Param<'a> = (&'a str, &'a str, Ty);
        let record = "the record's";
        let (params, result): (Vec<Param>, Ty) = match op {
            SessionOp::RegisterWebhook => (
                vec![
                    ("holder", record, id),
                    ("url", "the address, a", Ty::Prim(Prim::Url)),
                ],
                Ty::Prim(Prim::WebhookSecret),
            ),
            SessionOp::Webhooks => (
                vec![("holder", record, id)],
                Ty::List(Box::new(Ty::Opaque(
                    jadpo_std::outgoing::REGISTERED_WEBHOOK.to_string(),
                    Vec::new(),
                ))),
            ),
            _ => (
                vec![("webhook_id", "the address's", Ty::Prim(Prim::Uuid))],
                Ty::Prim(Prim::Unit),
            ),
        };
        if args.len() != params.len() || args.iter().any(|arg| arg.name().is_some()) {
            let at = call
                .arg_list()
                .map_or_else(|| self.span(call), |list| self.span(&list));
            let takes: Vec<String> = params
                .iter()
                .map(|(_, whose, ty)| format!("{whose} `{ty}`"))
                .collect();
            let takes = crate::and_list(&takes);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes {takes}"),
                )
                .at(at, format!("{} given", args.len()))
                .reason(format!("`{written}` takes {takes}, in that order."))
                .next(format!("Pass {takes}")),
            );
            return failed(self);
        }
        for (arg, (name, _, ty)) in args.iter().zip(&params) {
            let Some(value) = arg.expr() else { continue };
            match ty {
                // An address is a `Url`, or a type built on one.
                Ty::Prim(Prim::Uuid) => {
                    let inferred = (!super::is_literal(&value)).then(|| self.infer(&value));
                    self.built_on_argument(&value, inferred, &[Prim::Uuid], written, name);
                }
                _ => self.check(&value, ty),
            }
        }
        (
            result,
            CallKind::Effect(written.to_string()),
            Reach::Webhooks {
                entity: entity.to_string(),
                op,
            },
        )
    }
}
