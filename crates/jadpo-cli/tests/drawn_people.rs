//! Who reads what on a journey's page (area 22, "Who sees what"; chunk
//! PG6), as a server draws it from live PostgreSQL: one claim, opened by
//! whoever sent it, their manager, finance and a stranger. Each reads the
//! words meant for them, whoever's turn it is reads that, and nobody opens
//! a page its route wouldn't answer or `only:` keeps from them.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips it.

use std::path::Path;

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::Database;
use jadpo_runtime::http::{Request, Response, Worker, serve_request};

use crate::claims_app::{ENGLISH, FILES, JOURNEY};
use crate::support::cli::Jadpo;

const SIGN_UP: &str = r"use claims/entities { Person }
use claims/failures { HandleTaken }

type SignUp = Input {
    handle: Person.handle
}

type SignedUp = Output {
    id: Person.id
    token: ApiToken
}

/// Registers someone who works here.
action sign_up(input: SignUp) fails HandleTaken -> SignedUp {
    var person: Person = attempt Person.create {
        set: {
            handle: input.handle
        }
        conflict: {
            Person.handle: HandleTaken
        }
    }
    return SignedUp {
        id: person.id
        token: sessions.issue_token(person.id)
    }
}
";

const SIGN_UP_ROUTE: &str = r"use claims/actions { SignUp, SignedUp, sign_up }

/// Joining.
routes ApiPeople {
    prefix: /api/people

    /// Signs up.
    POST / {
        authentication: RouteAuthentication.none
        input: SignUp
        output: SignedUp
        run: sign_up(input)
    }
}
";

const SEND: &str = r"use claims/entities { Claim, PersonNotFound }
use claims/failures { OwnManager }
use claims/types { ClaimSent, SendClaimInput }

/// Someone asks for their money back.
action send_claim(caller: Principal.user, input: SendClaimInput) fails OwnManager, PersonNotFound -> ClaimSent {
    if (input.manager_id == caller.id) {
        reject OwnManager
    }
    var claim: Claim = attempt Claim.create {
        set: {
            claimant_id: caller.id
            manager_id: input.manager_id
            urgent: input.urgent
        }
    }
    return ClaimSent {
        id: claim.id
    }
}
";

const SEND_ROUTE: &str = r"use claims/actions { send_claim }
use claims/queries { list_people }
use claims/types { ClaimSent, PersonView, SendClaimInput }

/// Sending a claim.
routes ApiNewClaims {
    prefix: /api/new-claims

    /// Who can approve one.
    GET /managers {
        output: List<PersonView>
        run: list_people()
    }

    /// Sends one.
    POST / {
        input: SendClaimInput
        output: ClaimSent
        run: send_claim(current_principal.user, input)
    }
}
";

const FORM: &str = r"    form: {
        on_submit: POST /api/new-claims
        steps: {
            who: {
                fields: {
                    manager_id: {
                        from: GET /api/new-claims/managers
                        name: PersonView.handle
                    }
                }
            }
            when: {
                fields: [urgent]
            }
        }
        if_refused: {
            OwnManager: {
                back_to: manager_id
            }
            PersonNotFound: {
                back_to: manager_id
            }
        }
    }

    stages: Claim.stage {
";

const FORM_WORDS: &str = r#"        form: {
            steps: {
                who: "Who approves it?" {
                    fields: {
                        manager_id: "Manager" {
                            none: "There is nobody to ask."
                        }
                    }
                }
                when: "How soon?" {
                    fields: {
                        urgent: "Is it urgent?"
                    }
                }
            }
            check: "Check your claim" {
                send: "Send it"
            }
        }
        stages: {
"#;

const CLAIM: &str = "00000000-0000-4000-8000-0000000000c1";
/// The page of [`CLAIM`].
pub(crate) const PAGE: &str = "/claims/00000000-0000-4000-8000-0000000000c1";

/// The claims with people who sign up, and `changes` made: a file, what it
/// holds once, and what that becomes.
pub(crate) fn files(changes: &[(&str, &str, &str)]) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    files.extend([
        ("domains/claims/actions/sign_up.jadpo", SIGN_UP.to_string()),
        (
            "domains/claims/routes/api_people.jadpo",
            SIGN_UP_ROUTE.to_string(),
        ),
        (
            "domains/claims/failures/handle_taken.jadpo",
            "/// Someone has that name.\ntype HandleTaken = Failure {\n    kind: FailureKind.conflict\n}\n".to_string(),
        ),
        (
            "domains/claims/types/send_claim_input.jadpo",
            "use claims/entities { Person }\n\n/// What someone sends to claim.\ntype SendClaimInput = Input {\n    manager_id: Person.id\n    urgent: Bool\n}\n".to_string(),
        ),
        (
            "domains/claims/types/person_view.jadpo",
            "use claims/entities { Person }\n\n/// Someone to choose.\ntype PersonView = Output {\n    id: Person.id\n    handle: Text\n}\n".to_string(),
        ),
        (
            "domains/claims/types/claim_sent.jadpo",
            "use claims/entities { Claim }\n\n/// The claim that was sent.\ntype ClaimSent = Output {\n    id: Claim.id\n}\n".to_string(),
        ),
        (
            "domains/claims/queries/list_people.jadpo",
            "use claims/entities { Person }\nuse claims/types { PersonView }\n\n/// Everyone who works here.\nquery list_people() -> List<PersonView> {\n    from: Person\n    order: [Person.handle asc]\n    limit: 50\n}\n".to_string(),
        ),
        ("domains/claims/actions/send_claim.jadpo", SEND.to_string()),
        (
            "domains/claims/routes/api_new_claims.jadpo",
            SEND_ROUTE.to_string(),
        ),
        (
            "domains/claims/failures/own_manager.jadpo",
            "/// Nobody approves their own claim.\ntype OwnManager = Failure {\n    kind: FailureKind.rejected\n}\n".to_string(),
        ),
    ]);
    let joining = [
        (JOURNEY, "    stages: Claim.stage {\n", FORM),
        (
            JOURNEY,
            "use claims/types { FinanceRole }",
            "use claims/types { FinanceRole, PersonView }",
        ),
        (
            "domains/claims/entities/claim.jadpo",
            "    stage: ClaimStage\n\n    lifecycle",
            "    urgent: Bool?\n    stage: ClaimStage\n\n    lifecycle",
        ),
        (ENGLISH, "        stages: {\n", FORM_WORDS),
        (
            "authentication.jadpo",
            "authentication {\n",
            "authentication {\n    api_token: {}\n",
        ),
        (
            "domains/claims/entities/person.jadpo",
            "create: [Access.system]",
            "create: [Access.public]",
        ),
        (
            ENGLISH,
            "    claim_not_found:",
            "    handle_taken: \"Someone has that name.\"\n    own_manager: \"Someone else has to approve it.\"\n    person_not_found: \"They have left.\"\n    claim_not_found:",
        ),
    ];
    for (path, from, to) in joining.iter().chain(changes) {
        let (_, text) = files
            .iter_mut()
            .find(|(held, _)| held == path)
            .expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
    }
    files
}

