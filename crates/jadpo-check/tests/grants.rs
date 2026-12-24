//! OAuth grants (area 11, "OAuth grants" to "Disconnecting"; chunk K12): a
//! connection's `credential: OAuthGrant { }`, its package's `oauth:` and
//! each operation's `scope:`, `application { grants: }`, the three routes
//! each grant connection generates, and the two mistakes a call through
//! one can make.

use jadpo_db::{Database, Layout};

use crate::support;

const CONFIG: &str = r#"config {
    database_url: PostgresUrl
    calendar_environment: ProviderEnvironment
    google_client_id: Text
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    session_key: SigningKey
    site: Url
}
"#;

const AUTHENTICATION: &str = r#"authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
"#;

const USER: &str = r#"entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
"#;

const PACKAGE: &str = r#"/// Google Calendar's API.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#;

const PROVIDER: &str = r#"/// Google Calendar's API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
"#;

const EVENTS: &str = r#"public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "calendar.events"
        source: PackageSource.written
    }
    upcoming: {
        method: HttpMethod.get
        path: "/calendar/v3/calendars/primary/events"
        output: AddedEvent
        changes: false
        scope: "calendar.readonly"
        source: PackageSource.written
    }
}
"#;

const NEW_EVENT: &str = r#"/// An event to add.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
"#;

const ADDED_EVENT: &str = r#"/// An event added.
public type AddedEvent = Object {
    id: Text
}
"#;

/// `app.jadpo` with `credential` as the connection's credential and `rest`
/// after `connections:`.
fn app(credential: &str, rest: &str) -> String {
    format!(
        r#"use accounts/entities {{ User }}

application {{
    connections: {{
        main: {{
            driver: Driver.postgres
            url: config.database_url
        }}
        calendar: {{
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: {credential}
        }}
    }}
{rest}}}

principal {{
    user: {{
        subject: User.email
    }}
}}
"#
    )
}

const GRANT: &str = r#"OAuthGrant {
                owner: User
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events"]
                return_to: "/settings/integrations"
            }"#;

const KEY: &str = "    grants: {\n        encryption_key: config.grant_encryption_key\n    }\n";

/// A project's files, the app's own, the provider's and `more`.
fn files<'a>(
    app: &'a str,
    provider: &'a str,
    events: &'a str,
    more: &[(&'a str, &'a str)],
) -> Vec<(&'a str, &'a str)> {
    let mut out = vec![
        ("app.jadpo", app),
        ("config.jadpo", CONFIG),
        ("authentication.jadpo", AUTHENTICATION),
        ("domains/accounts/entities/user.jadpo", USER),
        ("shared/providers/google_calendar/v3/package.jadpo", PACKAGE),
        (
            "shared/providers/google_calendar/v3/provider.jadpo",
            provider,
        ),
        (
            "shared/providers/google_calendar/v3/resources/events.jadpo",
            events,
        ),
        (
            "shared/providers/google_calendar/v3/types/new_event.jadpo",
            NEW_EVENT,
        ),
        (
            "shared/providers/google_calendar/v3/types/added_event.jadpo",
            ADDED_EVENT,
        ),
    ];
    out.extend_from_slice(more);
    out
}

fn problems(files: &[(&str, &str)]) -> Vec<String> {
    support::problems(Layout::Project, files)
        .into_iter()
        .filter(|problem| !problem.contains(" record."))
        .collect()
}

