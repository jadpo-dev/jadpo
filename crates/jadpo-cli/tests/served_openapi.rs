//! Each API serves its own OpenAPI document at `<prefix>/openapi.json`
//! (area 7, "OpenAPI"; chunk 7.2): the runtime answers with the document
//! `jadpo check` writes to `build/openapi/<api>.json`, byte for byte,
//! under the API's own default authentication, and `jadpo routes` lists
//! the route as generated. No store is used, so nothing here is live.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::Output;
use jadpo_interp::Program;
use jadpo_runtime::{Clock, Ctx, Env, NoStore};
use jadpo_test::host::Harness;

use crate::http::tempdir;
use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /v1\n        }\n    }\n}\n",
    ),
    (
        "domains/memos/types/memo.jadpo",
        "type Memo = Text {\n    max_length: 200\n}\n",
    ),
    (
        "domains/memos/actions/add_memo.jadpo",
        r#"use memos/types { Memo }

type AddMemo = Input {
    text: Memo
}

type MemoView = Output {
    text: Memo
}

action add_memo(input: AddMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
"#,
    ),
    (
        "domains/memos/routes/v1_memos.jadpo",
        r#"use memos/actions { AddMemo, MemoView, add_memo }

/// Memos, kept for a moment.
routes V1Memos {
    prefix: /v1/memos

    POST / {
        authentication: RouteAuthentication.none
        input: AddMemo
        output: MemoView
        status: SuccessStatus.created
        run: add_memo(input)
    }
}
"#,
    ),
    (
        "policy.jadpo",
        "use memos\n\npolicy {\n    actions: {\n        memos.add_memo: [Access.public]\n    }\n}\n",
    ),
];

fn write(root: &Path, path: &str, text: &str) {
    // A picture is held as text there, each letter one of its bytes.
    let picture = jadpo_db::is_picture(path);
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    let bytes = match picture {
        true => jadpo_db::picture_bytes(text),
        false => text.as_bytes().to_vec(),
    };
    fs::write(path, bytes).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default()
        .var("JADPO_PLAIN", "1")
        .without_run_time()
        .run(cwd, args)
}

pub fn project(files: &[(&str, &str)]) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("served");
    let root = dir.path().join("memos");
    for (path, text) in files {
        write(&root, path, text);
    }
    if files.iter().any(|(path, _)| path.contains("/entities/")) {
        let migrated = jadpo(&root, &["migrate", "new", "initial"]);
        assert_eq!(migrated.code, 0, "{}", migrated.stdout);
    }
    let updated = jadpo(&root, &["records", "update"]);
    assert_eq!(updated.code, 0, "{}", updated.stdout);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", checked.stdout);
    (dir, root)
}

pub fn get(root: &Path, path: &str, query: Option<&str>) -> jadpo_runtime::http::Response {
    answer(
        root,
        jadpo_runtime::http::Request {
            method: "GET".to_string(),
            path: path.to_string(),
            query: query.map(str::to_string),
            ..Default::default()
        },
    )
}

/// What a `GET` of `path` with `headers` answers.
pub fn get_with(
    root: &Path,
    path: &str,
    headers: &[(&str, &str)],
) -> jadpo_runtime::http::Response {
    answer(
        root,
        jadpo_runtime::http::Request {
            method: "GET".to_string(),
            path: path.to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        },
    )
}

