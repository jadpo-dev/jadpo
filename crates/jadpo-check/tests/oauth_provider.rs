//! Acting as an OAuth provider (area 8, "Acting as an OAuth provider"):
//! `oauth_provider:` in `authentication { }`, its scopes narrowing policy
//! as an external token's do, the consent page's `oauth` operations and
//! the `OAuthClient` operations. Every mistake is refused; what a token
//! may then do at run time is `jadpo-cli`'s `oauth_provider` test.

use jadpo_db::Layout;

use crate::support;

const OAUTH: &str = r#"    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            notes_read: {
                token: "notes:read"
                description: "See your notes"
            }
            notes_write: {
                token: "notes:write"
                description: "Write notes for you"
            }
        }
    }"#;

const SESSION: &str = r#"    browser_session: {
        cookie: "notes"
        origin: config.browser_origin
    }"#;

const KEY: &str = "application {\n    field_encryption_key: config.field_key\n}\n";

const NEEDS: &str = r#"        scopes: {
            read: OAuthScope.notes_read
            create: OAuthScope.notes_write
        }"#;

/// `application { }` as `application` writes it, `authentication { }`
/// holding `session` and `oauth`, `Note`'s policy's `scopes:` as `needs`
/// writes it, root `policy { }` as `root` writes it, and `code`.
fn project(
    application: &str,
    session: &str,
    oauth: &str,
    needs: &str,
    root: &str,
    code: &str,
) -> String {
    format!(
        r#"{application}
config {{
    oauth_issuer: Url
    browser_origin: Url
    field_key: EncryptionKey
    audience: Text
}}

principal {{
    user: {{
        subject: Writer.handle
    }}
}}

authentication {{
{session}
{oauth}
}}

{root}

type Handle = Text {{
    max_length: 40
}}

type NoteText = Text {{
    max_length: 200
}}

entity Writer {{
    id: Uuid
    handle: Handle {{
        unique: true
    }}

    policy: {{
        read: [id]
    }}
}}

entity Note {{
    id: Uuid
    writer_id: Writer.id {{
        on_delete: OnDelete.cascade
    }}
    text: NoteText

    policy: {{
        create: [writer_id]
        read: [writer_id]
        update: [writer_id]
{needs}
    }}
}}

{code}"#
    )
}

fn check(
    application: &str,
    session: &str,
    oauth: &str,
    needs: &str,
    root: &str,
    code: &str,
) -> Vec<String> {
    support::problems(
        Layout::Loose,
        &[(
            "main.jadpo",
            &project(application, session, oauth, needs, root, code),
        )],
    )
    .iter()
    .map(|line| {
        line.split_once(' ')
            .map_or(line.as_str(), |(_, rest)| rest)
            .to_string()
    })
    .collect()
}

/// The consent page's routes and actions.
const CONSENT: &str = r#"type Consent = Input {
    request_id: Uuid
}

type ConsentView = Output {
    client_name: Text
    redirect_host: Text
    scopes: List<Text>
}

type Redirect = Output {
    address: Url
}

action describe(input: Consent) -> ConsentView {
    var asked: OAuthRequest = oauth.request(input.request_id)
    return ConsentView {
        client_name: asked.client_name
        redirect_host: asked.redirect_host
        scopes: list.map(asked.scopes, scope -> scope.description)
    }
}

action allow(input: Consent, caller: Principal.user) -> Redirect {
    var approved: OAuthRedirect = oauth.approve(input.request_id, caller)
    return Redirect {
        address: approved.address
    }
}

action refuse(input: Consent) -> Redirect {
    var denied: OAuthRedirect = oauth.deny(input.request_id)
    return Redirect {
        address: denied.address
    }
}

routes Consents {
    prefix: /oauth/consent
    POST /describe {
        input: Consent
        output: ConsentView
        run: describe(input)
    }
    POST /allow {
        input: Consent
        output: Redirect
        run: allow(input, current_principal.user)
    }
    POST /refuse {
        input: Consent
        output: Redirect
        run: refuse(input)
    }
}"#;

#[test]
fn a_provider_its_scopes_and_its_consent_routes_check() {
    let found = check(KEY, SESSION, OAUTH, NEEDS, "", CONSENT);
    assert_eq!(found, Vec::<String>::new(), "{found:#?}");
}