#[test]
fn a_grant_connection_checks_and_generates_its_five_routes() {
    let app = app(GRANT, KEY);
    let files = files(&app, PROVIDER, EVENTS, &[]);
    assert_eq!(problems(&files), Vec::<String>::new());
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let grants = jadpo_check::grants::grants(&db, project);
    assert_eq!(grants.key.as_deref(), Some("grant_encryption_key"));
    let [calendar] = grants.connections.as_slice() else {
        panic!("{:?}", grants.connections);
    };
    assert_eq!(
        (
            calendar.owner.as_str(),
            calendar.store.as_str(),
            calendar.client_id.as_str(),
            calendar.client_secret.as_str(),
            calendar.return_to.as_str(),
        ),
        (
            "User",
            "main",
            "google_client_id",
            "google_client_secret",
            "/settings/integrations"
        )
    );
    assert_eq!(calendar.scopes, ["calendar.events"]);
    assert_eq!(calendar.token, "https://oauth2.googleapis.com/token");
    assert_eq!(
        calendar.revoke.as_deref(),
        Some("https://oauth2.googleapis.com/revoke")
    );
    let routes: Vec<String> = jadpo_check::routes::generated::generating(&db, project)
        .into_values()
        .flatten()
        .flat_map(|what| what.routes())
        .filter(|route| route.generated == "grant")
        .map(|route| format!("{} {}", route.label(), route.authentication))
        .collect();
    assert_eq!(
        routes,
        [
            "POST /connections/calendar/start user",
            "GET /connections/calendar/callback none",
            "POST /connections/calendar/complete user",
            "POST /connections/calendar/disconnect user",
            "GET /connections/calendar/status user",
        ]
    );
    // Its tables live beside the owner's records.
    let schema = jadpo_check::data::schema(&db, project);
    let main = schema.stores.get("main").expect("main");
    for table in [
        "jadpo_grants",
        "jadpo_grant_starts",
        "jadpo_grant_completions",
        "jadpo_grant_revocations",
    ] {
        assert!(main.tables.contains_key(table), "{table}");
    }
}

#[test]
fn a_grant_needs_its_key_and_the_site_it_comes_back_to() {
    let app = app(GRANT, "");
    let found = problems(&files(&app, PROVIDER, EVENTS, &[]));
    assert_eq!(
        found,
        [
            "app.jadpo connection.key_missing: `calendar`'s grant needs `application { grants: { encryption_key: } }`"
        ]
    );
    let not_a_key = app_with(
        GRANT,
        "    grants: {\n        encryption_key: config.google_client_id\n    }\n",
    );
    assert_eq!(
        problems(&files(&not_a_key, PROVIDER, EVENTS, &[])),
        [
            "app.jadpo connection.value_invalid: `encryption_key:` reads `google_client_id`, which isn't a `SigningKey`"
        ]
    );
    let written = app_with(
        GRANT,
        "    grants: {\n        encryption_key: \"in-the-source\"\n    }\n",
    );
    assert_eq!(
        problems(&files(&written, PROVIDER, EVENTS, &[])),
        ["app.jadpo connection.value_invalid: A grant encryption key is written in the source"]
    );
    let key = app_with(GRANT, KEY);
    let no_origin = "authentication {\n    api_token: {}\n}\n";
    let mut without = files(&key, PROVIDER, EVENTS, &[]);
    for file in &mut without {
        if file.0 == "authentication.jadpo" {
            file.1 = no_origin;
        }
    }
    let found = problems(&without);
    assert!(
        found.contains(&"app.jadpo semantic.auth_setting_required: `calendar`'s grant needs the browser session's `origin:`".to_string()),
        "{found:?}"
    );
}

fn app_with(credential: &str, rest: &str) -> String {
    app(credential, rest)
}

