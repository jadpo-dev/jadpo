//! Who can sign in and how (area 8; docs/compiler-runtime.md §2.6): the
//! checked identity declarations as `jadpo-std`'s [`IdentityPlan`], which
//! the runtime's identity component runs for either executor. The one
//! statement each kind of caller is looked up with is written here, from
//! the principal's entity, its `active:` and its lifecycle's `visible:`, so
//! a session, an API token or a service key is read with its caller's
//! record in one lookup by its verifier (area 8, question 12).

use jadpo_check::policy::Effect;
use jadpo_db::{Db, Project};
use jadpo_graph::TypeRef;
use jadpo_sql::identity as statements;
use jadpo_sql::{Bind, Value};
use jadpo_std::http::{
    GatedStatements, IdentityPlan, MagicLinkPlan, PasskeyPlan, PrincipalKind, PrincipalPlan,
};
use jadpo_std::read::SqlType;

use crate::queries::{Planner, Reach};

/// Binds `clock.now` in a caller's lookup to its `$2`, the time now.
struct Lookup;

impl Bind for Lookup {
    fn bind(&mut self, value: &Value, _ty: SqlType) -> Option<String> {
        matches!(value, Value::Now).then(|| jadpo_sql::placeholder(1))
    }

    /// Written into the statement, whose parameters are fixed (`$1` and
    /// `$2`), as the storage codec made it (chunk 5.5w3b).
    fn stored(&mut self, value: jadpo_std::SqlValue) -> Option<String> {
        jadpo_sql::literal::sql(&value)
    }
}

