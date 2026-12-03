//! Search in an engine (area 16, "An engine instead of PostgreSQL"; area
//! 11, "How a package provides a capability"; area 13, "Search"; chunk
//! C4), against live PostgreSQL: an entity whose `search:` names an
//! OpenSearch connection, its package the app's own integration.
//!
//! - In `jadpo test`, the engine's place is taken by PostgreSQL's search
//!   of the same records, so the area page's search under policy answers
//!   through the capability's fake: the ids it finds, read back through
//!   the query and its policy, a page at a time. The project runs compiled
//!   too, with the interpreter's records, in the gate's compiled step
//!   (`compiled.rs`, "a search in an engine").
//! - Through the package, against a provider started on this machine:
//!   each committed change reaches the engine through the outbox as the
//!   mapping's upsert, a delete as its remove; a search sends what was
//!   typed and its equality filters, and the ids the engine answers with
//!   are read back through the query, in the engine's order, any it holds
//!   that the query's lines leave out dropped.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live part. Nothing reaches a network.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::{Output, run};
use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::runner::{Deferred, run_deferred};
use jadpo_runtime::{Executor, Host, Outcome};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::support::fake_provider::FakeProvider;

pub(crate) fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

pub(crate) fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

/// The OpenSearch package as this repository holds it, each file under
/// `under`.
pub(crate) fn package(under: &str) -> Vec<(String, String)> {
    fn walk(from: &Path, under: &str, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(from)
            .expect("a folder")
            .map(|entry| entry.expect("an entry"))
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let at = format!("{under}/{name}");
            if path.is_dir() {
                walk(&path, &at, out);
            } else {
                out.push((at, fs::read_to_string(&path).expect("text")));
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packages/open_search"),
        under,
        &mut files,
    );
    files
}

pub(crate) const HOME: &str = "shared/providers/open_search/v1";

pub(crate) const CONFIG: &str = "config {\n    database_url: PostgresUrl\n    search_host: Url {\n        default: \"https://search.invalid\"\n    }\n    search_token: Text {\n        secret: true\n    }\n}\n";

/// Area 16's "Search and policy", its notes searched in OpenSearch: each
/// member reads only their own, and Bob's note, which uses the word three
/// times, never moves Ann's.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        (
            "app.jadpo".into(),
            "use notes/entities { Member }\n\napplication {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n        notes_index: {\n            package: OpenSearch.v1\n            domains: [notes]\n            credential: config.search_token\n            host: config.search_host\n            index: \"notes\"\n        }\n    }\n}\n\nprincipal {\n    user: {\n        subject: Member.handle\n    }\n}\n".into(),
        ),
        ("config.jadpo".into(), CONFIG.into()),
        (
            "authentication.jadpo".into(),
            "authentication {\n    browser_session: {\n        cookie: \"notes_session\"\n    }\n}\n".into(),
        ),
        (
            "domains/notes/types/handle.jadpo".into(),
            "/// What a member signs in as.\ntype Handle = Text {\n    min_length: 3\n    max_length: 40\n}\n".into(),
        ),
        (
            "domains/notes/types/note_text.jadpo".into(),
            "/// What a note says.\ntype NoteText = Text {\n    max_length: 2000\n}\n".into(),
        ),
        (
            "domains/notes/failures/handle_taken.jadpo".into(),
            "/// Another member signed up with the handle first.\ntype HandleTaken = Failure {\n    kind: FailureKind.conflict\n    message: \"That handle is taken.\"\n}\n".into(),
        ),
        (
            "domains/notes/entities/member.jadpo".into(),
            "use notes/types { Handle }\n\n/// Someone who signs in.\nentity Member {\n    id: Uuid\n    handle: Handle {\n        unique: true\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [id]\n    }\n}\n".into(),
        ),
        (
            "domains/notes/entities/note.jadpo".into(),
            "use notes/entities { Member }\nuse notes/types { NoteText }\n\n/// A member's note, which only they may read, its words kept in\n/// OpenSearch.\nentity Note {\n    id: Uuid\n    owner_id: Member.id {\n        on_delete: OnDelete.cascade\n    }\n    body: NoteText\n\n    policy: {\n        create: [owner_id]\n        read: [owner_id]\n    }\n\n    search: {\n        fields: [body]\n        language: SearchLanguage.english\n        store: notes_index\n    }\n}\n".into(),
        ),
        (
            "domains/notes/types/note_view.jadpo".into(),
            "use notes/entities { Note }\n\n/// A note in a list.\ntype NoteView = Output {\n    pick: [Note.id, Note.body]\n}\n".into(),
        ),
        (
            "domains/notes/queries/search_notes.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteView }\n\n/// The caller's notes that match a search, best first, one at a time.\nquery search_notes(user: Principal.user, phrase: SearchText, after: PageCursor?) -> Page<NoteView> {\n    from: Note\n    where: Note matches phrase\n    page: {\n        size: 1\n        after: after\n    }\n}\n".into(),
        ),
        (
            "domains/notes/actions/register.jadpo".into(),
            "use notes/entities { Member }\nuse notes/types { Handle }\nuse notes/failures { HandleTaken }\n\n/// Registers a member; anyone may.\naction register(handle: Handle) fails HandleTaken -> Member {\n    return attempt Member.create {\n        set: {\n            handle: handle\n        }\n        conflict: {\n            Member.handle: HandleTaken\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/notes/actions/write_note.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteText }\n\n/// Writes a note for its owner.\naction write_note(owner: Principal.user, body: NoteText) -> Note {\n    return Note.create {\n        set: {\n            owner_id: owner.id\n            body: body\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/notes/queries/search_notes.test.jadpo".into(),
            "use notes/entities { Member, Note }\nuse notes/types { NoteView }\nuse notes/actions { register, write_note }\n\ntest \"a search finds only the caller's notes, and others' never move them\" {\n    var ann: Member = attempt register(\"ann\")\n    var bob: Member = attempt register(\"bob\")\n    var budget_plan: Note = write_note(Principal.user(ann), \"budget plan\")\n    var budget_review: Note = write_note(\n        Principal.user(ann),\n        \"budget review, and the budget after it\"\n    )\n    var bobs_note: Note = write_note(Principal.user(bob), \"budget budget budget\")\n    assert budget_plan.body == \"budget plan\"\n    assert budget_review.body == \"budget review, and the budget after it\"\n    assert bobs_note.body == \"budget budget budget\"\n    var first: Page<NoteView> = search_notes(Principal.user(ann), \"budget\", none)\n    assert list.map(first.items, item -> item.body) == [\"budget review, and the budget after it\"]\n    var second: Page<NoteView> = search_notes(Principal.user(ann), \"budget\", first.next)\n    assert list.map(second.items, item -> item.body) == [\"budget plan\"]\n    assert second.next == none\n    var bobs: Page<NoteView> = search_notes(Principal.user(bob), \"budget\", none)\n    assert list.map(bobs.items, item -> item.body) == [\"budget budget budget\"]\n    assert bobs.next == none\n}\n".into(),
        ),
    ];
    files.extend(package(HOME));
    files
}