#[test]
fn each_mistake_in_the_settings_is_refused() {
    for (oauth, message) in [
        (
            "    oauth_provider: \"yes\"",
            "semantic.auth_setting_invalid: `oauth_provider:` isn't a block",
        ),
        (
            "    oauth_provider: {\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_required: `oauth_provider:` has no `issuer:`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_required: `oauth_provider:` has no `consent:`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n    }",
            "semantic.auth_setting_required: `oauth_provider:` has no `scopes:`",
        ),
        (
            "    oauth_provider: {\n        issuer: \"https://notes.example\"\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_invalid: `issuer:` doesn't read a setting",
        ),
        (
            "    oauth_provider: {\n        issuer: config.field_key\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_invalid: `issuer:` reads `field_key`, which isn't a `Url`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"https://evil.example/consent\"\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_invalid: `consent:` isn't a path on the application's site",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: \"notes:read\" }\n    }",
            "semantic.auth_setting_invalid: `notes_read:` isn't a block",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"notes:read\" } }\n    }",
            "semantic.auth_setting_required: `notes_read:` has no `description:`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { description: \"See\" } }\n    }",
            "semantic.auth_setting_required: `notes_read:` has no `token:`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"openid\" description: \"See\" } }\n    }",
            "semantic.auth_setting_invalid: `openid` is OpenID Connect's own scope",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: { notes_read: { token: \"notes read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_invalid: `notes read` isn't a scope-token",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: {\n            notes_read: { token: \"notes:read\" description: \"See\" }\n            notes_view: { token: \"notes:read\" description: \"View\" }\n        }\n    }",
            "semantic.auth_setting_invalid: `notes_view` and `notes_read` both read `notes:read`",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: {}\n    }",
            "semantic.auth_setting_invalid: `scopes:` declares no scope",
        ),
        (
            "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        lifetime: 1h\n        scopes: { notes_read: { token: \"notes:read\" description: \"See\" } }\n    }",
            "semantic.auth_setting_unknown: `lifetime` isn't an `oauth_provider` setting",
        ),
        (
            "    oauth_token: {}",
            "semantic.auth_method_unknown: `oauth_token:` is declared by `oauth_provider:`",
        ),
    ] {
        let found = check(KEY, SESSION, oauth, "", "", "");
        assert!(
            found.iter().any(|line| line == message),
            "{oauth}: {found:#?}"
        );
        assert!(
            !found.iter().any(|line| line.starts_with("toolchain.")),
            "{oauth}: {found:#?}"
        );
    }
}

#[test]
fn a_provider_needs_a_browser_session_its_origin_and_a_field_key() {
    for (application, session, message) in [
        (
            KEY,
            "    api_token: {}",
            "semantic.auth_setting_required: `oauth_provider:` needs a browser session",
        ),
        (
            KEY,
            "    browser_session: {\n        cookie: \"notes\"\n    }",
            "semantic.auth_setting_required: `oauth_provider:` needs the browser session's `origin:`",
        ),
        (
            "",
            SESSION,
            "semantic.auth_setting_required: `oauth_provider:` needs `field_encryption_key:`",
        ),
    ] {
        let found = check(application, session, OAUTH, "", "", "");
        assert!(
            found.iter().any(|line| line == message),
            "{session}: {found:#?}"
        );
    }
}

#[test]
fn a_scope_means_one_scope_token_in_every_way_in() {
    let session = format!(
        "{SESSION}\n    external_token: {{\n        issuer: config.oauth_issuer\n        audience: config.audience\n        scopes: {{\n            notes_read: \"notes:view\"\n        }}\n    }}"
    );
    let found = check(KEY, &session, OAUTH, "", "", "");
    assert!(
        found.iter().any(|line| {
            line == "semantic.auth_setting_invalid: `notes_read` reads `notes:read` here and `notes:view` elsewhere"
        }),
        "{found:#?}"
    );
    // The same name for the same scope-token is one scope.
    let same = session.replace("notes:view", "notes:read");
    let found = check(KEY, &same, OAUTH, NEEDS, "", "");
    assert!(
        !found.iter().any(|line| line.starts_with("semantic.")),
        "{found:#?}"
    );
}

#[test]
fn the_consent_operations_run_in_an_action_with_a_provider() {
    let found = check(
        KEY,
        SESSION,
        "",
        "",
        "",
        "action describe(request_id: Uuid) -> Text {\n    var asked: OAuthRequest = oauth.request(request_id)\n    return asked.client_name\n}",
    );
    assert!(
        found.iter().any(|line| line
            == "semantic.auth_setting_required: `oauth.request` needs `oauth_provider:`"),
        "{found:#?}"
    );
    // Only an action keeps clients or decides a request.
    let found = check(
        KEY,
        SESSION,
        OAUTH,
        "",
        "",
        "test \"lists the clients\" {\n    var listed: List<IssuedClient> = OAuthClient.list()\n}",
    );
    assert!(
        found
            .iter()
            .any(|line| line == "type.auth_sessions_context: A test can't call `OAuthClient.list`"),
        "{found:#?}"
    );
    let found = check(
        KEY,
        SESSION,
        OAUTH,
        "",
        "",
        "action allow(request_id: Uuid) -> Url {\n    var approved: OAuthRedirect = oauth.approve(request_id)\n    return approved.address\n}",
    );
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("type.argument_count: `oauth.approve` takes")),
        "{found:#?}"
    );
}

/// An action that registers a client, and its route.
const REGISTERS: &str = r#"type NewClient = Input {
    name: Text
    redirect_uris: List<Url>
}