#[test]
fn a_grant_says_whose_it_is_which_client_asks_and_for_what() {
    let cases = [
        (
            GRANT.replace("owner: User", "owner: Usr"),
            "app.jadpo connection.value_invalid: `calendar`'s grant is owned by `Usr`, which isn't an entity",
        ),
        (
            GRANT.replace(
                "client_secret: config.google_client_secret",
                "client_secret: config.google_client_id",
            ),
            "app.jadpo connection.value_invalid: `calendar`'s client secret must be a secret setting",
        ),
        (
            GRANT.replace(r#"["calendar.events"]"#, "[]"),
            "app.jadpo connection.value_invalid: `calendar`'s `scopes:` lists no scope",
        ),
        (
            GRANT.replace(r#"["calendar.events"]"#, r#"["calendar events"]"#),
            "app.jadpo connection.value_invalid: `calendar`'s `scopes:` holds something that isn't a scope",
        ),
        (
            GRANT.replace(
                r#""/settings/integrations""#,
                r#""https://elsewhere.example/""#,
            ),
            "app.jadpo connection.value_invalid: `calendar`'s `return_to:` isn't a path on the app's own site",
        ),
        (
            GRANT.replace(r#""/settings/integrations""#, r#""//elsewhere.example""#),
            "app.jadpo connection.value_invalid: `calendar`'s `return_to:` isn't a path on the app's own site",
        ),
        (
            GRANT.replace("return_to:", "come_back_to:"),
            "app.jadpo connection.key_invalid: `calendar`'s grant has no key `come_back_to:`",
        ),
        (
            "config.google_client_secret".to_string(),
            "app.jadpo connection.value_invalid: `calendar`'s credential must be an `OAuthGrant`",
        ),
    ];
    for (credential, expected) in cases {
        let app = app(&credential, KEY);
        let found = problems(&files(&app, PROVIDER, EVENTS, &[]));
        assert!(
            found.contains(&expected.to_string()),
            "{expected}\n{found:#?}"
        );
    }
    let without = GRANT.replace("                scopes: [\"calendar.events\"]\n", "");
    let app = app(&without, KEY);
    let found = problems(&files(&app, PROVIDER, EVENTS, &[]));
    assert!(
        found.contains(
            &"app.jadpo connection.key_missing: `calendar`'s grant doesn't give `scopes:`"
                .to_string()
        ),
        "{found:#?}"
    );
}

#[test]
fn a_provider_connected_through_oauth_gives_its_addresses_and_each_scope() {
    let without_oauth = PROVIDER.replace(
        r#"    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
"#,
        "",
    );
    let app = app(GRANT, KEY);
    let found = problems(&files(&app, &without_oauth, EVENTS, &[]));
    assert!(
        found.contains(&"app.jadpo connection.value_invalid: `calendar`'s credential is an `OAuthGrant`, but `GoogleCalendar.v3` declares no `oauth:`".to_string()),
        "{found:#?}"
    );
    let path = "shared/providers/google_calendar/v3/provider.jadpo";
    let cases = [
        (
            PROVIDER.replace(
                "        token: \"https://oauth2.googleapis.com/token\"\n",
                "",
            ),
            "`oauth:` doesn't give `token:`",
        ),
        (
            PROVIDER.replace(
                "https://oauth2.googleapis.com/token",
                "http://oauth2.googleapis.com/token",
            ),
            "`oauth:`'s `token:` isn't an HTTPS address",
        ),
        (
            PROVIDER.replace("revoke:", "refresh:"),
            "`oauth:` has no key `refresh:`",
        ),
        (
            PROVIDER.replace(
                "credential: CredentialScheme.bearer",
                "credential: CredentialScheme.basic",
            ),
            "`oauth:` needs `credential: CredentialScheme.bearer`",
        ),
    ];
    for (provider, expected) in cases {
        let found = problems(&files(&app, &provider, EVENTS, &[]));
        let expected = format!("{path} package.provider_invalid: {expected}");
        assert!(found.contains(&expected), "{expected}\n{found:#?}");
    }
    let unscoped = EVENTS.replace("        scope: \"calendar.readonly\"\n", "");
    let found = problems(&files(&app, PROVIDER, &unscoped, &[]));
    assert!(
        found.contains(&"shared/providers/google_calendar/v3/resources/events.jadpo package.operation_invalid: `events.upcoming` doesn't give `scope:`".to_string()),
        "{found:#?}"
    );
}

#[test]
fn a_call_through_a_grant_asks_only_for_its_scopes_and_names_its_owner() {
    let app = app(GRANT, KEY);
    let call = |body: &str| {
        format!(
            "use app {{ calendar }}\nuse shared/providers/google_calendar\n\n/// Calls the calendar.\naction reach(me: Principal.user, event: GoogleCalendar.NewEvent) -> GoogleCalendar.AddedEvent {{\n    return {body}\n}}\n"
        )
    };
    let path = "domains/accounts/actions/reach.jadpo";
    let outside = call("calendar.events.upcoming(on_behalf_of: me.id)");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &outside)])),
        [format!(
            "{path} connection.scope_not_requested: `calendar.events.upcoming` needs the scope `calendar.readonly`, which `calendar` doesn't ask for"
        )]
    );
    let nobody = call("calendar.events.insert(event)");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &nobody)])),
        [format!(
            "{path} connection.on_behalf_of_missing: `calendar.events.insert` doesn't say whose grant it uses"
        )]
    );
    let named = call("calendar.events.insert(event, on_behalf_of: me.id)");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &named)])),
        Vec::<String>::new()
    );
    let wrong = call("calendar.events.insert(event, on_behalf_of: event)");
    let found = problems(&files(&app, PROVIDER, EVENTS, &[(path, &wrong)]));
    assert!(
        found.len() == 1 && found[0].starts_with(&format!("{path} type.mismatch")),
        "{found:#?}"
    );
}