impl Planner<'_> {
    /// The project's identity plan; `None` when it declares no caller.
    pub(crate) fn identity(&self, db: &dyn Db, project: Project) -> Option<IdentityPlan> {
        let identity = jadpo_check::identity::identity(db, project);
        let sessions = identity.sessions_store().is_some();
        let keys = identity.keys_store().is_some();
        let user = identity.variant(PrincipalKind::User);
        let service = identity.variant(PrincipalKind::Service);
        let store = user.or(service)?.store.clone();
        let mut gated = GatedStatements::default();
        if let Some(entity) = user.and_then(|variant| self.model.entity(&variant.entity))
            && sessions
        {
            let holder = statements::holder();
            // An OAuth client's access token is no API token of the
            // person's: `sessions.tokens` doesn't list it, nor
            // `sessions.revoke_token` end it (area 8, "Acting as an OAuth
            // provider").
            let oauth = identity.oauth().is_some();
            let api_token = |held: &str| -> String {
                if oauth {
                    statements::no_client(held)
                } else {
                    held.to_string()
                }
            };
            gated.tokens = self.gated(entity, Effect::Read, 2, &holder, |held| {
                statements::tokens(&api_token(held))
            });
            gated.revoke_token = self.gated(entity, Effect::Update, 1, &holder, |held| {
                statements::revoke_token(&api_token(held))
            });
            gated.browser_sessions = self.gated(
                entity,
                Effect::Read,
                2,
                &holder,
                statements::browser_sessions,
            );
            gated.revoke_browser_session = self.gated(
                entity,
                Effect::Update,
                1,
                &holder,
                statements::revoke_browser_session,
            );
        }
        if let Some(entity) = service.and_then(|variant| self.model.entity(&variant.entity))
            && keys
        {
            let holder = statements::holder();
            // A new key's service is its second parameter.
            let new_holder = jadpo_sql::placeholder(1);
            gated.issue_key = self.gated(
                entity,
                Effect::Update,
                5,
                &new_holder,
                statements::issue_key,
            );
            gated.keys = self.gated(entity, Effect::Read, 2, &holder, statements::keys);
            gated.revoke_key =
                self.gated(entity, Effect::Update, 1, &holder, statements::revoke_key);
        }
        Some(IdentityPlan {
            store,
            signs_in: identity.signs_in(),
            cookie: identity.cookie().map(str::to_string),
            api_tokens: identity.built(jadpo_std::AuthenticationMethod::ApiToken),
            external_token: identity.external_token.as_ref().and_then(|external| {
                let user = user?;
                let entity = self.model.entity(&user.entity)?;
                let subject = entity
                    .fields
                    .iter()
                    .find(|field| field.name == user.subject)?;
                let id = self.types.graph().named(
                    jadpo_graph::Kind::Field,
                    &format!("{}.{}", entity.name, subject.name),
                )?;
                let columns = subject_columns(subject);
                Some(jadpo_std::http::ExternalTokenPlan {
                    issuer: external.issuer.clone(),
                    audience: external.audience.clone(),
                    lookup: self.subject_lookup(user, &columns)?,
                    subject_type: self
                        .json_number(TypeRef::Field(self.types.graph().node(id).key.clone()))?,
                    subject_of: self
                        .access(&mut Lookup, entity, Reach::Read)
                        .map(|wheres| statements::subject_of(&entity.table, &columns, &wheres)),
                    first_sign_in: match identity.links_store() {
                        Some(_) => Some(self.linked_lookup(user, &columns)?),
                        None => None,
                    },
                    scopes: identity.external_scopes.as_ref().map(|scopes| {
                        scopes
                            .iter()
                            .map(|scope| (scope.name.clone(), scope.token.clone()))
                            .collect()
                    }),
                })
            }),
            user: user.and_then(|variant| self.principal(variant, sessions)),
            service: service.and_then(|variant| self.principal(variant, keys)),
            gated,
            revocation_delay_ms: identity.revocation_delay,
            signing_keys: identity
                .methods
                .iter()
                .filter(|method| method.built)
                .filter_map(|method| Some((method.method, method.signing_key.clone()?)))
                .collect(),
            origin: identity
                .method(jadpo_std::AuthenticationMethod::BrowserSession)
                .and_then(|method| method.origin.clone()),
            passkeys: identity.passkeys().and_then(|passkey| {
                Some(PasskeyPlan {
                    path: passkey.path.clone(),
                    expires_after_ms: passkey.expires_after_ms,
                    lookup: self.passkey_lookup(user?)?,
                    credential: self.json_number(TypeRef::Std(
                        jadpo_std::standard::security::WEB_AUTHN_CREDENTIAL.to_string(),
                        Vec::new(),
                    ))?,
                    address: identity
                        .magic_links()
                        .and_then(|magic| self.address_lookup(user?, &magic.address)),
                    app_certificates: {
                        let app = jadpo_check::phone_apps::phone_apps(db, project);
                        let takes = jadpo_check::phone_apps::takes_passkeys(db, project);
                        let app = app.android.as_ref().filter(|_| takes);
                        app.map_or_else(Vec::new, |app| app.certificates.clone())
                    },
                })
            }),
            magic_links: identity.magic_links().and_then(|magic| {
                Some(MagicLinkPlan {
                    path: magic.path.clone(),
                    link: magic.link.clone(),
                    expires_after_ms: magic.expires_after_ms,
                    code_attempts: magic.code_attempts,
                    codes_per_hour: magic.codes_per_hour,
                    failed_codes_per_day: magic.failed_codes_per_day,
                    resend_after_ms: magic.resend_after_ms,
                    same_browser: magic.same_browser,
                    lookup: self.user_lookup(user?, Some(&magic.address))?,
                    lookup_id: self.user_lookup(user?, None)?,
                    // Numbered once every callable is (`crate::Plan`).
                    first_sign_in: None,
                })
            }),
            privacy: self.privacy_plan(db, project, identity, user),
            providers: self.providers_plan(identity),
            grants: self.grants_plan(db, project),
            oauth: identity
                .oauth()
                .map(|oauth| jadpo_std::oauth::OAuthProviderPlan {
                    issuer: oauth.issuer.clone(),
                    consent: oauth.consent.clone(),
                    scopes: oauth
                        .scopes
                        .iter()
                        .map(|(scope, description)| jadpo_std::oauth::OAuthScopePlan {
                            name: scope.name.clone(),
                            token: scope.token.clone(),
                            description: description.clone(),
                        })
                        .collect(),
                    service: self.oauth_service_plan(identity),
                }),
        })
    }

    /// What the `client_credentials` grant reads and writes (area 8,
    /// "Client credentials"), from the principal's service entity, when a
    /// client may be tied to one: how its token finds it with its record,
    /// how the grant checks the record, and registering a client tied to
    /// a service the caller may update, as issuing it a key is.
    fn oauth_service_plan(
        &self,
        identity: &jadpo_check::identity::Identity,
    ) -> Option<jadpo_std::oauth::OAuthServicePlan> {
        let variant = identity.oauth_service()?;
        let entity = self.model.entity(&variant.entity)?;
        let subject = entity.fields.iter().find(|f| f.name == variant.subject)?;
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let mut wheres = vec![statements::held_by_credential()];
        wheres.extend(self.access(&mut bind, entity, Reach::Read)?);
        // A new client's service is its sixth parameter.
        let new_holder = jadpo_sql::placeholder(5);
        Some(jadpo_std::oauth::OAuthServicePlan {
            lookup: statements::service_token_lookup(
                &entity.table,
                &subject_columns(subject),
                &statements::active(active.as_deref()),
                &wheres,
            ),
            check: self.user_lookup(variant, None)?,
            register: self.gated(
                entity,
                Effect::Update,
                6,
                &new_holder,
                statements::register_service_client,
            ),
        })
    }

    /// The connections whose credential is an OAuth grant (area 11,
    /// "OAuth grants"; chunk K12): each with the statements that say
    /// whether the caller may `update` an owner's record, which connecting
    /// and disconnecting need (area 11, "Who may connect"), and `read` it,
    /// which its status needs (chunk K12c). The key's
    /// setting is numbered once the settings are.
    fn grants_plan(&self, db: &dyn Db, project: Project) -> Option<jadpo_std::http::GrantsPlan> {
        let grants = jadpo_check::grants::grants(db, project);
        if grants.connections.is_empty() {
            return None;
        }
        let holder = statements::grant_owner();
        Some(jadpo_std::http::GrantsPlan {
            encryption_key: None,
            connections: grants
                .connections
                .iter()
                .map(|connection| jadpo_std::http::GrantPlan {
                    name: connection.name.clone(),
                    package: connection.package.clone(),
                    owner: connection.owner.clone(),
                    store: connection.store.clone(),
                    client_id: connection.client_id.clone(),
                    client_secret: connection.client_secret.clone(),
                    scopes: connection.scopes.clone(),
                    return_to: connection.return_to.clone(),
                    authorize: connection.authorize.clone(),
                    token: connection.token.clone(),
                    revoke: connection.revoke.clone(),
                    may_update: self.model.entity(&connection.owner).and_then(|entity| {
                        self.gated(entity, Effect::Update, 1, &holder, statements::may_update)
                    }),
                    may_read: self.model.entity(&connection.owner).and_then(|entity| {
                        self.gated(entity, Effect::Read, 1, &holder, statements::may_read)
                    }),
                })
                .collect(),
        })
    }

    /// `privacy:`'s data requests (area 15, "Data requests"): a person
    /// found by address or `id`, active or not, since someone disabled
    /// can still ask for their data; and their tables' store.
    fn privacy_plan(
        &self,
        db: &dyn Db,
        project: Project,
        identity: &jadpo_check::identity::Identity,
        user: Option<&jadpo_check::identity::Variant>,
    ) -> Option<jadpo_std::http::PrivacyPlan> {
        let privacy = jadpo_check::privacy::privacy(db, project);
        if !privacy.takes_requests() {
            return None;
        }
        let user = user?;
        let lookup = jadpo_check::privacy::address_field(identity, user)
            .and_then(|address| self.person_lookup(user, Some(address)));
        let (link, cancel_link) = match &privacy.self_service {
            Some(found) => (found.link.clone(), found.cancel_link.clone()),
            None => (
                jadpo_std::http::PRIVACY_LINK.to_string(),
                jadpo_std::http::PRIVACY_CANCEL_LINK.to_string(),
            ),
        };
        Some(jadpo_std::http::PrivacyPlan {
            store: user.store.clone(),
            link,
            cancel_link,
            lookup,
            lookup_id: self.person_lookup(user, None),
            // Numbered once the action gates are (`crate::Plan`).
            create_request: None,
            cooling_off_ms: privacy.cooling_off_ms,
            locales: jadpo_check::locales::locales(db, project)
                .plan
                .clone()
                .unwrap_or_else(|| {
                    let en_gb = jadpo_std::locale_ordinal("en_gb").unwrap_or_default();
                    jadpo_std::LocalePlan {
                        default: en_gb,
                        supported: vec![en_gb],
                        in_progress: Vec::new(),
                    }
                }),
        })
    }

    /// How a data request finds its person, by the field `address` names
    /// or by `id`: unlike a sign-in's, whether they are active doesn't
    /// count, and neither does policy, since a request is the person's
    /// own or staff's, which their own line decides.
    fn person_lookup(
        &self,
        variant: &jadpo_check::identity::Variant,
        address: Option<&str>,
    ) -> Option<String> {
        let entity = self.model.entity(&variant.entity)?;
        let column = match address {
            Some(address) => entity
                .fields
                .iter()
                .find(|f| f.name == address)?
                .column
                .clone(),
            None => "id".to_string(),
        };
        let mut bind = Lookup;
        let wheres = self.access(&mut bind, entity, Reach::Read)?;
        Some(statements::user_by(
            &entity.table,
            &column,
            &statements::active(None),
            &wheres,
        ))
    }

    /// How an external token finds its user by its subject, kept in
    /// `columns` (area 8, "`external_token`"; chunk N1b): its first `$1`,
    /// `$2` the time now, and any other from `$3` on.
    fn subject_lookup(
        &self,
        variant: &jadpo_check::identity::Variant,
        columns: &[String],
    ) -> Option<String> {
        let entity = self.model.entity(&variant.entity)?;
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let wheres = self.access(&mut bind, entity, Reach::Read)?;
        Some(statements::user_by_subject(
            &entity.table,
            columns,
            &statements::active(active.as_deref()),
            &wheres,
        ))
    }

    /// How a magic link finds its user, by the field `address` names or,
    /// without one, by its `id` (area 8, "Magic links"): `$1` the address
    /// or the `id`, `$2` the time now.
    fn user_lookup(
        &self,
        variant: &jadpo_check::identity::Variant,
        address: Option<&str>,
    ) -> Option<String> {
        let entity = self.model.entity(&variant.entity)?;
        let column = match address {
            Some(address) => entity
                .fields
                .iter()
                .find(|f| f.name == address)?
                .column
                .clone(),
            None => "id".to_string(),
        };
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let wheres = self.access(&mut bind, entity, Reach::Read)?;
        Some(statements::user_by(
            &entity.table,
            &column,
            &statements::active(active.as_deref()),
            &wheres,
        ))
    }

    /// The sign-in providers (area 8, "Providers"; chunk A7b), each
    /// `SignInMethod`'s value after the language's own, and how a
    /// provider account finds its user through its link.
    fn providers_plan(
        &self,
        identity: &jadpo_check::identity::Identity,
    ) -> Option<jadpo_std::http::ProvidersPlan> {
        if identity.providers.is_empty() {
            return None;
        }
        let user = identity.variant(PrincipalKind::User)?;
        let entity = self.model.entity(&user.entity)?;
        let subject = entity
            .fields
            .iter()
            .find(|field| field.name == user.subject)?;
        let own = jadpo_std::SignInMethod::NAMES.len();
        Some(jadpo_std::http::ProvidersPlan {
            providers: identity
                .providers
                .iter()
                .enumerate()
                .map(|(at, provider)| {
                    // A role's requirement naming the provider makes its
                    // sessions last a day, and one it can meet that needs a
                    // second factor asks the provider for `amr` (chunk A10).
                    let requirements: Vec<&jadpo_check::policy::requires::Requirement> = self
                        .access
                        .memberships
                        .iter()
                        .flat_map(|membership| membership.requires.iter().flatten())
                        .map(|(_, requirement)| requirement)
                        .collect();
                    let names = |requirement: &jadpo_check::policy::requires::Requirement| {
                        requirement
                            .sign_in
                            .as_ref()
                            .is_some_and(|ways| ways.contains(&provider.name))
                    };
                    let named = requirements.iter().any(|requirement| names(requirement));
                    // GitHub never says how a person signed in, so it is
                    // never asked (chunk N1).
                    let github = provider.driver == jadpo_std::http::ProviderDriver::Github;
                    let asks_amr = !github
                        && requirements.iter().any(|requirement| {
                            requirement.multi_factor
                                && (requirement.sign_in.is_none() || names(requirement))
                        });
                    jadpo_std::http::ProviderPlan {
                        name: provider.name.clone(),
                        ordinal: u32::try_from(own + at).unwrap_or(u32::MAX),
                        driver: provider.driver,
                        issuer: provider.issuer.clone(),
                        client_id: provider.client_id.clone(),
                        client_secret: provider.secret.clone(),
                        organisation: provider.organisation.clone(),
                        session_ms: if named {
                            jadpo_std::http::REQUIRED_PROVIDER_SESSION_MS
                        } else {
                            jadpo_std::http::SESSION_LIFETIME_MS
                        },
                        asks_amr,
                    }
                })
                .collect(),
            first_sign_in: self.linked_lookup(user, &subject_columns(subject))?,
        })
    }

    /// How an external token's first sign-in is found again (area 8, "A
    /// person the app has not seen"; chunk A7): by the subject field's
    /// columns, `subject`, else through its link, and the user the action
    /// gave by its `id`. The action is numbered once every callable is
    /// (`crate::Plan`).
    fn linked_lookup(
        &self,
        variant: &jadpo_check::identity::Variant,
        subject: &[String],
    ) -> Option<jadpo_std::http::FirstSignInPlan> {
        let entity = self.model.entity(&variant.entity)?;
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let active = statements::active(active.as_deref());
        let wheres = self.access(&mut bind, entity, Reach::Read)?;
        Some(jadpo_std::http::FirstSignInPlan {
            action: None,
            lookup: statements::linked_user(
                jadpo_check::data::SIGN_IN_LINKS,
                &entity.table,
                subject,
                &active,
                &wheres,
            ),
            by_id: statements::user_with_subject(&entity.table, subject, &active, &wheres),
        })
    }

    /// A user's address by its `id`, the field `address` names (area 8,
    /// "Passkeys"; chunk 5.5z2): `$1` the `id`, `$2` the time now.
    fn address_lookup(
        &self,
        variant: &jadpo_check::identity::Variant,
        address: &str,
    ) -> Option<String> {
        let entity = self.model.entity(&variant.entity)?;
        let column = entity
            .fields
            .iter()
            .find(|f| f.name == address)?
            .column
            .clone();
        let mut bind = Lookup;
        let wheres = self.access(&mut bind, entity, Reach::Read)?;
        Some(statements::address_of(&entity.table, &column, &wheres))
    }

    /// How a passkey is found by its credential ID with its user's record
    /// (area 8, "Passkeys"): `$1` the credential ID, `$2` the time now.
    fn passkey_lookup(&self, variant: &jadpo_check::identity::Variant) -> Option<String> {
        let entity = self.model.entity(&variant.entity)?;
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let mut wheres = vec![statements::held_by_credential()];
        wheres.extend(self.access(&mut bind, entity, Reach::Read)?);
        Some(statements::passkey_lookup(
            jadpo_check::data::PASSKEYS,
            &entity.table,
            &statements::active(active.as_deref()),
            &wheres,
        ))
    }

    /// How one kind of caller is made and, when `looked_up` says something
    /// signs it in, looked up: a user by a session's or an API token's
    /// verifier in `jadpo_sessions`, a service by a key's in
    /// `jadpo_service_keys`.
    fn principal(
        &self,
        variant: &jadpo_check::identity::Variant,
        looked_up: bool,
    ) -> Option<PrincipalPlan> {
        let entity = self.model.entity(&variant.entity)?;
        let subject = entity.fields.iter().find(|f| f.name == variant.subject)?;
        let column = self.column(entity, subject)?;
        let subject_sql = subject
            .columns()
            .iter()
            .map(|(_, ty)| SqlType::of_column(ty).map(SqlType::param))
            .collect::<Option<Vec<_>>>()
            .filter(|types| !types.is_empty())?;
        let mut plan = PrincipalPlan {
            entity: entity.name.clone(),
            store: variant.store.clone(),
            subject: subject.name.clone(),
            column,
            subject_sql,
            lookup: None,
        };
        if !looked_up {
            return Some(plan);
        }
        let mut bind = Lookup;
        let active = match &variant.active {
            Some(condition) => Some(jadpo_sql::condition(&mut bind, entity, condition, false)?),
            None => None,
        };
        let mut wheres = vec![statements::held_by_credential()];
        wheres.extend(self.access(&mut bind, entity, Reach::Read)?);
        let (table, csrf) = match variant.kind {
            PrincipalKind::User => (jadpo_check::data::SESSIONS, true),
            PrincipalKind::Service => (jadpo_check::data::SERVICE_KEYS, false),
        };
        plan.lookup = Some(statements::caller_lookup(
            table,
            csrf,
            &entity.table,
            &subject_columns(subject),
            &statements::active(active.as_deref()),
            &wheres,
        ));
        Some(plan)
    }
}

/// The columns a subject field is kept in, by name, in its layout's order:
/// one, or a standard type's several (chunk N1b).
fn subject_columns(subject: &jadpo_check::data::FieldModel) -> Vec<String> {
    subject
        .columns()
        .into_iter()
        .map(|(column, _)| column)
        .collect()
}
