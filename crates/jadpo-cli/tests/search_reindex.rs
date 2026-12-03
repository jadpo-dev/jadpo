//! `jadpo search reindex <Entity>` (area 16, "An engine instead of
//! PostgreSQL"; area 14, "`jadpo search reindex`"; chunk C4b), against
//! live PostgreSQL and an OpenSearch stand-in on this machine that keeps
//! what it is sent: notes on shelves, searched in OpenSearch through the
//! package C4 added.
//!
//! - After the index is emptied, a reindex sends every record's document
//!   again, so every search answers as it did before.
//! - It never sends a record that was erased, nor a field outside the
//!   document, such as one no request may read; a record erased while its
//!   document is out is taken out again.
//! - What it is asked is checked first: the entity must be searched in an
//!   engine, and the engine's settings set; an engine that refuses stops
//!   it, saying how many records were sent.
//!
//! `JADPO_SKIP_POSTGRES=1` skips the live part. Nothing reaches a network.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use jadpo_cli::{Output, run};
use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_runtime::runner::run_deferred;
use jadpo_runtime::{Host, Outcome};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::search_engines::{CONFIG, HOME, T0, act, id_of, package, through_open_search, write};
use crate::support::fake_provider::{FakeProvider, Request};

/// Notes on shelves, some written by members, searched in OpenSearch:
/// each note's `scribble` is a field no request may read, never searched;
/// erasing a member deletes their notes.
fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        (
            "app.jadpo".into(),
            "use notes/entities { Member }\n\napplication {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n        erasures: {\n            driver: Driver.disk\n            path: \"/var/lib/notes/erasures\"\n        }\n        notes_index: {\n            package: OpenSearch.v1\n            domains: [notes]\n            credential: config.search_token\n            host: config.search_host\n            index: \"notes\"\n        }\n    }\n    privacy: {\n        erasure_log: {\n            store: erasures\n        }\n    }\n}\n\nprincipal {\n    user: {\n        subject: Member.handle\n    }\n}\n".into(),
        ),
        ("config.jadpo".into(), CONFIG.into()),
        (
            "authentication.jadpo".into(),
            "authentication {\n    api_token: {}\n}\n".into(),
        ),
        (
            "domains/notes/types/note_text.jadpo".into(),
            "/// What a note says.\ntype NoteText = Text {\n    max_length: 2000\n}\n".into(),
        ),
        (
            "domains/notes/failures/handle_taken.jadpo".into(),
            "/// Another member has the handle.\ntype HandleTaken = Failure {\n    kind: FailureKind.conflict\n    message: \"That handle is taken.\"\n}\n".into(),
        ),
        (
            "domains/notes/entities/member.jadpo".into(),
            "use notes/types { NoteText }\n\n/// Someone who writes notes.\nentity Member {\n    id: Uuid\n    handle: NoteText {\n        unique: true\n        personal: PersonalData.identifying\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        delete: [Access.public]\n    }\n\n    person: true\n}\n".into(),
        ),
        (
            "domains/notes/entities/note.jadpo".into(),
            "use notes/entities { Member }\nuse notes/types { NoteText }\n\n/// A note on a shelf, perhaps a member's.\nentity Note {\n    id: Uuid\n    owner_id: Member.id? {\n        on_delete: OnDelete.cascade\n    }\n    shelf: NoteText\n    body: NoteText?\n    scribble: NoteText? {\n        policy: FieldAccess.server_only\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n        delete: [Access.public]\n    }\n\n    search: {\n        fields: [body, shelf]\n        language: SearchLanguage.english\n        store: notes_index\n    }\n}\n".into(),
        ),
        (
            "domains/notes/types/note_view.jadpo".into(),
            "use notes/entities { Note }\n\n/// A note in a list.\ntype NoteView = Output {\n    pick: [Note.id, Note.body]\n}\n".into(),
        ),
        (
            "domains/notes/queries/shelf_search.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteView }\n\n/// The notes on a shelf whose words match, best first.\nquery shelf_search(phrase: SearchText, shelf: Note.shelf) -> List<NoteView> {\n    from: Note\n    where: Note matches phrase and Note.shelf == shelf\n    limit: 10\n}\n".into(),
        ),
        (
            "domains/notes/actions/join.jadpo".into(),
            "use notes/entities { Member }\nuse notes/types { NoteText }\nuse notes/failures { HandleTaken }\n\n/// Makes a member.\naction join(handle: NoteText) fails HandleTaken -> Member {\n    return attempt Member.create {\n        set: {\n            handle: handle\n        }\n        conflict: {\n            Member.handle: HandleTaken\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/notes/actions/put_note.jadpo".into(),
            "use notes/entities { Member, MemberNotFound, Note }\nuse notes/types { NoteText }\n\n/// Puts a note on a shelf.\naction put_note(owner: Member.id?, shelf: NoteText, body: NoteText?) fails MemberNotFound -> Note {\n    return attempt Note.create {\n        set: {\n            owner_id: owner\n            shelf: shelf\n            body: body\n            scribble: none\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/notes/actions/look_on_shelf.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteView }\nuse notes/queries { shelf_search }\n\n/// Looks for notes on a shelf by words.\naction look_on_shelf(phrase: SearchText, shelf: Note.shelf) -> List<NoteView> {\n    return shelf_search(phrase, shelf)\n}\n".into(),
        ),
        (
            "domains/notes/actions/forget.jadpo".into(),
            "use notes/entities { Member, MemberNotFound }\n\n/// Erases a member, and with them their notes.\naction forget(member_id: Member.id) fails MemberNotFound -> Unit {\n    attempt Member.erase(member_id)\n}\n".into(),
        ),
    ];
    files.extend(package(HOME));
    files
}

