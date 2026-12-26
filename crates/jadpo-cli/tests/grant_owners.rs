//! Whether an owner is connected, and a grant that follows its owner's
//! record (area 11, "Whether an owner is connected" and "Disconnecting";
//! chunk K12c), over real PostgreSQL, with the fake authorisation server
//! of `oauth_grants` on the host's outbound seam; no network is used.
//!
//! The status read answers with a grant's scopes and when it connected and
//! never anything from a token, and only to a caller who may read the
//! owner's record. Deleting an organisation, with the teams that cascade
//! from it, leaves no grant of either in `jadpo_grants`, keeps each sealed
//! only until the tick has revoked it at the provider.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Executor, Host};
use serde_json::{Value, json};

use super::oauth_grants::{AUTHORIZE, Native, Provider, REVOKE, T0, TOKEN, compiled, variables};
use super::provider_sign_in::{form, header};

const ANN: &str = "00000000-0000-4000-8000-0000000000a1";
const BO: &str = "00000000-0000-4000-8000-0000000000b2";
const CY: &str = "00000000-0000-4000-8000-0000000000c3";
const ORG: &str = "00000000-0000-4000-8000-00000000d001";
const TEAM: &str = "00000000-0000-4000-8000-00000000e001";
const OLD: &str = "00000000-0000-4000-8000-00000000d002";
const OLD_TEAM: &str = "00000000-0000-4000-8000-00000000e002";
const NOBODY: &str = "00000000-0000-4000-8000-0000000000ff";

const FILES: [(&str, &str); 16] = [
    (
        "app.jadpo",
        r#"use accounts/entities { Member, Organisation, Team }

application {
    display_name: "Rota"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: Organisation
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events", "calendar.readonly"]
                return_to: "/settings/integrations"
            }
        }
        team_calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: Team
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events"]
                return_to: "/settings/teams"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: Member.handle
        active: Member.active == true
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    database_url: PostgresUrl
    google_client_id: Text
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    session_key: SigningKey
    site: Url
    calendar_environment: ProviderEnvironment
    organisation_retention: Duration {
        default: 730d
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "rota_session"
        origin: config.site
        signing_key: config.session_key
    }
    api_token: {
        signing_key: config.session_key
    }
}
"#,
    ),
    (
        "domains/accounts/entities/member.jadpo",
        r#"entity Member {
    id: Uuid
    handle: Text {
        unique: true
    }
    active: Bool

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
"#,
    ),
    (
        "domains/accounts/entities/organisation.jadpo",
        r#"use accounts/entities { Member }

/// An organisation, which its owner runs and its viewer may look at,
/// kept two years from when it opened.
entity Organisation {
    id: Uuid
    name: Text
    opened_at: Instant
    owner_id: Member.id {
        on_delete: OnDelete.restricted
    }
    viewer_id: Member.id {
        on_delete: OnDelete.restricted
    }

    retention: {
        after: config.organisation_retention
        since: opened_at
    }

    policy: {
        create: [Access.system]
        read: [owner_id, viewer_id]
        update: [owner_id]
        delete: [owner_id]
    }
}
"#,
    ),
    (
        "domains/accounts/entities/team.jadpo",
        r#"use accounts/entities { Member, Organisation }

/// A team of an organisation, which goes when the organisation goes.
entity Team {
    id: Uuid
    name: Text
    organisation_id: Organisation.id {
        on_delete: OnDelete.cascade
    }
    lead_id: Member.id {
        on_delete: OnDelete.restricted
    }

    policy: {
        create: [Access.system]
        read: [lead_id]
        update: [lead_id]
        delete: [lead_id]
    }
}
"#,
    ),
    (
        "domains/accounts/failures/not_a_member.jadpo",
        r#"/// The caller isn't a member.
type NotAMember = Failure {
    kind: FailureKind.not_found
}
"#,
    ),
    (
        "domains/accounts/types/member_card.jadpo",
        r#"use accounts/entities { Member }

type MemberCard = Output {
    pick: [Member.id, Member.handle]
}
"#,
    ),
    (
        "domains/accounts/queries/me.jadpo",
        r#"use accounts/entities { Member }
use accounts/types { MemberCard }
use accounts/failures { NotAMember }

/// The signed-in member.
query me(user: Principal.user) fails NotAMember -> MemberCard {
    from: Member
    where: Member.id == user.id
    missing: NotAMember
}
"#,
    ),
    (
        "domains/accounts/actions/close_organisation.jadpo",
        r#"use accounts/entities { Organisation, OrganisationNotFound }

/// Closes an organisation, its teams going with it.
action close_organisation(organisation_id: Organisation.id) fails OrganisationNotFound -> Unit {
    attempt Organisation.delete(organisation_id)
}
"#,
    ),
    (
        "domains/accounts/routes/account.jadpo",
        r#"use accounts/entities { Organisation }
use accounts/types { MemberCard }
use accounts/queries { me }
use accounts/actions { close_organisation }

/// What a signed-in member reaches.
routes Account {
    prefix: /account
    GET / {
        output: MemberCard
        run: me(current_principal.user)
    }
    POST /organisations/{organisation_id: Organisation.id}/close {
        status: SuccessStatus.no_content
        run: close_organisation(organisation_id)
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/package.jadpo",
        r#"/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/provider.jadpo",
        r#"/// Google Calendar's API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://calendar.google.example"
        sandbox: "https://calendar.google.example"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.example/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.google.example/token"
        revoke: "https://oauth2.google.example/revoke"
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/resources/events.jadpo",
        r#"public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "calendar.events"
        source: PackageSource.written
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/types/new_event.jadpo",
        r#"/// An event to add.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/types/added_event.jadpo",
        r#"/// An event added.
public type AddedEvent = Object {
    id: Text
}
"#,
    ),
];

/// The project, in a folder of `name`'s own, migrated.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("grant-owners-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, source) in FILES {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, source).expect("source");
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
    ] {
        let output = super::http::jadpo(&root, args);
        assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    }
    root
}