type ClientView = Output {
    client_id: Uuid
}

action add_client(input: NewClient) -> ClientView {
    var registered: RegisteredClient = OAuthClient.register(input.name, input.redirect_uris, confidential: false)
    return ClientView {
        client_id: registered.client_id
    }
}

action list_clients() -> List<ClientView> {
    var listed: List<IssuedClient> = OAuthClient.list()
    return list.map(listed, client -> ClientView { client_id: client.client_id })
}

type GoneClient = Input {
    client_id: Uuid
}

action remove_client(input: GoneClient) {
    OAuthClient.revoke(input.client_id)
}

routes Clients {
    prefix: /clients
    POST / {
        input: NewClient
        output: ClientView
        run: add_client(input)
    }
    GET / {
        output: List<ClientView>
        run: list_clients()
    }
    POST /remove {
        input: GoneClient
        status: SuccessStatus.no_content
        run: remove_client(input)
    }
}"#;

#[test]
fn keeping_clients_needs_the_actions_own_line_in_root_policy() {
    let found = check(KEY, SESSION, OAUTH, "", "", REGISTERS);
    for action in ["add_client", "list_clients", "remove_client"] {
        assert!(
            found
                .iter()
                .any(|line| line.starts_with("policy.effect_ungranted:")
                    && line.contains(&format!("runs `{action}`, which keeps OAuth clients"))),
            "{action}: {found:#?}"
        );
    }
    let root = "policy {\n    actions: {\n        add_client: [Access.authenticated]\n        list_clients: [Access.authenticated]\n        remove_client: [Access.authenticated]\n    }\n}";
    let found = check(KEY, SESSION, OAUTH, "", root, REGISTERS);
    assert_eq!(found, Vec::<String>::new(), "{found:#?}");
    // `confidential:` is said by name.
    let found = check(
        KEY,
        SESSION,
        OAUTH,
        "",
        root,
        &REGISTERS.replace("confidential: false", "false"),
    );
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("type.argument_count: `OAuthClient.register` takes")),
        "{found:#?}"
    );
}

#[test]
fn a_route_at_an_endpoint_is_the_runtimes() {
    let code = format!(
        "{CONSENT}\n\ntype Token = Output {{\n    text: Text\n}}\n\naction token() -> Token {{\n    return Token {{\n        text: \"t\"\n    }}\n}}\n\nroutes Tokens {{\n    prefix: /oauth\n    POST /token {{\n        output: Token\n        run: token()\n    }}\n}}"
    );
    let found = check(KEY, SESSION, OAUTH, "", "", &code);
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("route.path_overlap:")
                && line.contains("OAuth token endpoint")),
        "{found:#?}"
    );
}

#[test]
fn a_route_at_the_revocation_endpoint_is_the_runtimes() {
    let code = format!(
        "{CONSENT}\n\ntype Revoked = Output {{\n    text: Text\n}}\n\naction revoked() -> Revoked {{\n    return Revoked {{\n        text: \"t\"\n    }}\n}}\n\nroutes Revocations {{\n    prefix: /oauth\n    POST /revoke {{\n        output: Revoked\n        run: revoked()\n    }}\n}}"
    );
    let found = check(KEY, SESSION, OAUTH, "", "", &code);
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("route.path_overlap:")
                && line.contains("OAuth revocation endpoint")),
        "{found:#?}"
    );
}