/// The claims as one deployable built for `target` serves them, its
/// database's address a setting.
pub(crate) fn deployed_files(target: &str) -> Vec<(&'static str, String)> {
    let limits = match target {
        "wasm" => {
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n"
        }
        _ => "",
    };
    let counted = match target {
        "wasm" => "    rate_limits: {\n        store: limits\n    }\n",
        _ => "",
    };
    let application = format!(
        "application {{\n    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n    }}\n{counted}    deployables: {{\n        claims: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n"
    );
    let mut files = files(&[("app.jadpo", "application {\n", &application)]);
    files.push((
        "config.jadpo",
        "config {\n    database_url: PostgresUrl\n}\n".to_string(),
    ));
    files
}

/// Sends a request, by its method, path, headers and body, and gives the
/// status and the body.
pub(crate) type Send<'a> = &'a dyn Fn(&str, &str, &[(&str, &str)], &str) -> (u16, String);

/// Signs `handle` up: their id and token.
pub(crate) fn person(send: Send<'_>, handle: &str) -> (String, String) {
    let (status, text) = send(
        "POST",
        "/api/people",
        &[],
        &format!(r#"{{"handle":"{handle}@claims.example"}}"#),
    );
    assert_eq!(status, 200, "{text}");
    let json: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let field = |name: &str| json[name].as_str().expect("text").to_string();
    (field("id"), field("token"))
}

/// The status and the heading of the claim's page, for whoever holds
/// `token`.
fn opened(send: Send<'_>, token: Option<&str>) -> (u16, String) {
    let bearer = token.map(|token| format!("Bearer {token}"));
    let headers: Vec<(&str, &str)> = bearer
        .iter()
        .map(|bearer| ("authorization", bearer.as_str()))
        .collect();
    let (status, html) = send("GET", &format!("/claims/{CLAIM}"), &headers, "");
    (status, heading(&html).to_string())
}

struct Served {
    runtime: Runtime,
    program: Program,
    host: NativeHost,
    store: std::rc::Rc<dyn Database>,
    worker: Worker,
}

impl Served {
    /// The claims with `changes` made, served from a database of `name`.
    fn new(name: &str, changes: &[(&str, &str, &str)]) -> Served {
        Served::of(name, files(changes))
    }

    /// `files`, served from a database of `name`.
    fn of(name: &str, files: Vec<(&str, String)>) -> Served {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            std::fs::write(path, text).expect("write");
        }
        for args in [
            &["migrate", "new", "initial"][..],
            &["records", "update"],
            &["check"],
        ] {
            Jadpo::default().dated().succeeds(&root, args);
        }
        let loaded = jadpo_db::load(&root);
        let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
        let steps = jadpo_check::data::migrations::store_steps(
            jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
        );
        let server = jadpo_test::database::server().expect("a PostgreSQL server");
        let url = server.create_database(name).expect("a database");
        let store = jadpo_host_native::postgres(&url).expect("a store");
        let runtime = Runtime::new().expect("a runtime");
        runtime
            .block_on(jadpo_runtime::migrate(
                &store,
                steps.get("main").expect("main's migrations"),
            ))
            .expect("migrates");
        let direct = jadpo_host_native::postgres(&url).expect("a store");
        Served {
            runtime,
            program: Program::new(prepared),
            host: NativeHost::new().with_store("main", store),
            store: std::rc::Rc::new(direct),
            worker: Worker::default(),
        }
    }

    fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String) {
        let answer = self.answer(method, path, headers, body);
        (answer.status, String::from_utf8(answer.body).expect("text"))
    }

    fn answer(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Response {
        let mut sent = vec![("host".to_string(), "claims.test".to_string())];
        if !headers.iter().any(|(name, _)| *name == "content-type") {
            sent.push(("content-type".to_string(), "application/json".to_string()));
        }
        sent.extend(
            headers
                .iter()
                .map(|(name, value)| ((*name).to_string(), (*value).to_string())),
        );
        let request = Request {
            method: method.into(),
            path: path.into(),
            headers: sent,
            body: body.as_bytes().to_vec(),
            address: Some("10.0.0.1".into()),
            ..Request::default()
        };
        let ask = |request: &Request| {
            self.runtime.block_on(serve_request(
                &self.program.app(),
                &self.program,
                &self.host,
                &self.worker,
                request,
            ))
        };
        let answered = ask(&request);
        crate::page_quality::answered(request, &answered.body, ask);
        answered
    }

    fn sql(&self, sql: &str) {
        self.runtime.block_on(async {
            let mut transaction = self.store.begin().await.expect("a transaction");
            transaction.batch(sql).await.expect(sql);
            transaction.commit().await.expect("commits");
        });
    }
}