fn project(name: &str, files: &[(String, String)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("search-engines-c4-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        write(&root, path, text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let out = jadpo(&root, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    root
}

/// The migration adds the words' column and its index as PostgreSQL's
/// search does, since development and tests search on PostgreSQL, and the
/// trigger that notes each record whose kept columns change.
#[test]
fn the_migration_notes_each_change_an_engine_keeps() {
    let root = project("migration", &files());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let migration = fs::read_dir(root.join("database/migrations"))
        .expect("migrations")
        .filter_map(Result::ok)
        .map(|entry| entry.path().join("postgres.sql"))
        .find(|path| path.exists())
        .map(|path| fs::read_to_string(path).expect("text"))
        .unwrap_or_default();
    assert!(
        migration.contains("\"jadpo_search\" tsvector GENERATED ALWAYS AS"),
        "{migration}"
    );
    assert!(
        migration.contains("CREATE TABLE \"jadpo_search_pending\""),
        "{migration}"
    );
    assert!(
        migration.contains(
            "CREATE TRIGGER \"jadpo_search\" AFTER INSERT OR UPDATE OF \"body\" OR DELETE ON \"note\" FOR EACH ROW EXECUTE FUNCTION \"jadpo_search_changed\"('Note', 'id')"
        ),
        "{migration}"
    );
}

/// In `jadpo test` the engine's place is taken by PostgreSQL's search, and
/// the records it finds are read back under policy, a page at a time:
/// Ann's search never finds Bob's note, whose word comes three times.
#[test]
fn jadpo_test_searches_in_the_engines_place_under_policy() {
    let root = project("tested", &files());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(
        tested.stdout.contains("1 action test"),
        "{}{}",
        tested.stdout,
        tested.stderr
    );
}

// --- through the package -----------------------------------------------------

/// Notes on shelves, which anyone may read, searched in OpenSearch.
fn shelved() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        (
            "app.jadpo".into(),
            "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n            url: config.database_url\n        }\n        notes_index: {\n            package: OpenSearch.v1\n            domains: [notes]\n            credential: config.search_token\n            host: config.search_host\n            index: \"notes\"\n        }\n    }\n}\n".into(),
        ),
        ("config.jadpo".into(), CONFIG.into()),
        (
            "domains/notes/types/note_text.jadpo".into(),
            "/// What a note says.\ntype NoteText = Text {\n    max_length: 2000\n}\n".into(),
        ),
        (
            "domains/notes/entities/note.jadpo".into(),
            "use notes/types { NoteText }\n\n/// A note on a shelf.\nentity Note {\n    id: Uuid\n    shelf: NoteText\n    body: NoteText?\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n        delete: [Access.public]\n    }\n\n    search: {\n        fields: [body, shelf]\n        language: SearchLanguage.english\n        store: notes_index\n    }\n}\n".into(),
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
            "domains/notes/actions/put_note.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteText }\n\n/// Puts a note on a shelf.\naction put_note(shelf: NoteText, body: NoteText?) -> Note {\n    return Note.create {\n        set: {\n            shelf: shelf\n            body: body\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/notes/actions/look_on_shelf.jadpo".into(),
            "use notes/entities { Note }\nuse notes/types { NoteView }\nuse notes/queries { shelf_search }\n\n/// Looks for notes on a shelf by words.\naction look_on_shelf(phrase: SearchText, shelf: Note.shelf) -> List<NoteView> {\n    return shelf_search(phrase, shelf)\n}\n".into(),
        ),
        (
            "domains/notes/actions/throw_away.jadpo".into(),
            "use notes/entities { Note, NoteNotFound }\n\n/// Throws a note away.\naction throw_away(id: Note.id) fails NoteNotFound -> Unit {\n    attempt Note.delete(id)\n}\n".into(),
        ),
    ];
    files.extend(package(HOME));
    files
}