/// The user's store on D1 (chunk Q20e): the provider's tables go with it.
#[test]
fn a_d1_user_store_is_accepted() {
    let found = support::problems(
        Layout::Loose,
        &[
            (
                "app.jadpo",
                "application {\n    field_encryption_key: config.field_key\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n",
            ),
            ("main.jadpo", &project("", SESSION, OAUTH, "", "", "")),
        ],
    );
    assert!(
        !found.iter().any(|line| line.contains("oauth_provider")),
        "{found:#?}"
    );
}

/// The principal with a service beside its user, a robot that writes
/// notes for its owner.
const WITH_SERVICE: &str = "principal {\n    user: {\n        subject: Writer.handle\n    }\n    service: {\n        subject: Robot.name\n    }\n}";

/// The robot, which its owner may update and so tie a client to.
const ROBOT: &str = r#"entity Robot {
    id: Uuid
    owner_id: Writer.id {
        on_delete: OnDelete.cascade
    }
    name: Handle {
        unique: true
    }

    policy: {
        read: [owner_id]
        update: [owner_id]
    }
}"#;

/// An action that registers a client tied to a robot (area 8, "Client
/// credentials"), and lists the clients with the service each acts as.
const REGISTERS_SERVICE: &str = r#"type NewRobotClient = Input {
    name: Text
    robot_id: Robot.id
}

type RobotClient = Output {
    client_id: Uuid
    client_secret: ClientSecret?
}

type ClientService = Output {
    client_id: Uuid
    service_id: Robot.id?
}

action add_robot_client(input: NewRobotClient) -> RobotClient {
    var registered: RegisteredClient = OAuthClient.register(input.name, [], confidential: true, service: input.robot_id)
    return RobotClient {
        client_id: registered.client_id
        client_secret: registered.client_secret
    }
}

action client_services() -> List<ClientService> {
    var listed: List<IssuedClient> = OAuthClient.list()
    return list.map(listed, client -> ClientService { client_id: client.client_id  service_id: client.service_id })
}

routes RobotClients {
    prefix: /robot-clients
    POST / {
        input: NewRobotClient
        output: RobotClient
        run: add_robot_client(input)
    }
    GET / {
        output: List<ClientService>
        run: client_services()
    }
}"#;

/// Root policy letting signed-in writers keep robot clients.
const KEEPS_ROBOT_CLIENTS: &str = "policy {\n    actions: {\n        add_robot_client: [Access.authenticated]\n        client_services: [Access.authenticated]\n    }\n}";

/// The project, with the robot as the principal's service when `service`.
fn with_robot(code: &str, service: bool) -> Vec<String> {
    let mut text = project(
        KEY,
        SESSION,
        OAUTH,
        NEEDS,
        KEEPS_ROBOT_CLIENTS,
        &format!("{ROBOT}\n\n{code}"),
    );
    if service {
        let user = "principal {\n    user: {\n        subject: Writer.handle\n    }\n}";
        assert!(text.contains(user));
        text = text.replacen(user, WITH_SERVICE, 1);
    }
    support::problems(Layout::Loose, &[("main.jadpo", &text)])
        .iter()
        .map(|line| {
            line.split_once(' ')
                .map_or(line.as_str(), |(_, rest)| rest)
                .to_string()
        })
        .collect()
}

#[test]
fn a_confidential_client_is_tied_to_a_service_by_its_id() {
    let found = with_robot(REGISTERS_SERVICE, true);
    assert_eq!(found, Vec::<String>::new(), "{found:#?}");
}

#[test]
fn a_client_tied_to_a_service_needs_the_principals_service() {
    let found = with_robot(REGISTERS_SERVICE, false);
    assert!(
        found.iter().any(|line| line
            == "semantic.auth_principal_required: `OAuthClient.register` ties a client to a service, but no `service:` is declared"),
        "{found:#?}"
    );
}

#[test]
fn a_client_is_tied_to_the_services_id_after_confidential() {
    // `service:` comes after `confidential:`.
    let found = with_robot(
        &REGISTERS_SERVICE.replace(
            "confidential: true, service: input.robot_id",
            "service: input.robot_id, confidential: true",
        ),
        true,
    );
    assert!(
        found
            .iter()
            .any(|line| line.starts_with("type.argument_count: `OAuthClient.register` takes")),
        "{found:#?}"
    );
    // It is the service's `id`, never another record's.
    let found = with_robot(
        &REGISTERS_SERVICE.replace("robot_id: Robot.id\n}", "robot_id: Writer.id\n}"),
        true,
    );
    assert!(
        found.iter().any(|line| line.starts_with("type.")),
        "{found:#?}"
    );
}