#[test]
fn each_person_reads_the_words_meant_for_them() {
    if !jadpo_test::live() {
        return;
    }
    let served = Served::new("drawn_people", &[]);
    reads_as_on_every_host(
        "http://claims.test",
        &|method, path, headers, body| served.send(method, path, headers, body),
        &|sql| served.sql(sql),
    );
    crate::page_quality::hold();
}

/// One claim opened by whoever sent it, their manager, finance, a stranger
/// and nobody signed in, before and after it is approved. `sql` changes the
/// host's own database, and a page of its is from `origin`. Then its
/// buttons are pressed, as a browser with no script presses them.
pub(crate) fn reads_as_on_every_host(origin: &str, send: Send<'_>, sql: &dyn Fn(&str)) {
    let (ann, ann_token) = person(send, "ann");
    let (bo, bo_token) = person(send, "bo");
    let (cy, cy_token) = person(send, "cy");
    let (_, dee_token) = person(send, "dee");
    sql(&format!(
        "INSERT INTO finance_member (id, person_id, role) VALUES (gen_random_uuid(), '{cy}', 'payer');
         INSERT INTO claim (id, claimant_id, manager_id, stage) VALUES ('{CLAIM}', '{ann}', '{bo}', 'submitted');"
    ));
    let ok = |heading: &str| (200, heading.to_string());

    // Submitted: it waits for the manager.
    assert_eq!(
        opened(send, Some(&ann_token)),
        ok("Waiting for your manager")
    );
    assert_eq!(opened(send, Some(&bo_token)), ok("Can you approve this?"));
    assert_eq!(opened(send, Some(&cy_token)), ok("Waiting for a manager"));
    // Policy keeps the claim from a stranger, and the page with it.
    assert_eq!(opened(send, Some(&dee_token)).0, 404);
    assert_eq!(opened(send, None).0, 401);

    // Approved: now it waits for finance.
    sql("UPDATE claim SET stage = 'approved'");
    assert_eq!(opened(send, Some(&ann_token)), ok("Approved"));
    assert_eq!(
        opened(send, Some(&bo_token)),
        ok("Finance will pay this next")
    );
    assert_eq!(opened(send, Some(&cy_token)), ok("Ready to pay"));

    // Whoever's turn it is reads that, whoever else they are.
    sql(&format!("UPDATE claim SET claimant_id = '{cy}'"));
    assert_eq!(opened(send, Some(&cy_token)), ok("Ready to pay"));

    sql(&format!(
        "UPDATE claim SET stage = 'submitted', claimant_id = '{ann}'"
    ));
    let drawn = |token: &str| page(send, &[("authorization", &format!("Bearer {token}"))]);
    let press = |token: &str, origin: &str, body: &str| {
        pressed(
            send,
            origin,
            &[("authorization", &format!("Bearer {token}"))],
            body,
        )
    };
    // Each is offered what they may do, and no more.
    let (ann_page, bo_page) = (drawn(&ann_token), drawn(&bo_token));
    assert_eq!(buttons(&ann_page), ["submitted.withdraw"], "{ann_page}");
    assert_eq!(buttons(&bo_page), ["submitted.approve"], "{bo_page}");
    assert!(buttons(&drawn(&cy_token)).is_empty());
    assert!(ann_page.contains(">Take it back</button>"), "{ann_page}");

    // Another site's page can't press it, nor can one that doesn't say
    // where it is from, and nobody presses what isn't theirs.
    let approve = sent(&bo_page, "submitted.approve");
    for elsewhere in ["http://elsewhere.test", "null", ""] {
        let (status, html) = press(&bo_token, elsewhere, &approve);
        assert_eq!(status, 403, "{elsewhere}: {html}");
        assert!(html.contains("role=\"alert\""), "{html}");
    }
    let (status, html) = press(&ann_token, origin, &approve);
    assert_eq!(status, 404, "{html}");
    assert_eq!(heading(&html), "Waiting for your manager");
    let (status, _) = press(&bo_token, origin, "_press=submitted.nothing");
    assert_eq!(status, 400);
    assert_eq!(opened(send, Some(&bo_token)), ok("Can you approve this?"));

    // Pressed twice is pressed once, and both open the page afresh.
    assert_eq!(press(&bo_token, origin, &approve).0, 303);
    assert_eq!(press(&bo_token, origin, &approve).0, 303);
    assert_eq!(
        opened(send, Some(&bo_token)),
        ok("Finance will pay this next")
    );
    // Ann's page still offered to take it back: the page says why that is
    // too late, and shows where the claim is now.
    let (status, html) = press(&ann_token, origin, &sent(&ann_page, "submitted.withdraw"));
    assert_eq!(status, 409, "{html}");
    assert_eq!(heading(&html), "Approved");
    assert!(
        html.contains("Someone has already dealt with this claim."),
        "{html}"
    );

    let pay = sent(&drawn(&cy_token), "approved.pay");
    assert_eq!(press(&cy_token, origin, &pay).0, 303);
    assert_eq!(opened(send, Some(&ann_token)), ok("Paid"));

    // Nobody fills in a form to be told at its end to sign in.
    assert_eq!(send("GET", "/claims", &[], "").0, 401);
    let signed = [("authorization", format!("Bearer {ann_token}"))];
    let signed = signed
        .each_ref()
        .map(|(name, value)| (*name, value.as_str()));
    sends_a_claim(origin, send, &signed, (&ann, &bo));
    let (status, _) = send("GET", "/claims", &signed, "");
    assert_eq!(status, 200);
}