/// When the test starts: 2026-10-19T09:00:00Z.
pub(crate) const T0: i64 = 1_792_400_400_000;

struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The shelved project with OpenSearch at `host`, and a test database.
fn load(name: &str, host: &str) -> Option<Loaded> {
    let root = project(name, &shelved());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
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
        _root: root,
        program,
        _databases: databases,
        url,
    })
}

/// The package driver for `notes_index`, over this machine's HTTP.
pub(crate) fn through_open_search(harness: &Harness) -> Faked<&Harness> {
    let driver: Rc<dyn Capability> = Rc::new(jadpo_drivers::package::JsonHttp::new(
        jadpo_host_native::fetch::NativeFetch::new(),
    ));
    Faked::new(harness).with("notes_index", driver)
}

/// Runs the callable called `name` with `args` on `host`, giving the work
/// it left for after its response.
pub(crate) async fn act(
    harness: &Harness,
    host: &dyn Host,
    program: &Program,
    name: &str,
    args: Vec<Value>,
) -> (Outcome, Vec<Deferred>) {
    let id = program.plan().find(name).expect("the callable");
    let mut ctx = harness.ctx_on(program, host);
    let outcome = program.run(&mut ctx, id, args).await;
    (outcome, ctx.take_deferred())
}

/// The `id` of the note `outcome` gave.
pub(crate) fn id_of(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Value(Value::Record(record)) => match record.get("id") {
            Some(Value::Uuid(id) | Value::Text(id)) => id.to_string(),
            other => panic!("no id: {other:?}"),
        },
        other => panic!("not a note: {other:?}"),
    }
}