fn jadpo(cwd: &Path, args: &[&str], vars: &[(&str, &str)]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    for (name, value) in vars {
        env = env.with_var(name, value);
    }
    run(&args, &env.with_cwd(cwd))
}

fn project(name: &str, files: &[(String, String)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("search-reindex-c4b-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        write(&root, path, text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let out = jadpo(&root, args, &[]);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    let checked = jadpo(&root, &["check"], &[]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    root
}

// --- an OpenSearch stand-in --------------------------------------------------

/// The documents an OpenSearch index holds, by id.
#[derive(Default)]
struct Index {
    documents: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
}

/// OpenSearch as far as the package asks it: `_update` with
/// `doc_as_upsert` keeps a document, `_doc` deletes one (404 when there is
/// none), and `_search` finds those holding every word typed, each word
/// the start of one of theirs, and each term, most matching words first.
fn open_search(index: &Mutex<Index>, request: &Request) -> (u16, String) {
    let parts: Vec<&str> = request.path.trim_start_matches('/').split('/').collect();
    let mut index = index.lock().expect("index");
    match (request.method.as_str(), parts.as_slice()) {
        ("POST", [_, "_update", id]) => {
            let doc = match request.json().get("doc") {
                Some(serde_json::Value::Object(doc)) => doc.clone(),
                _ => return (400, r#"{"error":{"type":"parse_exception"}}"#.into()),
            };
            index.documents.insert((*id).to_string(), doc);
            (
                200,
                format!(r#"{{"_index":"notes","_id":"{id}","result":"updated"}}"#),
            )
        }
        ("DELETE", [_, "_doc", id]) => match index.documents.remove(*id) {
            Some(_) => (
                200,
                format!(r#"{{"_index":"notes","_id":"{id}","result":"deleted"}}"#),
            ),
            None => (
                404,
                format!(r#"{{"_index":"notes","_id":"{id}","result":"not_found"}}"#),
            ),
        },
        ("POST", [_, "_search"]) => {
            let asked = request.json();
            let query = &asked["query"]["bool"];
            let words: Vec<String> = query["must"]["simple_query_string"]["query"]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            let terms: Vec<(String, String)> = query["filter"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|filter| filter["term"].as_object())
                .flat_map(|term| {
                    term.iter().map(|(field, value)| {
                        (
                            field.clone(),
                            value.as_str().unwrap_or_default().to_string(),
                        )
                    })
                })
                .collect();
            let mut found: Vec<(usize, String)> = index
                .documents
                .iter()
                .filter(|(_, doc)| {
                    terms.iter().all(|(field, value)| {
                        doc.get(field).and_then(|v| v.as_str()) == Some(value)
                    })
                })
                .filter_map(|(id, doc)| {
                    let tokens: Vec<String> = doc
                        .values()
                        .filter_map(|value| value.as_str())
                        .flat_map(|text| text.split(|c: char| !c.is_alphanumeric()))
                        .filter(|token| !token.is_empty())
                        .map(str::to_lowercase)
                        .collect();
                    let mut score = 0;
                    for word in &words {
                        let hits = tokens
                            .iter()
                            .filter(|token| token.starts_with(word.as_str()))
                            .count();
                        if hits == 0 {
                            return None;
                        }
                        score += hits;
                    }
                    Some((score, id.clone()))
                })
                .collect();
            found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let from = asked["from"].as_u64().unwrap_or(0) as usize;
            let size = asked["size"].as_u64().unwrap_or(10) as usize;
            let hits: Vec<serde_json::Value> = found
                .into_iter()
                .skip(from)
                .take(size)
                .map(|(score, id)| serde_json::json!({ "_index": "notes", "_id": id, "_score": score }))
                .collect();
            (
                200,
                serde_json::json!({ "took": 1, "timed_out": false, "hits": { "hits": hits } })
                    .to_string(),
            )
        }
        _ => (404, r#"{"error":{"type":"no_such_route"}}"#.into()),
    }
}

/// An OpenSearch stand-in on this machine, and what it holds.
fn engine() -> (FakeProvider, Arc<Mutex<Index>>) {
    let provider = FakeProvider::start();
    let index = Arc::new(Mutex::new(Index::default()));
    let kept = Arc::clone(&index);
    provider.respond(move |request| open_search(&kept, request));
    (provider, index)
}

// --- the app --------------------------------------------------------------

struct Loaded {
    root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The project with OpenSearch at `host`, and a test database.
fn load(name: &str, host: &str) -> Option<Loaded> {
    let root = project(name, &files());
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let prepared = jadpo_interp::Prepared::load(&loaded.db, loaded.project)
        .unwrap_or_else(|problems| panic!("the project checks: {} problems", problems.len()));
    let host = host.to_string();
    let variables = move |name: &str| -> Option<String> {
        match name {
            "SEARCH_HOST" => Some(host.clone()),
            "SEARCH_TOKEN" => Some("search-token".into()),
            "DATABASE_URL" => Some("postgres://localhost/notes".into()),
            _ => None,
        }
    };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    let program = Program::new(prepared).with_config(&values);
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    Some(Loaded {
        root,
        program,
        _databases: databases,
        url,
    })
}

impl Loaded {
    /// `jadpo search reindex Note` against this app's database and the
    /// engine at `host`.
    fn reindex(&self, host: &str, more: &[&str]) -> Output {
        let mut args = vec!["search", "reindex", "Note", "--url", self.url.as_str()];
        args.extend_from_slice(more);
        jadpo(
            &self.root,
            &args,
            &[("SEARCH_HOST", host), ("SEARCH_TOKEN", "search-token")],
        )
    }
}

/// Puts a note, keeping it in the engine after its commit, then gives it
/// a scribble, which no request may write, in the database itself.
/// The app as a test drives it.
struct At<'a> {
    url: &'a str,
    harness: &'a Harness,
    host: &'a dyn Host,
    program: &'a Program,
}

async fn put(at: &At<'_>, owner: Option<&str>, shelf: &str, body: &str, scribble: &str) -> String {
    let (url, harness, host, program) = (at.url, at.harness, at.host, at.program);
    let (put, work) = act(
        harness,
        host,
        program,
        "put_note",
        vec![
            owner.map_or(Value::None, Value::uuid),
            Value::text(shelf),
            Value::text(body),
        ],
    )
    .await;
    let id = id_of(&put);
    let database = jadpo_host_native::postgres(url).expect("the database");
    jadpo_runtime::Database::query_once(
        &database,
        "UPDATE \"note\" SET \"scribble\" = $1 WHERE \"id\" = $2::uuid",
        &[
            jadpo_runtime::SqlValue::Text(scribble.to_string()),
            jadpo_runtime::SqlValue::Text(id.clone()),
        ],
    )
    .await
    .expect("the scribble");
    let ran = run_deferred(program, host, work).await;
    assert!(
        ran.iter()
            .all(|outcome| matches!(outcome, Outcome::Value(_))),
        "{ran:?}"
    );
    id
}

/// The bodies `look_on_shelf` finds for `phrase` on `shelf`, best first.
async fn look(
    harness: &Harness,
    host: &dyn Host,
    program: &Program,
    phrase: &str,
    shelf: &str,
) -> Vec<String> {
    let (found, _) = act(
        harness,
        host,
        program,
        "look_on_shelf",
        vec![Value::text(phrase), Value::text(shelf)],
    )
    .await;
    match &found {
        Outcome::Value(Value::List(items)) => items
            .iter()
            .map(|item| match item {
                Value::Record(record) => match record.get("body") {
                    Some(Value::Text(body)) => body.to_string(),
                    other => panic!("no body: {other:?}"),
                },
                other => panic!("not a note: {other:?}"),
            })
            .collect(),
        other => panic!("not a list: {other:?}"),
    }
}

const SEARCHES: [(&str, &str); 5] = [
    ("pack", "kitchen"),
    ("pack", "garage"),
    ("tape", "kitchen"),
    ("van", "kitchen"),
    ("nothing", "kitchen"),
];

const NOTES: [(&str, &str, &str); 4] = [
    ("kitchen", "pack the van", "under the sink"),
    ("kitchen", "packing tape, packing boxes", "behind the door"),
    ("garage", "pack the tools", "in the loft"),
    ("garage", "oil the hinges", "on the shelf"),
];

/// The chunk's done-condition: after the index is emptied, a reindex
/// answers every search as before, each record sent once as its mapping's
/// upsert, its document only its searched fields.
#[test]
fn a_reindex_after_the_index_is_emptied_answers_every_search_as_before() {
    let (provider, index) = engine();
    let Some(loaded) = load("again", &provider.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    let at = At {
        url: &loaded.url,
        harness: &harness,
        host: &host,
        program: &loaded.program,
    };
    let runtime = Runtime::new().expect("runtime");
    let before: Vec<Vec<String>> = runtime.block_on(async {
        for (shelf, body, scribble) in NOTES {
            put(&at, None, shelf, body, scribble).await;
        }
        let mut answers = Vec::new();
        for (phrase, shelf) in SEARCHES {
            answers.push(look(&harness, &host, &loaded.program, phrase, shelf).await);
        }
        answers
    });
    assert_eq!(
        before[0],
        ["packing tape, packing boxes", "pack the van"],
        "{before:?}"
    );
    assert_eq!(before[4], Vec::<String>::new());
    index.lock().expect("index").documents.clear();
    let emptied: Vec<Vec<String>> = runtime.block_on(async {
        let mut answers = Vec::new();
        for (phrase, shelf) in SEARCHES {
            answers.push(look(&harness, &host, &loaded.program, phrase, shelf).await);
        }
        answers
    });
    assert!(emptied.iter().all(Vec::is_empty), "{emptied:?}");
    let sent_before = provider.requests().len();
    let out = loaded.reindex(&provider.url, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "Rebuilt the index of `Note`: 4 records sent to `notes_index`\n"
    );
    let sent: Vec<Request> = provider.requests().split_off(sent_before);
    assert_eq!(sent.len(), 4, "{sent:?}");
    for request in &sent {
        assert_eq!(request.method, "POST");
        assert!(
            request.path.starts_with("/notes/_update/"),
            "{}",
            request.path
        );
        assert_eq!(request.header("authorization"), Some("Bearer search-token"));
        let doc = request.json()["doc"].clone();
        let keys: Vec<&String> = doc.as_object().expect("a document").keys().collect();
        assert_eq!(keys, ["body", "shelf"], "{doc}");
    }
    let after: Vec<Vec<String>> = runtime.block_on(async {
        let mut answers = Vec::new();
        for (phrase, shelf) in SEARCHES {
            answers.push(look(&harness, &host, &loaded.program, phrase, shelf).await);
        }
        answers
    });
    assert_eq!(after, before);
}

/// A reindex never sends an erased record, nor any field outside the
/// document: a member's erasure deleted their note, and every note's
/// scribble, which no request may read, never leaves the database.
#[test]
fn a_reindex_never_sends_an_erased_record_or_a_field_outside_the_document() {
    let (provider, index) = engine();
    let Some(loaded) = load("erased", &provider.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    let at = At {
        url: &loaded.url,
        harness: &harness,
        host: &host,
        program: &loaded.program,
    };
    let runtime = Runtime::new().expect("runtime");
    let erased = runtime.block_on(async {
        let (ann, _) = act(
            &harness,
            &host,
            &loaded.program,
            "join",
            vec![Value::text("ann")],
        )
        .await;
        let ann = id_of(&ann);
        let erased = put(
            &at,
            Some(&ann),
            "kitchen",
            "ann's secret van plan",
            "ann's own scribble",
        )
        .await;
        put(&at, None, "kitchen", "pack the van", "secret scribble").await;
        // The erasure commits; its own removal from the engine isn't
        // delivered, so only the reindex could send the note again.
        let (forgot, _) = act(
            &harness,
            &host,
            &loaded.program,
            "forget",
            vec![Value::uuid(&ann)],
        )
        .await;
        assert!(matches!(forgot, Outcome::Value(_)), "{forgot:?}");
        erased
    });
    index.lock().expect("index").documents.clear();
    let sent_before = provider.requests().len();
    let out = loaded.reindex(&provider.url, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "Rebuilt the index of `Note`: 1 record sent to `notes_index`\n"
    );
    let sent: Vec<Request> = provider.requests().split_off(sent_before);
    assert_eq!(sent.len(), 1, "{sent:?}");
    for request in &sent {
        assert!(!request.path.contains(&erased), "{}", request.path);
        assert!(!request.body.contains("ann"), "{}", request.body);
        assert!(!request.body.contains("scribble"), "{}", request.body);
    }
    let held: Vec<String> = index
        .lock()
        .expect("index")
        .documents
        .keys()
        .cloned()
        .collect();
    assert!(!held.contains(&erased), "{held:?}");
}

/// A record erased while its document is out to the engine is taken out
/// again once the upsert is answered, so the engine never keeps it.
#[test]
fn a_record_erased_while_it_is_sent_is_taken_out_again() {
    let (provider, index) = engine();
    let Some(loaded) = load("racing", &provider.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    let at = At {
        url: &loaded.url,
        harness: &harness,
        host: &host,
        program: &loaded.program,
    };
    let runtime = Runtime::new().expect("runtime");
    let id = runtime.block_on(put(&at, None, "kitchen", "pack the van", "under the sink"));
    index.lock().expect("index").documents.clear();
    // While the reindex's upsert is out, the record is deleted, as an
    // erasure in another request would.
    let url = loaded.url.clone();
    let deleted = Arc::new(Mutex::new(false));
    let once = Arc::clone(&deleted);
    provider.hold(move |request| {
        let mut done = once.lock().expect("once");
        if *done || request.method != "POST" || !request.path.contains("_update") {
            return;
        }
        *done = true;
        let database = jadpo_host_native::postgres(&url).expect("the database");
        let runtime = Runtime::new().expect("runtime");
        runtime
            .block_on(jadpo_runtime::Database::query_once(
                &database,
                "DELETE FROM \"note\" RETURNING \"id\"",
                &[],
            ))
            .expect("deleted");
    });
    let sent_before = provider.requests().len();
    let out = loaded.reindex(&provider.url, &[]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "Rebuilt the index of `Note`: 1 gone since, taken out of `notes_index`\n"
    );
    let sent: Vec<(String, String)> = provider
        .requests()
        .split_off(sent_before)
        .into_iter()
        .map(|request| (request.method, request.path))
        .collect();
    assert_eq!(
        sent,
        [
            ("POST".to_string(), format!("/notes/_update/{id}")),
            ("DELETE".to_string(), format!("/notes/_doc/{id}")),
        ]
    );
    assert!(index.lock().expect("index").documents.is_empty());
}

/// `--json` gives the same as data.
#[test]
fn a_reindex_gives_its_counts_as_json() {
    let (provider, _index) = engine();
    let Some(loaded) = load("json", &provider.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    let at = At {
        url: &loaded.url,
        harness: &harness,
        host: &host,
        program: &loaded.program,
    };
    Runtime::new().expect("runtime").block_on(async {
        for (shelf, body, scribble) in NOTES {
            put(&at, None, shelf, body, scribble).await;
        }
    });
    let out = loaded.reindex(&provider.url, &["--json"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let document: serde_json::Value = serde_json::from_str(&out.stdout).expect("JSON");
    let data = &document["data"];
    assert_eq!(data["entity"], "Note");
    assert_eq!(data["connection"], "notes_index");
    assert_eq!(data["store"], "main");
    assert_eq!(data["sent"], 4);
    assert_eq!(data["takenOut"], 0);
}

/// An engine that refuses stops the reindex, saying how many records were
/// sent and that running it again is safe.
#[test]
fn an_engine_that_refuses_stops_the_reindex() {
    let (provider, _index) = engine();
    let Some(loaded) = load("refused", &provider.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    let at = At {
        url: &loaded.url,
        harness: &harness,
        host: &host,
        program: &loaded.program,
    };
    Runtime::new().expect("runtime").block_on(async {
        for (shelf, body, scribble) in NOTES {
            put(&at, None, shelf, body, scribble).await;
        }
    });
    provider.answer(200, r#"{"_index":"notes","_id":"x","result":"updated"}"#);
    provider.answer(403, r#"{"error":{"type":"security_exception"}}"#);
    let out = loaded.reindex(&provider.url, &[]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert!(said.contains("search.reindex_failed"), "{said}");
    assert!(said.contains("1 of 4 records"), "{said}");
    assert!(said.contains("again"), "{said}");
}

/// Nothing sets the engine's credential: nothing is sent.
#[test]
fn an_engine_with_nothing_set_is_refused_before_anything_is_sent() {
    let (provider, _index) = engine();
    let Some(loaded) = load("unset", &provider.url) else {
        return;
    };
    let out = jadpo(
        &loaded.root,
        &["search", "reindex", "Note", "--url", loaded.url.as_str()],
        &[("SEARCH_HOST", provider.url.as_str())],
    );
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert!(said.contains("search.reindex_failed"), "{said}");
    assert!(said.contains("SEARCH_TOKEN"), "{said}");
    assert!(provider.requests().is_empty());
}

// --- what it is asked ------------------------------------------------------

/// A misspelt action, an entity the project doesn't declare, and one
/// searched on PostgreSQL are each `cli.search_arguments`, naming the
/// nearest or why.
#[test]
fn what_a_reindex_is_asked_is_checked_first() {
    let root = project("arguments", &files());
    let out = jadpo(&root, &["search", "reindx", "Note"], &[]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert!(said.contains("cli.search_arguments"), "{said}");
    assert!(said.contains("Did you mean `reindex`?"), "{said}");

    let out = jadpo(&root, &["search", "reindex", "Nte"], &[]);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert_eq!(out.code, 2, "{said}");
    assert!(said.contains("cli.search_arguments"), "{said}");
    assert!(said.contains("Did you mean `Note`?"), "{said}");

    let out = jadpo(&root, &["search", "reindex", "Member"], &[]);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert_eq!(out.code, 2, "{said}");
    assert!(said.contains("cli.search_arguments"), "{said}");
    assert!(
        said.contains("`Member` isn't searched in an engine"),
        "{said}"
    );

    let out = jadpo(&root, &["search"], &[]);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert_eq!(out.code, 2, "{said}");
    assert!(said.contains("cli.search_arguments"), "{said}");
}