/// Sends a claim by its form as whoever sends `signed`, `me`, does: first
/// naming themselves, which is refused beside that answer, then `manager`.
pub(crate) fn sends_a_claim(
    origin: &str,
    send: Send<'_>,
    signed: &[(&str, &str)],
    (me, manager): (&str, &str),
) {
    let post = |html: &str, step: &str, fields: &str| {
        let mut body = format!("_step={step}&{fields}");
        for name in ["_key", "_csrf", "_checked"] {
            for value in values(html, name) {
                body.push_str(&format!("&{name}={value}"));
            }
        }
        let mut headers = vec![
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
        ];
        headers.extend(signed);
        send("POST", "/claims", &headers, &body)
    };
    let (status, html) = send("GET", "/claims", signed, "");
    assert_eq!(
        (status, heading(&html)),
        (200, "Who approves it?"),
        "{html}"
    );
    assert!(html.contains(">bo@claims.example</label>"), "{html}");
    let (status, html) = post(&html, "who", "_go=next");
    assert_eq!(status, 422, "{html}");
    assert!(html.contains("Choose one of these."), "{html}");
    let mine = format!("manager_id={me}&_go=next");
    let (status, html) = post(&html, "who", &mine);
    assert_eq!((status, heading(&html)), (200, "How soon?"), "{html}");
    let mine = format!("manager_id={me}&urgent=yes");
    let (status, html) = post(&html, "when", &format!("{mine}&_go=next"));
    assert_eq!(
        (status, heading(&html)),
        (200, "Check your claim"),
        "{html}"
    );
    let (status, html) = post(&html, "_check", &format!("{mine}&_go=send"));
    assert_eq!(
        (status, heading(&html)),
        (422, "Who approves it?"),
        "{html}"
    );
    assert!(
        html.contains("id=\"manager_id-wrong\">Someone else has to approve it.</p>"),
        "{html}"
    );
    let theirs = format!("manager_id={manager}&urgent=yes");
    let (status, html) = post(&html, "who", &format!("{theirs}&_go=next"));
    assert_eq!(
        (status, heading(&html)),
        (200, "Check your claim"),
        "{html}"
    );
    // Sent twice is sent once.
    let first = post(&html, "_check", &format!("{theirs}&_go=send"));
    assert_eq!(first.0, 303, "{}", first.1);
    assert_eq!(post(&html, "_check", &format!("{theirs}&_go=send")).0, 303);
    let (status, sent) = send("GET", "/claims", signed, "");
    assert_eq!(status, 200, "{sent}");
}

/// The claim's page as whoever sends `headers` is shown it.
fn page(send: Send<'_>, headers: &[(&str, &str)]) -> String {
    let (status, html) = send("GET", &format!("/claims/{CLAIM}"), headers, "");
    assert_eq!(status, 200, "{html}");
    html
}

pub(crate) fn heading(html: &str) -> &str {
    html.split_once("<h1>")
        .and_then(|(_, rest)| rest.split_once("</h1>"))
        .map_or_else(|| panic!("no heading: {html}"), |(heading, _)| heading)
}

/// What each `name` in `html` is worth, in order.
pub(crate) fn values<'h>(html: &'h str, name: &str) -> Vec<&'h str> {
    html.split(&format!("name=\"{name}\" value=\""))
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

fn buttons(html: &str) -> Vec<&str> {
    values(html, "_press")
}

/// What a browser sends for the button `press` of `html`: its form's
/// hidden fields, then the button.
pub(crate) fn sent(html: &str, press: &str) -> String {
    let form = html
        .split("<form ")
        .find(|form| buttons(form) == [press])
        .unwrap_or_else(|| panic!("no `{press}`: {html}"));
    let mut body = String::new();
    for name in ["_key", "_csrf"] {
        for value in values(form, name) {
            body.push_str(&format!("{name}={value}&"));
        }
    }
    assert!(body.starts_with("_key="), "{form}");
    format!("{body}_press={press}")
}

/// Posts a form to the claim's page from a page of `origin`, or one that
/// doesn't say when it is empty.
fn pressed(send: Send<'_>, origin: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let mut all = vec![("content-type", "application/x-www-form-urlencoded")];
    if !origin.is_empty() {
        all.push(("origin", origin));
    }
    all.extend(headers);
    send("POST", &format!("/claims/{CLAIM}"), &all, body)
}

