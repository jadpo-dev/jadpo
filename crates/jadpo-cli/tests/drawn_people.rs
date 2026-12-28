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

const CLAIM: &str = "00000000-0000-4000-8000-0000000000c1";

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
    ]);
    let joining = [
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
            "    handle_taken: \"Someone has that name.\"\n    claim_not_found:",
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
fn person(send: Send<'_>, handle: &str) -> (String, String) {
    let (status, text) = send(
        "POST",
        "/api/people",
        &[],
        &format!(r#"{{"handle":"{handle}"}}"#),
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
    let heading = html
        .split_once("<h1>")
        .and_then(|(_, rest)| rest.split_once("</h1>"))
        .map_or_else(|| panic!("no heading: {html}"), |(heading, _)| heading);
    (status, heading.to_string())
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
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&root);
        let files = files(changes);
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
        let mut sent = vec![("content-type".to_string(), "application/json".to_string())];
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
        let answer: Response = self.runtime.block_on(serve_request(
            &self.program.app(),
            &self.program,
            &self.host,
            &self.worker,
            &request,
        ));
        (answer.status, String::from_utf8(answer.body).expect("text"))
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
        &|method, path, headers, body| served.send(method, path, headers, body),
        &|sql| served.sql(sql),
    );
}

/// One claim opened by whoever sent it, their manager, finance, a stranger
/// and nobody signed in, before and after it is approved. `sql` changes the
/// host's own database.
pub(crate) fn reads_as_on_every_host(send: Send<'_>, sql: &dyn Fn(&str)) {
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
}

/// The claims in the folder `name` below the compiled tests' own, built as
/// one deployable for `target`.
pub(crate) fn built(name: &str, target: &str) -> std::path::PathBuf {
    let own = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = own
        .parent()
        .unwrap_or(own)
        .join("jadpo-compiled")
        .join(name);
    // The build stays between runs; the project is written afresh.
    let _ = std::fs::remove_dir_all(root.join("domains"));
    let _ = std::fs::remove_dir_all(root.join("database"));
    crate::sockets::write_at(&root, &deployed_files(target));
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
        &|method, path, headers, body| {
            let reply = dev.send(method, path, headers, body);
            (reply.status, reply.body().to_string())
        },
        &|sql| changed(&url, sql),
    );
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
