//! What the audit trail keeps and removes of a person, a file, a password
//! and a field with its own retention, against live PostgreSQL (area 16,
//! "Personal data in a history" to "Erasure and the records it keeps";
//! chunk B16).
//!
//! The project's own tests, run through `jadpo test`, delete an owner whose
//! folders cascade, however deep, to an audited note and whose reference
//! on an audited review is cleared, and read an entry for each change,
//! naming the delete that caused it; erase an owner and read the review's
//! history with `<erased>` in place of their values; delete a person's
//! note in code and read its history; keep a file and read it back as its
//! id, name, size and digest; and set a password and read its hash as
//! changed, never as itself. They run interpreted here and compiled with
//! the interpreter's records in the gate's compiled step
//! (`crates/jadpo-cli/tests/compiled.rs`, "what an audit trail keeps").
//!
//! The rows are read here after runs through the interpreter: the cause
//! kept beside each cascaded entry, the erased values, and a visit's
//! address copied with the `since:` it was kept under, then blanked by the
//! field's retention, on a record still there and on one deleted since.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_host_native::Runtime;
use jadpo_interp::Program;
use jadpo_runtime::{Executor, Outcome, SqlValue};
use jadpo_term::Environment;
use jadpo_test::host::Harness;
use jadpo_value::Value;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