/// A browser's session presses a button too: the page carries the
/// session's CSRF token, and a form without it changes nothing.
#[test]
fn a_browser_s_session_presses_a_button() {
    if !jadpo_test::live() {
        return;
    }
    let served = Served::new(
        "drawn_session",
        &[(
            "domains/claims/actions/sign_up.jadpo",
            "    return SignedUp {\n",
            "    sessions.start(person.id)\n    return SignedUp {\n",
        )],
    );
    let origin = "http://claims.test";
    let send: Send<'_> = &|method, path, headers, body| served.send(method, path, headers, body);
    let (ann, _) = person(send, "ann");
    let joined = served.answer(
        "POST",
        "/api/people",
        &[],
        r#"{"handle":"bo@claims.example"}"#,
    );
    let bo: serde_json::Value = serde_json::from_slice(&joined.body).expect("JSON");
    let cookies: Vec<&str> = joined
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, value)| value.split(';').next())
        .collect();
    let cookies = cookies.join("; ");
    served.sql(&format!(
        "INSERT INTO claim (id, claimant_id, manager_id, stage) VALUES ('{CLAIM}', '{ann}', '{}', 'submitted')",
        bo["id"].as_str().expect("an id")
    ));
    let signed = [("cookie", cookies.as_str())];
    let html = page(send, &signed);
    let approve = sent(&html, "submitted.approve");
    let (key, token) = approve.split_once("&_csrf=").expect("the token");
    let (_, press) = token.split_once('&').expect("the button");
    let (status, html) = pressed(send, origin, &signed, &format!("{key}&{press}"));
    assert_eq!(status, 403, "{html}");
    assert_eq!(heading(&html), "Can you approve this?");

    let path = format!("/claims/{CLAIM}");
    let done = served.answer(
        "POST",
        &path,
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
            signed[0],
        ],
        &approve,
    );
    assert_eq!(done.status, 303);
    assert!(
        done.headers.contains(&("location".to_string(), path)),
        "{:?}",
        done.headers
    );
    assert_eq!(heading(&page(send, &signed)), "Finance will pay this next");
    let bo = bo["id"].as_str().expect("an id");
    sends_a_claim(origin, send, &signed, (bo, &ann));
    served.sql(&format!(
        "DO $$ BEGIN ASSERT (SELECT count(*) FROM claim WHERE claimant_id = '{bo}' AND urgent) = 1; END $$"
    ));
    crate::page_quality::hold();
}

/// A component's call is the browser's session's, as a press is: signed
/// out, without the session's CSRF token or over the route's limit, it is
/// refused as the route refuses it, and nothing is approved.
#[test]
fn a_browser_s_session_makes_a_component_s_call() {
    if !jadpo_test::live() {
        return;
    }
    let mut files = files(&[
        (
            "domains/claims/actions/sign_up.jadpo",
            "    return SignedUp {\n",
            "    sessions.start(person.id)\n    return SignedUp {\n",
        ),
        (
            "domains/claims/routes/api_claims.jadpo",
            "    POST /{claim_id: Claim.id}/approve {\n",
            "    POST /{claim_id: Claim.id}/approve {\n        rate_limit: {\n            requests: 8\n            within: 1h\n            by: RateLimitKey.ip\n        }\n",
        ),
        (
            ENGLISH,
            "translations {\n",
            "translations {\n    decide_claim: \"A claim\"\n    decision: {\n        approve: \"Approve\"\n    }\n",
        ),
    ]);
    files.extend([
        (
            "domains/claims/components/decision.jadpo",
            "use claims/types { ClaimView }\n\n/// One decision.\ncomponent Decision {\n    takes: ClaimView\n    calls: {\n        approve: [claim_id]\n    }\n}\n".to_string(),
        ),
        (
            "domains/claims/components/decision.html",
            "<button type=\"button\">{{ words.approve }}</button>\n".to_string(),
        ),
        (
            "domains/claims/components/decision.js",
            "function start(el, { call }) {\n  const claim_id = document.title;\n  el.addEventListener('click', () => call.approve({ claim_id }));\n}\n".to_string(),
        ),
        (
            "domains/claims/pages/decide_claim.jadpo",
            "use claims/components { Decision }\n\n/// One claim, to decide.\npage DecideClaim {\n    path: /decide/{claim_id}\n    load: GET /api/claims/{claim_id}\n    component: Decision {\n        calls: {\n            approve: POST /api/claims/{claim_id}/approve\n        }\n    }\n}\n".to_string(),
        ),
    ]);
    let served = Served::of("drawn_call", files);
    let send: Send<'_> = &|method, path, headers, body| served.send(method, path, headers, body);
    let (ann, _) = person(send, "ann");
    let joined = served.answer(
        "POST",
        "/api/people",
        &[],
        r#"{"handle":"bo@claims.example"}"#,
    );
    let bo: serde_json::Value = serde_json::from_slice(&joined.body).expect("JSON");
    let cookies: Vec<&str> = joined
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, value)| value.split(';').next())
        .collect();
    let cookies = cookies.join("; ");
    served.sql(&format!(
        "INSERT INTO claim (id, claimant_id, manager_id, stage) VALUES ('{CLAIM}', '{ann}', '{}', 'submitted')",
        bo["id"].as_str().expect("an id")
    ));
    let path = format!("/decide/{CLAIM}");
    let signed = ("cookie", cookies.as_str());
    let (status, html) = send("GET", &path, &[signed], "");
    assert_eq!(status, 200, "{html}");
    let (_, token) = html
        .split_once("&quot;csrf&quot;:&quot;")
        .expect("the token");
    let (token, _) = token.split_once("&quot;").expect("its end");

    let call = |cookie: Option<(&'static str, &str)>, body: &str| {
        let mut headers = vec![
            ("content-type", "application/x-www-form-urlencoded"),
            ("accept", "application/json"),
            ("origin", "http://claims.test"),
        ];
        headers.extend(cookie);
        served.answer("POST", &path, &headers, body)
    };
    let body = format!("_call=approve&_sent=%7B%22claim_id%22%3A%22{CLAIM}%22%7D");
    let code = |answer: &Response| {
        let json: serde_json::Value = serde_json::from_slice(&answer.body).expect("JSON");
        json["error"]["code"].as_str().expect("a code").to_string()
    };
    let approved = |many: u8| {
        served.sql(&format!(
            "DO $$ BEGIN ASSERT (SELECT count(*) FROM claim WHERE stage = 'approved') = {many}; END $$"
        ));
    };

    assert_eq!(call(None, &body).status, 401);
    assert_eq!(call(Some(signed), &body).status, 403);
    assert_eq!(call(Some(signed), &format!("{body}&_csrf=x")).status, 403);
    approved(0);
    let whole = format!("{body}&_csrf={token}");
    assert_eq!(call(Some(signed), &whole).status, 204);
    approved(1);
    // The route's own refusal, and in the end its limit.
    let again = call(Some(signed), &whole);
    assert_eq!(
        (again.status, code(&again).as_str()),
        (409, "claim_moved_on")
    );
    let over = (0..8)
        .map(|_| call(Some(signed), &whole))
        .find(|answer| answer.status == 429)
        .expect("the limit");
    assert_eq!(code(&over), "rate_limited");
    assert!(
        over.headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("retry-after")),
        "{:?}",
        over.headers
    );
    crate::page_quality::hold();
}