/// Ann owns an organisation Bo may look at and Cy has nothing to do with,
/// and leads its one team, and the same of an organisation opened years
/// ago, which its retention has ended; each is signed in with an API
/// token.
fn people(url: &str) -> [String; 3] {
    let tokens = ["a1".repeat(32), "b2".repeat(32), "c3".repeat(32)];
    let session = |id: &str, member: &str, token: &str| {
        format!(
            "('{id}', '{member}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00')",
            jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{token}"))
        )
    };
    for sql in [
        format!(
            "INSERT INTO \"member\" (\"id\", \"handle\", \"active\") VALUES ('{ANN}', 'ann', true), ('{BO}', 'bo', true), ('{CY}', 'cy', true) RETURNING 1"
        ),
        format!(
            "INSERT INTO \"organisation\" (\"id\", \"name\", \"opened_at\", \"owner_id\", \"viewer_id\") VALUES ('{ORG}', 'Acme', TIMESTAMPTZ '2026-10-01 00:00:00+00', '{ANN}', '{BO}'), ('{OLD}', 'Old Acme', TIMESTAMPTZ '2020-01-01 00:00:00+00', '{ANN}', '{BO}') RETURNING 1"
        ),
        format!(
            "INSERT INTO \"team\" (\"id\", \"name\", \"organisation_id\", \"lead_id\") VALUES ('{TEAM}', 'Platform', '{ORG}', '{ANN}'), ('{OLD_TEAM}', 'Old platform', '{OLD}', '{ANN}') RETURNING 1"
        ),
        format!(
            "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES {}, {}, {} RETURNING 1",
            session("00000000-0000-4000-8000-00000000c0a1", ANN, &tokens[0]),
            session("00000000-0000-4000-8000-00000000c0b2", BO, &tokens[1]),
            session("00000000-0000-4000-8000-00000000c0c3", CY, &tokens[2]),
        ),
    ] {
        super::deployable::rows(url, &sql);
    }
    tokens
}

/// What one run serves: the host, its executor and a way to send it a
/// request.
struct Served<'a> {
    host: &'a Native,
    executor: &'a dyn Executor,
    runtime: &'a Runtime,
}