/// A desk's owners, their folders, notes, reviews and visits, its receipts
/// and accounts, with the actions that change them and the tests the audit
/// trail must pass.
pub(crate) fn files() -> Vec<(String, String)> {
    FILES
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

const FILES: [(&str, &str); 25] = [
    (
        "app.jadpo",
        r#"application {
    connections: {
        scans: {
            driver: Driver.disk
            path: "/var/lib/desk/scans"
        }
        erasures: {
            driver: Driver.disk
            path: "/var/lib/desk/erasures"
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    audit_retention: Duration {
        default: 2557d
    }
    address_retention: Duration {
        default: 30d
    }
}
"#,
    ),
    (
        "domains/desk/types/name.jadpo",
        r#"/// A name, a title or a line of text.
type Name = Text {
    max_length: 80
}
"#,
    ),
    (
        "domains/desk/entities/owner.jadpo",
        r#"use desk/types { Name }

/// Someone who keeps folders, and may be erased.
entity Owner {
    id: Uuid
    alias: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    person: true
}
"#,
    ),
    (
        "domains/desk/entities/folder.jadpo",
        r#"use desk/entities { Owner }
use desk/types { Name }

/// A folder of an owner's, inside another or not, which goes with them.
entity Folder {
    id: Uuid
    owner_id: Owner.id {
        on_delete: OnDelete.cascade
    }
    parent_id: Folder.id? {
        on_delete: OnDelete.cascade
    }
    title: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
"#,
    ),
    (
        "domains/desk/entities/note.jadpo",
        r#"use desk/entities { Folder }
use desk/types { Name }

/// A note in a folder, whose every change is kept.
entity Note {
    id: Uuid
    folder_id: Folder.id {
        on_delete: OnDelete.cascade
    }
    body: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    audit: {}
}
"#,
    ),
    (
        "domains/desk/entities/review.jadpo",
        r#"use desk/entities { Owner }
use desk/types { Name }

/// What an owner thought, kept without them once they are erased.
entity Review {
    id: Uuid
    owner_id: Owner.id? {
        on_delete: OnDelete.cleared
    }
    signed: Name? {
        personal: PersonalData.identifying
    }
    stars: Int

    policy: {
        create: [Access.public]
        read: [Access.public]
    }

    audit: {}
}
"#,
    ),
    (
        "domains/desk/entities/visit.jadpo",
        r#"use desk/entities { Owner }
use desk/types { Name }

/// A visit of an owner's, whose address is kept for 30 days.
entity Visit {
    id: Uuid
    owner_id: Owner.id {
        on_delete: OnDelete.cascade
    }
    address: Name? {
        personal: PersonalData.online
        retention: {
            after: config.address_retention
            since: started_at
        }
    }
    started_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
"#,
    ),
    (
        "domains/desk/entities/receipt.jadpo",
        r#"use desk/types { Name }

/// A receipt, kept as it was scanned.
entity Receipt {
    id: Uuid
    scan: File? {
        store: scans
        max_size: 1mb
    }
    note: Name

    policy: {
        create: [Access.public]
        read: [Access.public]
    }

    audit: {}
}
"#,
    ),
    (
        "domains/desk/entities/account.jadpo",
        r#"use desk/types { Name }

/// Someone who signs in with a password, whose changes are kept.
entity Account {
    id: Uuid
    handle: Name
    password_hash: PasswordHash?

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }

    audit: {}
}
"#,
    ),
    (
        "domains/desk/failures/no_room.jadpo",
        r#"/// The scans store had no room.
type NoRoom = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the scan."
}
"#,
    ),
    (
        "domains/desk/actions/add_owner.jadpo",
        r#"use desk/entities { Owner }

/// Adds an owner.
action add_owner(alias: Owner.alias) -> Owner {
    return Owner.create {
        set: {
            alias: alias
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/add_folder.jadpo",
        r#"use desk/entities { Folder, FolderNotFound, Owner, OwnerNotFound }

/// Adds a folder, inside `parent_id` when it is given.
action add_folder(
    owner_id: Owner.id,
    parent_id: Folder.id?,
    title: Folder.title
) fails OwnerNotFound, FolderNotFound -> Folder {
    return attempt Folder.create {
        set: {
            owner_id: owner_id
            parent_id: parent_id
            title: title
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/write_note.jadpo",
        r#"use desk/entities { Folder, FolderNotFound, Note }

/// Writes a note in a folder.
action write_note(folder_id: Folder.id, body: Note.body) fails FolderNotFound -> Note {
    return attempt Note.create {
        set: {
            folder_id: folder_id
            body: body
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/write_review.jadpo",
        r#"use desk/entities { Owner, OwnerNotFound, Review }

/// Keeps an owner's review.
action write_review(owner_id: Owner.id, signed: Review.signed, stars: Review.stars) fails OwnerNotFound -> Review {
    return attempt Review.create {
        set: {
            owner_id: owner_id
            signed: signed
            stars: stars
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/log_visit.jadpo",
        r#"use desk/entities { Owner, OwnerNotFound, Visit }

/// Notes an owner's visit, from `address`.
action log_visit(owner_id: Owner.id, address: Visit.address) fails OwnerNotFound -> Visit {
    return attempt Visit.create {
        set: {
            owner_id: owner_id
            address: address
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/leave.jadpo",
        r#"use desk/entities { Visit, VisitNotFound }

/// Deletes a visit.
action leave(visit_id: Visit.id) fails VisitNotFound -> Unit {
    attempt Visit.delete(visit_id)
}
"#,
    ),
    (
        "domains/desk/actions/drop_note.jadpo",
        r#"use desk/entities { Note, NoteNotFound }

/// Deletes a note.
action drop_note(note_id: Note.id) fails NoteNotFound -> Unit {
    attempt Note.delete(note_id)
}
"#,
    ),
    (
        "domains/desk/actions/remove_owner.jadpo",
        r#"use desk/entities { Owner, OwnerNotFound }

/// Removes an owner, with their folders and what is in them.
action remove_owner(owner_id: Owner.id) fails OwnerNotFound -> Unit {
    attempt Owner.delete(owner_id)
}
"#,
    ),
    (
        "domains/desk/actions/forget.jadpo",
        r#"use desk/entities { Owner, OwnerNotFound }

/// Erases an owner.
action forget(owner_id: Owner.id) fails OwnerNotFound -> Unit {
    attempt Owner.erase(owner_id)
}
"#,
    ),
    (
        "domains/desk/actions/keep_receipt.jadpo",
        r#"use app { scans }
use desk/entities { Receipt }
use desk/failures { NoRoom }
use desk/types { Name }

/// Keeps a receipt, its scan put in the store first.
action keep_receipt(line: Name) fails NoRoom -> Receipt {
    var scan: File = attempt scans.put(encoding.to_utf8(line), FileType.csv) {
        storage_full: NoRoom
    }
    return Receipt.create {
        set: {
            scan: scan
            note: line
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/open_account.jadpo",
        r#"use desk/entities { Account }

/// Opens an account with no password yet.
action open_account(handle: Account.handle) -> Account {
    return Account.create {
        set: {
            handle: handle
            password_hash: none
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/set_password.jadpo",
        r#"use desk/entities { Account, AccountNotFound }

/// Keeps the hash of an account's new password.
action set_password(account_id: Account.id, password: Password) fails AccountNotFound -> Account {
    return attempt Account.update(account_id) {
        set: {
            password_hash: crypto.hash_password(password)
        }
    }
}
"#,
    ),
    (
        "domains/desk/actions/remove_owner.test.jadpo",
        r#"use desk/entities { Folder, Note, Owner, Review }
use desk/actions { add_folder, add_owner, drop_note, forget, write_note, write_review }

test "a delete's cascade keeps an entry for each record it changes, however deep" {
    var ida: Owner = add_owner("ida")
    var folder: Folder = attempt add_folder(ida.id, none, "home")
    var inner: Folder = attempt add_folder(ida.id, folder.id, "letters")
    var note: Note = attempt write_note(inner.id, "call back")
    var review: Review = attempt write_review(ida.id, "Ida", 4)
    attempt remove_owner(ida.id)
    var notes: Page<AuditEntry> = Note.history(note.id)
    assert list.map(notes.items, entry -> entry.change) == [AuditChange.deleted, AuditChange.created]
    assert list.map(notes.items, entry -> entry.action) == ["remove_owner", "write_note"]
    assert list.map(notes.items, entry -> entry.cause_entity) == ["Owner", none]
    assert list.map(notes.items, entry -> entry.cause_id) == [ida.id, none]
    assert list.map(notes.items, entry -> list.map(entry.fields, change -> change.before)) == [[text.from(inner.id), "call back"], [none, none]]
    var reviews: Page<AuditEntry> = Review.history(review.id)
    assert list.map(reviews.items, entry -> entry.change) == [AuditChange.updated, AuditChange.created]
    assert list.map(reviews.items, entry -> list.map(entry.fields, change -> change.field)) == [["owner_id"], ["owner_id", "signed", "stars"]]
    var cleared: List<AuditEntry> = list.keep_first(reviews.items, 1)
    assert list.map(cleared, entry -> list.map(entry.fields, change -> change.before)) == [[text.from(ida.id)]]
    assert list.map(cleared, entry -> list.map(entry.fields, change -> change.after)) == [[none]]
    assert list.map(reviews.items, entry -> entry.cause_id) == [ida.id, none]
}

test "erasing an owner keeps a review's history without them" {
    var ida: Owner = add_owner("ida")
    var folder: Folder = attempt add_folder(ida.id, none, "home")
    var note: Note = attempt write_note(folder.id, "call back")
    var review: Review = attempt write_review(ida.id, "Ida", 4)
    attempt forget(ida.id)
    var reviews: Page<AuditEntry> = Review.history(review.id)
    assert list.map(reviews.items, entry -> entry.change) == [AuditChange.created]
    assert list.map(reviews.items, entry -> list.map(entry.fields, change -> change.field)) == [["owner_id", "signed", "stars"]]
    assert list.map(reviews.items, entry -> list.map(list.keep_first(entry.fields, 1), change -> change.after)) == [["<erased>"]]
    assert list.map(reviews.items, entry -> list.map(list.keep_last(entry.fields, 1), change -> change.after)) == [["4"]]
    var notes: Page<AuditEntry> = Note.history(note.id)
    assert notes.items == []
}

test "a person's note deleted in code keeps its history" {
    var ida: Owner = add_owner("ida")
    var folder: Folder = attempt add_folder(ida.id, none, "home")
    var note: Note = attempt write_note(folder.id, "call back")
    attempt drop_note(note.id)
    var notes: Page<AuditEntry> = Note.history(note.id)
    assert list.map(notes.items, entry -> entry.change) == [AuditChange.deleted, AuditChange.created]
    assert list.map(notes.items, entry -> entry.cause_id) == [none, none]
}
"#,
    ),
    (
        "domains/desk/actions/keep_receipt.test.jadpo",
        r#"use desk/entities { Account, Receipt }
use desk/actions { open_account, set_password }

test "a file is kept in a history as its id, name, size and digest" {
    var receipt: Receipt = attempt keep_receipt("tea,2.40")
    var page: Page<AuditEntry> = Receipt.history(receipt.id)
    var kept: List<Text?> = list.map(list.filter(list.flatten(list.map(page.items, entry -> entry.fields)), change -> change.field == "scan"), change -> change.after)
    assert list.count(kept) == 1
    assert list.all(
        kept,
        after -> match after {
            some(scan) -> text.starts_with(scan, "{\"id\":\"") and text.contains(scan, "\"name\":null") and text.contains(scan, "\"size\":8") and text.contains(scan, "\"digest\":\"") and not text.contains(scan, "scans") and not text.contains(scan, "\"key\"")
            none -> false
        }
    )
}

test "a password's hash is kept as changed, never as itself" {
    var account: Account = open_account("ida")
    attempt set_password(account.id, "correct horse battery staple")
    var page: Page<AuditEntry> = Account.history(account.id)
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.field)) == [["password_hash"], ["handle"]]
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.after)) == [[none], ["ida"]]
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.before)) == [[none], [none]]
}
"#,
    ),
];

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("audit-b16-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files() {
        write(&root, &path, &text);
    }
    for args in [&["records", "update"][..], &["migrate", "new", "initial"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    root
}

#[test]
fn what_an_audit_trail_keeps_passes_its_tests() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("tests");
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("5 passed"), "{}", tested.stdout);
}

/// 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const DAY: i64 = 24 * 3_600_000;

/// Runs `action` with `args` on `host`'s clock, with no caller.
async fn call(program: &Program, host: &Harness, action: &str, args: Vec<Value>) -> Value {
    let id = program.plan().find(action).expect("the action");
    let mut ctx = host.ctx(program);
    match program.run(&mut ctx, id, args).await {
        Outcome::Value(value) => value,
        other => panic!("{action}: expected a value, got {other:?}"),
    }
}

fn id_of(value: &Value) -> Value {
    match value {
        Value::Record(record) => record.get("id").cloned().expect("an id"),
        other => panic!("not a record: {other:?}"),
    }
}

/// The text in each row's first column, sorted, since the entries one
/// clock's runs write come in no fixed order.
async fn texts(host: &Harness, sql: &str) -> Vec<String> {
    let mut out: Vec<String> = host
        .rows(sql)
        .await
        .into_iter()
        .map(|row| match &row[0] {
            SqlValue::Text(text) => text.clone(),
            SqlValue::Null(_) => "none".to_string(),
            other => panic!("not text: {other:?}"),
        })
        .collect();
    out.sort();
    out
}

/// `expected`, sorted, as [`texts`] gives rows.
fn sorted(mut expected: Vec<String>) -> Vec<String> {
    expected.sort();
    expected
}

/// Each `entity` entry's changes, as `change cause: field=before>after
/// ...`, each value `-` where there is none and a hash as `#`, a copy
/// kept with the `since:` it was kept under marked `@`.
fn changes(entity: &str) -> String {
    format!(
        "SELECT \"change\" || ' ' || COALESCE(\"cause_entity\", '-') || ': ' || COALESCE((SELECT string_agg((\"c\"->>'field') || '=' || COALESCE(CASE WHEN \"c\"->>'before' LIKE 'hmac-sha256:%' THEN '#' ELSE \"c\"->>'before' END, '-') || '>' || COALESCE(CASE WHEN \"c\"->>'after' LIKE 'hmac-sha256:%' THEN '#' ELSE \"c\"->>'after' END, '-') || CASE WHEN \"c\" ? 'since' THEN '@' ELSE '' END, ' ' ORDER BY \"n\") FROM jsonb_array_elements(\"changes\") WITH ORDINALITY AS \"e\"(\"c\", \"n\")), '') FROM \"jadpo_audit\" WHERE \"entity\" = '{entity}' ORDER BY \"at\", \"record_id\", \"seq\""
    )
}

/// Each `entity` entry's copy of `field` holding a value, given a keyed
/// hash where it has none: a process's own key is drawn once, and a host
/// with nothing to draw it from leaves a marked value out, so the rows are
/// the same whichever test drew it first.
async fn hashed(host: &Harness, entity: &str, field: &str) {
    host.rows(&format!(
        "UPDATE \"jadpo_audit\" SET \"changes\" = (SELECT jsonb_agg(CASE WHEN \"c\"->>'field' = '{field}' AND jsonb_typeof(\"c\"->'after') = 'null' THEN \"c\" || '{{\"after\": \"hmac-sha256:00\"}}'::jsonb ELSE \"c\" END ORDER BY \"n\") FROM jsonb_array_elements(\"changes\") WITH ORDINALITY AS \"e\"(\"c\", \"n\")) WHERE \"entity\" = '{entity}' AND \"change\" = 'created' RETURNING \"seq\""
    ))
    .await;
}

#[test]
fn a_cascade_an_erasure_and_a_fields_retention_leave_their_rows() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("rows");
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let host = Harness::postgres(&url).at(T0).random_from(0);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        // An owner removed in code: their note's entry names the delete,
        // and their review's reference, cleared, is an entry of its own.
        let ida = call(&program, &host, "add_owner", vec![Value::text("ida")]).await;
        let folder = call(
            &program,
            &host,
            "add_folder",
            vec![id_of(&ida), Value::None, Value::text("home")],
        )
        .await;
        call(
            &program,
            &host,
            "write_note",
            vec![id_of(&folder), Value::text("call back")],
        )
        .await;
        call(
            &program,
            &host,
            "write_review",
            vec![id_of(&ida), Value::text("Ida"), Value::Int(4)],
        )
        .await;
        hashed(&host, "Review", "signed").await;
        call(&program, &host, "remove_owner", vec![id_of(&ida)]).await;
        let text_of = |value: Value| match value {
            Value::Uuid(id) => id.to_string(),
            other => panic!("not an id: {other:?}"),
        };
        let ida_id = text_of(id_of(&ida));
        let folder_id = text_of(id_of(&folder));
        assert_eq!(
            texts(&host, &changes("Note")).await,
            sorted(vec![
                format!("created -: folder_id=->{folder_id} body=->call back"),
                format!("deleted Owner: folder_id={folder_id}>- body=call back>-"),
            ])
        );
        assert_eq!(
            texts(&host, &changes("Review")).await,
            sorted(vec![
                format!("created -: owner_id=->{ida_id} signed=-># stars=->4"),
                format!("updated Owner: owner_id={ida_id}>-"),
            ])
        );
        assert_eq!(
            texts(
                &host,
                "SELECT DISTINCT \"cause_id\"::text FROM \"jadpo_audit\" WHERE \"cause_id\" IS NOT NULL"
            )
            .await,
            std::slice::from_ref(&ida_id)
        );
        // An owner erased: what was theirs in the review's history is
        // erased, and nothing else of it changes; no entry is added.
        let jo = call(&program, &host, "add_owner", vec![Value::text("jo")]).await;
        call(
            &program,
            &host,
            "write_review",
            vec![id_of(&jo), Value::text("Jo"), Value::Int(5)],
        )
        .await;
        hashed(&host, "Review", "signed").await;
        call(&program, &host, "forget", vec![id_of(&jo)]).await;
        assert_eq!(
            texts(&host, &changes("Review")).await,
            sorted(vec![
                format!("created -: owner_id=->{ida_id} signed=-># stars=->4"),
                format!("updated Owner: owner_id={ida_id}>-"),
                "created -: owner_id=-><erased> signed=-><erased> stars=->5".to_string(),
            ])
        );
        // A visit's address is copied with the `since:` it was kept
        // under, and blanked on the field's schedule: on a visit still
        // there, with its value, and on one deleted since.
        let kim = call(&program, &host, "add_owner", vec![Value::text("kim")]).await;
        call(
            &program,
            &host,
            "log_visit",
            vec![id_of(&kim), Value::text("192.0.2.1")],
        )
        .await;
        let gone = call(
            &program,
            &host,
            "log_visit",
            vec![id_of(&kim), Value::text("192.0.2.2")],
        )
        .await;
        hashed(&host, "Visit", "address").await;
        call(&program, &host, "leave", vec![id_of(&gone)]).await;
        let started = |row: &str| {
            row.split(' ')
                .find(|part| part.starts_with("started_at="))
                .map(str::to_string)
                .unwrap_or_default()
        };
        let before: Vec<String> = texts(&host, &changes("Visit")).await;
        assert_eq!(before.len(), 3, "{before:?}");
        let created: Vec<&String> = before.iter().filter(|row| row.starts_with("created -: owner_id=")).collect();
        assert_eq!(created.len(), 2, "{before:?}");
        assert!(created.iter().all(|row| row.contains(" address=->#@ ")), "{before:?}");
        assert!(before[2].starts_with("deleted -: ") && before[2].contains(" address=") && before[2].contains(">-@ "), "{before:?}");
        let started_at = started(&before[0]);
        let started_plans = program.started();
        let plans = program.runtime_plan().purges_of("Visit", started_plans);
        let kinds: Vec<String> = plans.iter().map(|(plan, _)| plan.what()).collect();
        assert_eq!(
            kinds,
            [
                "the retention of `Visit.address`",
                "the retention of `Visit.address` in its history",
                "the retention of `Visit`'s history",
            ]
        );
        // Not yet due.
        let early = jadpo_runtime::purge_all(&host, &plans, T0 + 29 * DAY, jadpo_runtime::PURGE_BATCHES)
            .await
            .expect("purge");
        assert_eq!(early.removed(), 0);
        assert_eq!(texts(&host, &changes("Visit")).await, before);
        let due = jadpo_runtime::purge_all(&host, &plans, T0 + 31 * DAY, jadpo_runtime::PURGE_BATCHES)
            .await
            .expect("purge");
        assert!(due.finished);
        let after: Vec<String> = texts(&host, &changes("Visit")).await;
        assert_eq!(after.len(), 3, "{after:?}");
        for (row, was) in after.iter().zip(&before) {
            assert!(row.contains(" address=->- "), "{after:?}");
            assert!(!row.contains('@'), "{after:?}");
            assert_eq!(started(row), started(was), "{after:?}");
        }
        assert!(!started_at.is_empty());
        assert_eq!(
            texts(
                &host,
                "SELECT COALESCE(\"address\", 'none') FROM \"visit\""
            )
            .await,
            ["none"]
        );
    });
    drop(host);
    databases.release(copy, false);
}