/// Anyone signed in opens this page, so policy for the button's route says
/// whose it is.
#[test]
fn a_page_anyone_opens_offers_a_button_to_whom_it_is_for() {
    if !jadpo_test::live() {
        return;
    }
    let served = Served::new(
        "drawn_open",
        &[(
            "domains/claims/entities/claim.jadpo",
            "read: [claimant_id, manager_id, FinanceRole.payer]",
            "read: [Access.authenticated, claimant_id, manager_id, FinanceRole.payer]",
        )],
    );
    let send: Send<'_> = &|method, path, headers, body| served.send(method, path, headers, body);
    let (ann, ann_token) = person(send, "ann");
    let (bo, bo_token) = person(send, "bo");
    let (_, dee_token) = person(send, "dee");
    served.sql(&format!(
        "INSERT INTO claim (id, claimant_id, manager_id, stage) VALUES ('{CLAIM}', '{ann}', '{bo}', 'submitted')"
    ));
    let offered = |token: &str| {
        let html = page(send, &[("authorization", &format!("Bearer {token}"))]);
        buttons(&html).join(" ")
    };
    assert_eq!(offered(&ann_token), "submitted.withdraw");
    assert_eq!(offered(&bo_token), "submitted.approve");
    assert_eq!(offered(&dee_token), "");
    crate::page_quality::hold();
}

#[test]
fn only_keeps_a_page_to_the_people_it_names() {
    if !jadpo_test::live() {
        return;
    }
    // Everyone signed in may read a claim here, so no grant names finance.
    let served = Served::new(
        "drawn_only",
        &[
            // Finance sends no claims, so a page of theirs has no form.
            (JOURNEY, FORM, "    stages: Claim.stage {\n"),
            (JOURNEY, "FinanceRole, PersonView }", "FinanceRole }"),
            (ENGLISH, FORM_WORDS, "        stages: {\n"),
            (
                "domains/claims/entities/claim.jadpo",
                "read: [claimant_id, manager_id, FinanceRole.payer]",
                "read: [Access.authenticated]",
            ),
            (
                "domains/claims/entities/claim.jadpo",
                "use claims/types { ClaimStage, FinanceRole }",
                "use claims/types { ClaimStage }",
            ),
            (
                JOURNEY,
                "    made_for: Claim.claimant_id\n",
                "    only: [FinanceRole.payer]\n",
            ),
            (JOURNEY, "Claim.manager_id: 2d", "manager: 2d"),
            (
                JOURNEY,
                "            actions: {\n                approve: {\n                    on_press: POST /api/claims/{claim_id}/approve\n                }\n                withdraw: {\n                    on_press: POST /api/claims/{claim_id}/withdraw\n                    button: Button.secondary\n                }\n            }\n",
                "",
            ),
            (
                ENGLISH,
                "                seen_by: {\n                    manager_id: \"Can you approve this?\"\n                    others: \"Waiting for a manager\"\n                }\n",
                "",
            ),
            (
                ENGLISH,
                "                actions: {\n                    approve: \"Approve\"\n                    withdraw: \"Take it back\"\n                }\n",
                "",
            ),
            (
                ENGLISH,
                "                seen_by: {\n                    payer: \"Ready to pay\"\n                    others: \"Finance will pay this next\"\n                }\n",
                "",
            ),
            (
                ENGLISH,
                " {\n                seen_by: {\n                    others: \"This claim is finished\"\n                }\n            }",
                "",
            ),
            (
                ENGLISH,
                " {\n                seen_by: {\n                    others: \"Whoever sent it changed their mind\"\n                }\n            }",
                "",
            ),
        ],
    );
    let send: Send<'_> = &|method, path, headers, body| served.send(method, path, headers, body);
    let (ann, ann_token) = person(send, "ann");
    let (cy, cy_token) = person(send, "cy");
    served.sql(&format!(
        "INSERT INTO finance_member (id, person_id, role) VALUES (gen_random_uuid(), '{cy}', 'payer');
         INSERT INTO claim (id, claimant_id, manager_id, stage) VALUES ('{CLAIM}', '{ann}', '{ann}', 'submitted');"
    ));
    assert_eq!(
        opened(send, Some(&cy_token)),
        (200, "Waiting for your manager".to_string())
    );
    // The route answers Ann, and the page still isn't hers to open.
    assert_eq!(
        opened(send, Some(&ann_token)),
        (403, "You can&#39;t do that.".to_string())
    );
    crate::page_quality::hold();
}