/// The `accounts` domain's `NotConnected` failure.
const NOT_CONNECTED: &str = "/// The calendar isn't connected.\ntype NotConnected = Failure {\n    kind: FailureKind.conflict\n}\n";

#[test]
fn a_call_through_a_grant_maps_a_missing_or_revoked_grant() {
    let app = app(GRANT, KEY);
    let path = "domains/accounts/actions/reach.jadpo";
    let action = |arms: &str| {
        format!(
            "use app {{ calendar }}\nuse shared/providers/google_calendar\nuse accounts/failures {{ NotConnected }}\n\n/// Calls the calendar.\naction reach(me: Principal.user, event: GoogleCalendar.NewEvent) fails NotConnected -> GoogleCalendar.AddedEvent {{\n    return attempt calendar.events.insert(event, on_behalf_of: me.id) {{\n{arms}    }}\n}}\n"
        )
    };
    let failure = (
        "domains/accounts/failures/not_connected.jadpo",
        NOT_CONNECTED,
    );
    let both = action("        grant_missing: NotConnected\n        grant_revoked: NotConnected\n");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &both), failure])),
        Vec::<String>::new()
    );
    let near = action("        grant_mising: NotConnected\n");
    let found = problems(&files(&app, PROVIDER, EVENTS, &[(path, &near), failure]));
    assert_eq!(
        found,
        [format!(
            "{path} failure.unknown_mapping: `calendar.events.insert(...)` has no `grant_mising:` condition to map"
        )]
    );
}

#[test]
fn a_grant_is_disconnected_by_its_owner_from_code() {
    let app = app(GRANT, KEY);
    let path = "domains/accounts/actions/leave.jadpo";
    let action = |body: &str| {
        format!(
            "use app {{ calendar }}\n\n/// Disconnects the caller's calendar.\naction leave(me: Principal.user) -> Unit {{\n    {body}\n}}\n"
        )
    };
    let named = action("calendar.disconnect(on_behalf_of: me.id)");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &named)])),
        Vec::<String>::new()
    );
    let nobody = action("calendar.disconnect()");
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &[(path, &nobody)])),
        [format!(
            "{path} connection.on_behalf_of_missing: `calendar.disconnect` doesn't say whose grant it uses"
        )]
    );
}

#[test]
fn a_revoked_grant_is_an_event_the_app_listens_for() {
    let app = app(GRANT, KEY);
    let action = "/// Notes a revoked grant.\naction noted(event: GrantRevoked) -> Unit {\n}\n";
    let subscriber = "use accounts/actions { noted }\n\n/// Notes each revoked grant.\nsubscriber revocations {\n    on: GrantRevoked\n    run: noted(event)\n}\n";
    let more = [
        ("domains/accounts/actions/noted.jadpo", action),
        ("domains/accounts/subscribers/revocations.jadpo", subscriber),
    ];
    assert_eq!(
        problems(&files(&app, PROVIDER, EVENTS, &more)),
        Vec::<String>::new()
    );
}