impl Served<'_> {
    fn send(&self, request: Request) -> Response {
        let app = self.executor.plan().app();
        let worker = Worker::default();
        self.runtime.block_on(serve_request(
            &app,
            self.executor,
            self.host,
            &worker,
            &request,
        ))
    }

    fn post(&self, path: &str, token: &str, body: Value) -> Response {
        self.send(Request {
            method: "POST".into(),
            path: path.into(),
            headers: vec![
                ("content-type".to_string(), "application/json".to_string()),
                (
                    "authorization".to_string(),
                    format!("Bearer jadpo_token_{token}"),
                ),
            ],
            body: body.to_string().into_bytes(),
            ..Request::default()
        })
    }

    /// `token`'s caller closes the organisation.
    fn close(&self, token: &str) -> Response {
        self.send(Request {
            method: "POST".into(),
            path: format!("/account/organisations/{ORG}/close"),
            headers: vec![(
                "authorization".to_string(),
                format!("Bearer jadpo_token_{token}"),
            )],
            ..Request::default()
        })
    }

    /// `GET /connections/<connection>/status?<query>`, as `token`'s caller
    /// or no one.
    fn status(&self, connection: &str, token: Option<&str>, query: &str) -> Response {
        let mut headers = Vec::new();
        if let Some(token) = token {
            headers.push((
                "authorization".to_string(),
                format!("Bearer jadpo_token_{token}"),
            ));
        }
        self.send(Request {
            method: "GET".into(),
            path: format!("/connections/{connection}/status"),
            query: Some(query.to_string()),
            headers,
            ..Request::default()
        })
    }

    /// `token`'s caller connects `owner` on `connection`: the start, the
    /// provider's consent, the callback and, since the start was made with
    /// an API token, the completion the same token posts.
    fn connect(&self, connection: &str, token: &str, owner: &str, code: &str) {
        let started = self.post(
            &format!("/connections/{connection}/start"),
            token,
            json!({ "owner": owner }),
        );
        assert_eq!(
            started.status,
            200,
            "{:?}",
            String::from_utf8_lossy(&started.body)
        );
        let answer: Value = serde_json::from_slice(&started.body).expect("JSON");
        let address = answer["address"].as_str().expect("an address");
        let (at, query) = address.split_once('?').expect("a query");
        assert_eq!(at, AUTHORIZE);
        let asked = form(query);
        self.host.provider.consent(code, &asked, true);
        let back = self.send(Request {
            method: "GET".into(),
            path: format!("/connections/{connection}/callback"),
            query: Some(format!("code={code}&state={}", asked["state"])),
            ..Request::default()
        });
        assert_eq!(back.status, 303, "{:?}", back.code);
        let location = header(&back, "location").join(",");
        let (_, completion) = location
            .split_once("?completion=")
            .unwrap_or_else(|| panic!("a completion code: {location}"));
        let completed = self.post(
            &format!("/connections/{connection}/complete"),
            token,
            json!({ "completion": completion }),
        );
        assert_eq!(completed.status, 204, "{:?}", completed.code);
    }
}