/// The claims in the folder `name` below the compiled tests' own, built as
/// one deployable for `target`.
pub(crate) fn built(name: &str, target: &str) -> std::path::PathBuf {
    built_from(name, &deployed_files(target))
}

/// [`built`], from `files`.
pub(crate) fn built_from(name: &str, files: &[(&'static str, String)]) -> std::path::PathBuf {
    let own = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = own
        .parent()
        .unwrap_or(own)
        .join("jadpo-compiled")
        .join(name);
    // The build stays between runs; the project is written afresh.
    let _ = std::fs::remove_dir_all(root.join("domains"));
    let _ = std::fs::remove_dir_all(root.join("database"));
    crate::sockets::write_at(&root, files);
    root
}

#[test]
fn jadpo_dev_draws_a_page_for_each_person() {
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("drawn_dev");
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(&[]));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("drawn_dev").expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    reads_as_on_every_host(
        "http://localhost",
        &|method, path, headers, body| {
            let reply = dev.send(method, path, headers, body);
            (reply.status, reply.body().to_string())
        },
        &|sql| changed(&url, sql),
    );
    crate::page_quality::hold();
}

/// Runs each of `sql`'s statements on the database at `url`.
pub(crate) fn changed(url: &str, sql: &str) {
    for statement in sql
        .split(';')
        .filter(|statement| !statement.trim().is_empty())
    {
        crate::deployable::rows(url, statement);
    }
}

/// The claims with a page of words, and a header that is different for
/// whoever is signed in, and signs them out.
fn with_a_header() -> Vec<(&'static str, String)> {
    let mut files = files(&[
        (
            "domains/claims/actions/sign_up.jadpo",
            "    return SignedUp {\n",
            "    sessions.start(person.id)\n    return SignedUp {\n",
        ),
        (
            "policy.jadpo",
            "    actions: {\n",
            "    actions: {\n        claims.talk: [Access.authenticated]\n",
        ),
        (
            "app.jadpo",
            "application {\n",
            "application {\n    site: {\n        header: {\n            about: /about\n            claim: {\n                goes_to: /claims\n                shown_to: Viewer.signed_in\n            }\n            join: {\n                goes_to: /join\n                shown_to: Viewer.signed_out\n            }\n            leave: {\n                on_press: POST /api/session/end\n                goes_to: /join\n                shown_to: Viewer.signed_in\n            }\n        }\n        footer: {\n            help: {\n                goes_to: /about\n                shown_to: Viewer.signed_out\n            }\n        }\n    }\n",
        ),
        (
            ENGLISH,
            "    claim_moved_on:",
            "    about: \"About us\"\n    see_talk: \"Talk\" {\n        each: \"{name}\" {\n            say: \"{body}\"\n        }\n        none: \"Nobody has said anything.\"\n    }\n    join: \"Join us\"\n    claim_moved_on:",
        ),
    ]);
    for (path, text) in [
        (
            "shared/translations/en_gb.jadpo",
            "translations {\n    site: \"Claims\" {\n        header: {\n            about: \"About\"\n            claim: \"Make a claim\"\n            join: \"Join\"\n            leave: \"Sign out\"\n        }\n        footer: {\n            help: \"Help\"\n        }\n    }\n}\n",
        ),
        (
            "domains/claims/pages/about.jadpo",
            "/// About us.\npage About {\n    path: /about\n}\n",
        ),
        (
            "domains/claims/pages/join.jadpo",
            "/// Joining.\npage Join {\n    path: /join\n}\n",
        ),
        (
            "domains/claims/actions/sign_out.jadpo",
            "/// Signs someone out of this browser.\naction sign_out() -> Unit {\n    sessions.end()\n}\n",
        ),
        (
            "domains/claims/types/said.jadpo",
            "use claims/entities { Person }\n\n/// What someone wrote.\ntype Said = Output {\n    written_by: Person.id\n    name: Text\n    body: Text\n}\n",
        ),
        (
            "domains/claims/actions/talk.jadpo",
            "use claims/entities { Person }\nuse claims/types { Said }\n\n/// What was said, by whoever asks and by someone else.\naction talk(principal: Principal.user) -> List<Said> {\n    return [\n        Said {\n            written_by: principal.id\n            name: \"Ann\"\n            body: \"Is it paid?\"\n        },\n        Said {\n            written_by: Person.id(\"00000000-0000-4000-8000-0000000000b0\")\n            name: \"Bo\"\n            body: \"Not <yet>\"\n        }\n    ]\n}\n",
        ),
        (
            "domains/claims/pages/see_talk.jadpo",
            "/// What was said.\npage SeeTalk {\n    path: /talk\n    load: GET /api/session/talk\n    layout: Layout.messages\n}\n",
        ),
        (
            "domains/claims/routes/api_session.jadpo",
            "use claims/actions { sign_out, talk }\nuse claims/types { Said }\n\n/// Being signed in.\nroutes ApiSession {\n    prefix: /api/session\n\n    /// Signs out.\n    POST /end {\n        status: SuccessStatus.no_content\n        run: sign_out()\n    }\n\n    /// What was said.\n    GET /talk {\n        output: List<Said>\n        run: talk(current_principal.user)\n    }\n}\n",
        ),
    ] {
        files.push((path, text.to_string()));
    }
    files
}

/// What the header and footer hold, in order: each link's address and words,
/// and each button's words.
fn around(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in html.split("<li>").skip(1) {
        let part = part.split("</li>").next().unwrap_or_default();
        let words = part
            .rsplit_once("</")
            .map(|(before, _)| before.trim_end_matches("</button>"))
            .and_then(|before| before.rsplit('>').next())
            .unwrap_or_default();
        if part.starts_with("<a href=")
            || part.starts_with("<form method=\"post\" action=\"/_jadpo/press\"")
        {
            out.push(words.to_string());
        }
    }
    out
}

/// A link on every page is there for those it is `shown_to:`, and a button
/// there signs them out. Hiding a link keeps nobody from its page.
#[test]
fn a_header_knows_who_is_signed_in() {
    if !jadpo_test::live() {
        return;
    }
    let served = Served::of("drawn_header", with_a_header());
    let origin = "http://claims.test";
    let joined = served.answer(
        "POST",
        "/api/people",
        &[],
        r#"{"handle":"ann@claims.example"}"#,
    );
    let cookies: Vec<&str> = joined
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .filter_map(|(_, value)| value.split(';').next())
        .collect();
    let cookies = cookies.join("; ");
    let open = |path: &str, cookie: &str| {
        let answer = served.answer("GET", path, &[("cookie", cookie)], "");
        let kept: Vec<String> = answer
            .headers
            .iter()
            .filter(|(name, _)| name == "cache-control")
            .map(|(_, value)| value.clone())
            .collect();
        // Nobody else is ever shown it, nor whoever comes back to it later,
        // but for a form's steps, which the browser's Back returns to.
        let wanted = match path {
            "/claims" => "private, no-cache",
            _ => "no-store",
        };
        assert_eq!(kept, [wanted], "{path}");
        String::from_utf8(answer.body).expect("text")
    };
    let known = ["About", "Make a claim", "Sign out"];
    let unknown = ["About", "Join", "Help"];
    let html = open("/about", &cookies);
    assert_eq!(around(&html), known, "{html}");
    assert_eq!(around(&open("/claims", &cookies)), known);
    // Nor is one that nobody was given, or that has been changed.
    for cookie in [
        "",
        "claims_session=made-up",
        "__Host-claims_session=made-up",
    ] {
        assert_eq!(around(&open("/about", cookie)), unknown, "{cookie}");
    }

    // Their own message is told from someone else's.
    let talk = open("/talk", &cookies);
    assert!(
        talk.contains(
            "<ul class=\"rows messages\"><li class=\"own\"><span>Ann</span><p>Is it paid?</p></li><li><span>Bo</span><p>Not &lt;yet&gt;</p></li></ul>"
        ),
        "{talk}"
    );

    // The menu is one that opens with no script.
    assert!(
        html.contains(
            "<nav><details class=\"opens menu\"><summary>Menu</summary><ul class=\"nav\">"
        ),
        "{html}"
    );

    let body = sent(&html, "header.leave");
    let press = |cookie: &str, from: &str, body: &str| {
        served.answer(
            "POST",
            "/_jadpo/press",
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("origin", from),
                ("cookie", cookie),
            ],
            body,
        )
    };
    // Another site can't sign anyone out, nor a form without the session's
    // token, nor one for a button there isn't.
    assert_eq!(press(&cookies, "https://evil.example", &body).status, 403);
    assert_eq!(press(&cookies, origin, "_press=header.leave").status, 403);
    assert_eq!(press(&cookies, origin, "_press=header.join").status, 400);
    assert_eq!(around(&open("/about", &cookies)), known);

    let done = press(&cookies, origin, &body);
    assert_eq!(done.status, 303, "{}", String::from_utf8_lossy(&done.body));
    assert!(
        done.headers
            .contains(&("location".to_string(), "/join".to_string())),
        "{:?}",
        done.headers
    );
    let cleared = done.headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("set-cookie")
            && value.contains("claims_session=;")
            && value.contains("Max-Age=0")
    });
    assert!(cleared, "{:?}", done.headers);
    // The session itself has ended, not only this browser's copy of it.
    assert_eq!(around(&open("/about", &cookies)), unknown);
    crate::page_quality::hold();
}