/// Whether an owner is connected is a `GET` for a signed-in caller, the
/// owner from the query string, answering with the grant's scopes and when
/// it connected and nothing a token gives (area 11, "Whether an owner is
/// connected"; chunk K12c).
#[test]
fn a_grant_connections_status_is_a_read_that_names_no_token() {
    let app = app(GRANT, KEY);
    let files = files(&app, PROVIDER, EVENTS, &[]);
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let document = jadpo_check::routes::openapi::document(&db, project, "main", "app", "1")
        .expect("a document");
    let status = document
        .get("paths")
        .and_then(|paths| paths.get("/connections/calendar/status"))
        .and_then(|path| path.get("get"))
        .expect("the status route");
    let text = status.to_text();
    assert_eq!(
        status.get("x-jadpo-generated").map(|value| value.to_text()),
        Some("true".to_string()),
        "{text}"
    );
    assert!(status.get("x-jadpo-changes").is_none(), "{text}");
    let owner = &status
        .get("parameters")
        .and_then(|parameters| parameters.as_array())
        .expect("parameters")[0];
    assert_eq!(
        ["name", "in", "required"].map(|key| owner.get(key).map(|value| value.to_text())),
        [
            Some("\"owner\"".to_string()),
            Some("\"query\"".to_string()),
            Some("true".to_string())
        ]
    );
    let answer = status
        .get("responses")
        .and_then(|responses| responses.get("200"))
        .and_then(|ok| ok.get("content"))
        .and_then(|content| content.get("application/json"))
        .and_then(|json| json.get("schema"))
        .expect("the answer");
    let properties = answer.get("properties").expect("properties");
    for field in ["connected", "scopes", "connected_at"] {
        assert!(properties.get(field).is_some(), "{field}: {text}");
    }
    assert_eq!(
        answer
            .get("additionalProperties")
            .map(|value| value.to_text()),
        Some("false".to_string())
    );
    assert!(
        status
            .get("responses")
            .and_then(|responses| responses.get("403"))
            .is_some(),
        "{text}"
    );
    for word in ["token", "expires"] {
        assert!(!text.to_ascii_lowercase().contains(word), "{text}");
    }
}

#[test]
fn an_app_route_on_a_grant_routes_path_is_the_runtimes() {
    let app = app(GRANT, KEY);
    let routes = "use accounts/actions { nothing }\n\n/// Something on the grant's path.\nroutes Connections {\n    prefix: /connections\n    POST /calendar/start {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: nothing()\n    }\n}\n";
    let action = "/// Does nothing.\naction nothing() -> Unit {\n}\n";
    let policy = "use accounts\n\npolicy {\n    actions: {\n        accounts.nothing: [Access.public]\n    }\n}\n";
    let found = problems(&files(
        &app,
        PROVIDER,
        EVENTS,
        &[
            ("domains/accounts/routes/connections.jadpo", routes),
            ("domains/accounts/actions/nothing.jadpo", action),
            ("policy.jadpo", policy),
        ],
    ));
    assert!(
        found.iter().any(|problem| problem.contains(
            "route.path_overlap: `POST /connections/calendar/start` is the runtime's grant start"
        )),
        "{found:#?}"
    );
}

/// A connection started with an API token is completed by that token
/// posting the code the callback gave: a `POST` for a signed-in caller
/// taking `{ "completion": "<code>" }` and answering `204`, or `403
/// grant_failed` (area 11, "Connecting").
#[test]
fn a_grant_connections_completion_takes_the_code_the_callback_gave() {
    let app = app(GRANT, KEY);
    let files = files(&app, PROVIDER, EVENTS, &[]);
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let document = jadpo_check::routes::openapi::document(&db, project, "main", "app", "1")
        .expect("a document");
    let complete = document
        .get("paths")
        .and_then(|paths| paths.get("/connections/calendar/complete"))
        .and_then(|path| path.get("post"))
        .expect("the completion route");
    let text = complete.to_text();
    assert_eq!(
        complete
            .get("x-jadpo-generated")
            .map(|value| value.to_text()),
        Some("true".to_string()),
        "{text}"
    );
    assert!(
        complete.get("security").is_none(),
        "a signed-in caller: {text}"
    );
    let schema = complete
        .get("requestBody")
        .and_then(|body| body.get("content"))
        .and_then(|content| content.get("application/json"))
        .and_then(|json| json.get("schema"))
        .expect("the body");
    assert!(
        schema
            .get("properties")
            .and_then(|properties| properties.get("completion"))
            .is_some(),
        "{text}"
    );
    let responses = complete.get("responses").expect("responses");
    assert!(responses.get("204").is_some(), "{text}");
    assert!(responses.get("403").is_some(), "{text}");
    let failed = document
        .get("components")
        .and_then(|components| components.get("schemas"))
        .and_then(|schemas| schemas.get("GrantFailed"))
        .expect("the failure")
        .to_text();
    assert!(failed.contains("grant_failed"), "{failed}");
    let callback = document
        .get("paths")
        .and_then(|paths| paths.get("/connections/calendar/callback"))
        .expect("the callback")
        .to_text();
    for said in ["?completion=", "grant_other_browser"] {
        assert!(callback.contains(said), "{said}: {callback}");
    }
}