/// What a `POST` of `body` to `path` with `headers` answers.
pub fn posted_with(
    root: &Path,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> jadpo_runtime::http::Response {
    answer(
        root,
        jadpo_runtime::http::Request {
            method: "POST".to_string(),
            path: path.to_string(),
            headers: headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: body.as_bytes().to_vec(),
            ..Default::default()
        },
    )
}

fn answer(root: &Path, mut request: jadpo_runtime::http::Request) -> jadpo_runtime::http::Response {
    if let Some((path, query)) = request.path.clone().split_once('?') {
        request.path = path.to_string();
        request.query = Some(query.to_string());
    }
    let loaded = jadpo_db::load(root);
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let host = Harness::new(NoStore);
    let runtime = jadpo_host_native::Runtime::new().expect("runtime");
    let ask = |request: &jadpo_runtime::http::Request| {
        runtime.block_on(async {
            let mut ctx = Ctx::of(
                &program,
                &host,
                Env {
                    seed: Some(1),
                    clock: Clock::TEST,
                },
            );
            jadpo_runtime::http::handle(&program.app(), &program, &mut ctx, request, "req_1").await
        })
    };
    let answered = ask(&request);
    crate::page_quality::answered(request, &answered.body, ask);
    answered
}

#[test]
fn the_api_answers_with_its_own_document() {
    let (_dir, root) = project(FILES);
    let written = fs::read_to_string(root.join("build/openapi/main.json")).expect("the document");
    let response = get(&root, "/v1/openapi.json", None);
    assert_eq!(response.status, 200);
    assert_eq!(String::from_utf8_lossy(&response.body), written);
    assert!(
        response
            .headers
            .iter()
            .any(|(name, value)| name == "content-type" && value == "application/json"),
        "{:?}",
        response.headers
    );
    // It is in the document it serves, and its title is the application's.
    let document: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    assert_eq!(document["info"]["title"], "memos");
    assert_eq!(
        document["paths"]["/v1/openapi.json"]["get"]["x-jadpo-generated"],
        true
    );
    // Like any route that takes no input, it refuses a query string.
    let refused = get(&root, "/v1/openapi.json", Some("all=1"));
    assert_eq!(
        refused.status,
        422,
        "{}",
        String::from_utf8_lossy(&refused.body)
    );
}

#[test]
fn jadpo_routes_lists_it_as_generated() {
    let (_dir, root) = project(FILES);
    let listed = jadpo(&root, &["routes"]);
    assert_eq!(listed.code, 0, "{}", listed.stdout);
    assert!(
        listed
            .stdout
            .contains("GET   /v1/openapi.json  generated openapi  none  120/1m ip  generated"),
        "{}",
        listed.stdout
    );
}

#[test]
fn serve_openapi_false_leaves_the_path_unanswered() {
    let mut files = FILES.to_vec();
    files[0] = (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /v1\n            serve_openapi: false\n        }\n    }\n}\n",
    );
    let (_dir, root) = project(&files);
    assert_eq!(get(&root, "/v1/openapi.json", None).status, 404);
}

/// `authentication: []` on an API of an app that signs callers in: its
/// document answers a caller with no credential, and so do its routes.
#[test]
fn an_api_that_accepts_no_sign_in_answers_a_caller_with_no_credential() {
    let mut files = FILES.to_vec();
    let app = "use memos/entities { Writer }\n\napplication {\n    apis: {\n        main: {\n            prefix: /v1\n            authentication: []\n        }\n        staff: {\n            prefix: /staff\n        }\n    }\n}\n\nprincipal {\n    user: {\n        subject: Writer.handle\n    }\n}\n";
    files[0] = ("app.jadpo", app);
    files.push((
        "domains/memos/entities/writer.jadpo",
        "/// Someone who signs in.\nentity Writer {\n    id: Uuid\n    handle: Text {\n        max_length: 100\n        unique: true\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ));
    files.push((
        "config.jadpo",
        "config {\n    session_signing_key: SigningKey\n    browser_origin: Url {\n        test: \"https://memos.example\"\n    }\n}\n",
    ));
    files.push((
        "authentication.jadpo",
        "authentication {\n    browser_session: {\n        cookie: \"memo_session\"\n        signing_key: config.session_signing_key\n        origin: config.browser_origin\n    }\n}\n",
    ));
    let (_dir, root) = project(&files);
    let written = fs::read_to_string(root.join("build/openapi/main.json")).expect("the document");
    let response = get(&root, "/v1/openapi.json", None);
    assert_eq!(
        response.status,
        200,
        "{}",
        String::from_utf8_lossy(&response.body)
    );
    assert_eq!(String::from_utf8_lossy(&response.body), written);
    let record = fs::read_to_string(root.join("api/main.jadpo_record")).expect("the record");
    assert!(
        !record.contains("authentication browser_session"),
        "{record}"
    );
}