/// The program on its PostgreSQL database, interpreted or, with
/// `compiled_too`, compiled from the plan's canonical bytes, given to `run`.
fn serving(name: &str, compiled_too: bool, run: &dyn Fn(&Served<'_>, &str, &[String; 3])) {
    let root = project(name);
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("server");
    let url = server
        .create_database(&format!("grant_owners_{name}"))
        .expect("database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    let store = jadpo_host_native::postgres(&url).expect("store");
    let host = Native {
        inner: NativeHost::new().with_store("main", store),
        provider: Provider::default(),
        now: Cell::new(T0),
        logged: RefCell::default(),
    };
    let config = prepared
        .config(
            &variables(),
            jadpo_runtime::config::Mode::Environment,
            &|bytes| host.random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let made = compiled_too.then(|| compiled(&program, &config));
    let executor: &dyn Executor = match &made {
        Some(made) => made,
        None => &program,
    };
    let runtime = Runtime::new().expect("runtime");
    let tokens = people(&url);
    run(
        &Served {
            host: &host,
            executor,
            runtime: &runtime,
        },
        &url,
        &tokens,
    );
}

#[test]
fn an_owners_status_shows_connected_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    serving("status-interpreted", false, &shows_connected);
}

#[test]
fn an_owners_status_shows_connected_compiled() {
    if !jadpo_test::live() {
        return;
    }
    serving("status-compiled", true, &shows_connected);
}

/// The status read, before and after connecting, for each caller.
fn shows_connected(served: &Served<'_>, _url: &str, [ann, bo, cy]: &[String; 3]) {
    let answer = |response: &Response| -> Value {
        assert_eq!(
            response.status,
            200,
            "{:?} {}",
            response.code,
            String::from_utf8_lossy(&response.body)
        );
        serde_json::from_slice(&response.body).expect("JSON")
    };
    let owner = format!("owner={ORG}");

    // It needs a signed-in caller.
    let anonymous = served.status("calendar", None, &owner);
    assert_eq!(anonymous.status, 401, "{:?}", anonymous.code);

    // Not connected yet is an ordinary answer.
    let before = served.status("calendar", Some(ann), &owner);
    assert_eq!(header(&before, "cache-control"), ["no-store"]);
    assert_eq!(
        answer(&before),
        json!({ "connected": false, "scopes": [], "connected_at": null })
    );

    // Ann connects her organisation; the status shows it connected, with
    // the scopes granted and when, and nothing else.
    served.connect("calendar", ann, ORG, "c-1");
    let after = served.status("calendar", Some(ann), &owner);
    assert_eq!(
        answer(&after),
        json!({
            "connected": true,
            "scopes": ["calendar.events", "calendar.readonly"],
            "connected_at": "2026-10-19T09:00:00Z",
        })
    );
    // No token, or anything worked out from one, is in the answer.
    let text = format!("{after:?}{}", String::from_utf8_lossy(&after.body));
    for given in served.host.provider.given.borrow().iter() {
        assert!(!text.contains(given.as_str()), "{text}");
        let hex: String = given.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(!text.contains(&hex), "{text}");
    }
    assert!(!text.contains("expires"), "{text}");
    assert!(!text.contains("token"), "{text}");

    // Bo may read the organisation, so he sees its status, though he may
    // not connect or disconnect it.
    assert_eq!(
        answer(&served.status("calendar", Some(bo), &owner))["connected"],
        true
    );
    let not_his = served.post(
        "/connections/calendar/disconnect",
        bo,
        json!({ "owner": ORG }),
    );
    assert_eq!(
        (not_his.status, not_his.code.as_deref()),
        (403, Some("not_permitted"))
    );

    // Cy may not read it, so its status is refused him as an owner that
    // isn't there is.
    for (token, query) in [(cy, owner.clone()), (ann, format!("owner={NOBODY}"))] {
        let refused = served.status("calendar", Some(token), &query);
        assert_eq!(
            (refused.status, refused.code.as_deref()),
            (403, Some("not_permitted")),
            "{query}"
        );
        let body = String::from_utf8_lossy(&refused.body);
        assert!(!body.contains("calendar.events"), "{body}");
    }

    // The owner is the one thing it reads, from the query string.
    for query in [
        String::new(),
        "owner=not-an-id".to_string(),
        format!("owner={ORG}&return_to=https://elsewhere.example"),
        format!("owner={ORG}&owner={ORG}"),
    ] {
        let unread = served.status("calendar", Some(ann), &query);
        assert_eq!(unread.status, 400, "{query}: {:?}", unread.code);
    }

    // Each connection answers for its own grants alone: the team's
    // calendar isn't connected, and the organisation isn't its owner.
    assert_eq!(
        answer(&served.status("team_calendar", Some(ann), &format!("owner={TEAM}")))["connected"],
        false
    );

    // Disconnected, it shows so again.
    let gone = served.post(
        "/connections/calendar/disconnect",
        ann,
        json!({ "owner": ORG }),
    );
    assert_eq!(gone.status, 204);
    assert_eq!(
        answer(&served.status("calendar", Some(ann), &owner)),
        json!({ "connected": false, "scopes": [], "connected_at": null })
    );
}

/// Deleting an organisation deletes its grant, and its team's, which the
/// delete cascades to, in the delete's own statement, and so does the
/// retention that ends an old one; the tick then revokes each at the
/// provider. The delete is an action the app wrote, so it runs on the
/// interpreter; its statement, like the retention's, is the plan's, the
/// same compiled.
#[test]
fn deleting_an_organisation_deletes_and_revokes_its_grants() {
    if !jadpo_test::live() {
        return;
    }
    serving("deleted", false, &|served, url, [ann, bo, _cy]| {
        served.connect("calendar", ann, ORG, "c-org");
        served.connect("team_calendar", ann, TEAM, "c-team");
        served.connect("calendar", ann, OLD, "c-old");
        served.connect("team_calendar", ann, OLD_TEAM, "c-old-team");
        assert_eq!(super::deployable::count(url, "\"jadpo_grants\""), 4);

        // Bo may not delete it, so nothing goes.
        let refused = served.close(bo);
        assert_ne!(refused.status, 204, "{:?}", refused.code);
        assert_eq!(super::deployable::count(url, "\"jadpo_grants\""), 4);
        assert_eq!(
            super::deployable::count(url, "\"jadpo_grant_revocations\""),
            0
        );

        // Ann closes it: the organisation, its team and both grants go in
        // one statement, each grant kept sealed only to be revoked.
        let closed = served.close(ann);
        assert_eq!(
            closed.status,
            204,
            "{:?} {}",
            closed.code,
            String::from_utf8_lossy(&closed.body)
        );
        assert_eq!(super::deployable::count(url, "\"organisation\""), 1);
        assert_eq!(super::deployable::count(url, "\"team\""), 1);
        let left = || {
            super::deployable::rows(
                url,
                "SELECT \"connection\", \"owner\"::text FROM \"jadpo_grants\" ORDER BY \"connection\"",
            )
        };
        assert_eq!(
            left(),
            [
                ["calendar".to_string(), OLD.to_string()],
                ["team_calendar".to_string(), OLD_TEAM.to_string()]
            ]
        );
        let queued = || {
            super::deployable::rows(
                url,
                "SELECT \"connection\", \"owner\"::text FROM \"jadpo_grant_revocations\" ORDER BY \"connection\", \"owner\"",
            )
        };
        assert_eq!(
            queued(),
            [
                ["calendar".to_string(), ORG.to_string()],
                ["team_calendar".to_string(), TEAM.to_string()]
            ]
        );

        // The old organisation's retention has ended: its purge deletes it,
        // its team and both their grants the same way.
        let started = served.executor.started().expect("started");
        let plans = served.executor.plan().purges_of("Organisation", &started);
        let purged = served
            .runtime
            .block_on(jadpo_runtime::purge_all(
                served.host,
                &plans,
                served.host.now.get(),
                jadpo_runtime::PURGE_BATCHES,
            ))
            .expect("purged");
        assert_eq!(purged.removed(), 1);
        assert_eq!(super::deployable::count(url, "\"organisation\""), 0);
        assert_eq!(super::deployable::count(url, "\"team\""), 0);
        assert!(left().is_empty());
        assert_eq!(
            queued(),
            [
                ["calendar".to_string(), ORG.to_string()],
                ["calendar".to_string(), OLD.to_string()],
                ["team_calendar".to_string(), TEAM.to_string()],
                ["team_calendar".to_string(), OLD_TEAM.to_string()]
            ]
        );
        // Nothing is revoked until it has committed; the tick revokes each,
        // the first time the provider can't take them and then again.
        assert!(served.host.provider.revoked.borrow().is_empty());
        served.host.provider.revoke_status.set(Some(503));
        let program = served.executor;
        let refused = served.runtime.block_on(jadpo_runtime::schedules::tick(
            program,
            served.host,
            served.host.now.get(),
        ));
        assert_eq!(
            refused.revoked.map(|revoked| revoked.waiting),
            Some(4),
            "{:?}",
            refused.problems
        );
        assert_eq!(
            super::deployable::count(url, "\"jadpo_grant_revocations\""),
            4
        );
        served.host.provider.revoke_status.set(None);
        served
            .host
            .now
            .set(served.host.now.get() + 10 * super::oauth_grants::MINUTE);
        let ticked = served.runtime.block_on(jadpo_runtime::schedules::tick(
            program,
            served.host,
            served.host.now.get(),
        ));
        assert_eq!(
            ticked.revoked.map(|revoked| revoked.revoked),
            Some(4),
            "{:?}",
            ticked.problems
        );
        assert_eq!(
            super::deployable::count(url, "\"jadpo_grant_revocations\""),
            0
        );
        let mut revoked = served.host.provider.revoked.borrow().clone();
        revoked.sort();
        assert_eq!(
            revoked,
            [
                ("1//refresh-0".to_string(), "refresh_token".to_string()),
                ("1//refresh-2".to_string(), "refresh_token".to_string()),
                ("1//refresh-4".to_string(), "refresh_token".to_string()),
                ("1//refresh-6".to_string(), "refresh_token".to_string())
            ]
        );
        // Nothing but the provider's token and revocation addresses was
        // reached.
        assert!(
            served
                .host
                .provider
                .reached
                .borrow()
                .iter()
                .all(|at| [TOKEN, REVOKE].contains(&at.as_str())),
            "{:?}",
            served.host.provider.reached.borrow()
        );
    });
}