/// Each committed change reaches the engine through the outbox: a new
/// note as the mapping's upsert, its document each searched field's text
/// by name, a field that is `none` sent as `null`; a deleted one as its
/// remove, a 404 counting as removed.
#[test]
fn each_change_reaches_the_engine_after_it_commits() {
    let engine = FakeProvider::start();
    let Some(loaded) = load("kept", &engine.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    Runtime::new().expect("runtime").block_on(async {
        engine.answer(201, r#"{"_index":"notes","_id":"x","result":"created"}"#);
        let (put, work) = act(
            &harness,
            &host,
            &loaded.program,
            "put_note",
            vec![Value::text("kitchen"), Value::None],
        )
        .await;
        let id = id_of(&put);
        let ran = run_deferred(&loaded.program, &host, work).await;
        assert!(
            ran.iter()
                .all(|outcome| matches!(outcome, Outcome::Value(_))),
            "{ran:?}"
        );
        let requests = engine.requests();
        assert_eq!(requests.len(), 1, "{requests:?}");
        assert_eq!(
            (requests[0].method.as_str(), requests[0].path.clone()),
            ("POST", format!("/notes/_update/{id}"))
        );
        assert_eq!(
            requests[0].header("authorization"),
            Some("Bearer search-token")
        );
        assert_eq!(
            requests[0].json(),
            serde_json::json!({
                "doc": { "body": null, "shelf": "kitchen" },
                "doc_as_upsert": true,
            })
        );
        engine.answer(404, r#"{"_index":"notes","_id":"x","result":"not_found"}"#);
        let (thrown, work) = act(
            &harness,
            &host,
            &loaded.program,
            "throw_away",
            vec![Value::uuid(&id)],
        )
        .await;
        assert!(matches!(thrown, Outcome::Value(_)), "{thrown:?}");
        let ran = run_deferred(&loaded.program, &host, work).await;
        assert!(
            ran.iter()
                .all(|outcome| matches!(outcome, Outcome::Value(_))),
            "{ran:?}"
        );
        let requests = engine.requests();
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert_eq!(
            (requests[1].method.as_str(), requests[1].path.clone()),
            ("DELETE", format!("/notes/_doc/{id}"))
        );
    });
}

/// A search sends what was typed, as `simple_query_string` reads it, and
/// its equality filter as a term; the ids the engine answers are read back
/// through the query, best first as the engine ranked them, an id the
/// query's own lines leave out (a note on another shelf) and one no record
/// has dropped.
#[test]
fn a_search_reads_the_engines_ids_back_through_the_query() {
    let engine = FakeProvider::start();
    let Some(loaded) = load("asked", &engine.url) else {
        return;
    };
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    let host = through_open_search(&harness);
    Runtime::new().expect("runtime").block_on(async {
        let mut ids = Vec::new();
        for (shelf, body) in [
            ("kitchen", "pack the van"),
            ("kitchen", "packing tape"),
            ("garage", "pack the tools"),
        ] {
            engine.answer(201, r#"{"_index":"notes","_id":"x","result":"created"}"#);
            let (put, work) = act(
                &harness,
                &host,
                &loaded.program,
                "put_note",
                vec![Value::text(shelf), Value::text(body)],
            )
            .await;
            ids.push(id_of(&put));
            run_deferred(&loaded.program, &host, work).await;
        }
        let unknown = "00000000-0000-4000-8000-000000000001";
        let hits: Vec<serde_json::Value> = [&ids[2], &ids[1], unknown, &ids[0]]
            .iter()
            .map(|id| serde_json::json!({ "_index": "notes", "_id": id, "_score": 1.0 }))
            .collect();
        engine.answer(
            200,
            &serde_json::json!({ "took": 1, "timed_out": false, "hits": { "hits": hits } })
                .to_string(),
        );
        let (found, _) = act(
            &harness,
            &host,
            &loaded.program,
            "look_on_shelf",
            vec![Value::text("pack"), Value::text("kitchen")],
        )
        .await;
        let bodies: Vec<String> = match &found {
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
        };
        assert_eq!(bodies, ["packing tape", "pack the van"]);
        let requests = engine.requests();
        let asked = requests.last().expect("the search");
        assert_eq!(
            (asked.method.as_str(), asked.path.as_str()),
            ("POST", "/notes/_search")
        );
        assert_eq!(
            asked.json(),
            serde_json::json!({
                "from": 0,
                "size": 20,
                "_source": false,
                "query": {
                    "bool": {
                        "must": {
                            "simple_query_string": { "query": "pack", "default_operator": "and" }
                        },
                        "filter": [ { "term": { "shelf": "kitchen" } } ],
                    }
                },
            })
        );
    });
}

// --- the conformance suite ---------------------------------------------------

/// `jadpo package conform open_search search` runs `search`'s four cases
/// through the package's mapping, its requests and its types, against its
/// recordings and a local fake on this machine.
#[test]
fn open_search_conforms_to_search_against_its_recordings_and_a_local_fake() {
    let root = project("conform", &shelved());
    let out = jadpo(&root, &["package", "conform", "open_search", "search"]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        out.stdout,
        "Conformance suite\n  \
         keep          passed                        its id and document sent\n  \
         search        passed                        2 ids read, best first\n  \
         no hits       passed                        read as none\n  \
         remove        passed                        by its id\n\
         \n\
         search conforms: OpenSearch.v1, 4 passed, its recordings and a local fake\n",
    );
}

/// A live run would keep its records in the app's own index.
#[test]
fn search_has_no_live_run() {
    let root = project("conform-live", &shelved());
    let out = jadpo(
        &root,
        &["package", "conform", "open_search", "search", "--live"],
    );
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    let said = format!("{}{}", out.stdout, out.stderr);
    assert!(said.contains("conform.refused"), "{said}");
    assert!(said.contains("`search` has no live run"), "{said}");
}
