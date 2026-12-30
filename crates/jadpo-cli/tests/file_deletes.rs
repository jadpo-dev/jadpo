//! Deleting a file's bytes against live PostgreSQL (area 16, "Deleting and
//! erasing" and "Writing a file your app makes: `put`"; chunk B3): a
//! bakery keeps its suppliers' price sheets, each a `File` in the
//! `sheets` store, and the bytes go once no record holds them:
//!
//! - deleting a sheet, clearing its field or replacing its file deletes
//!   the bytes it held once the change commits, through the generated
//!   subscriber `files sheets`, and never before;
//! - a supplier's sheets, which cascade from it, go with it;
//! - bytes two sheets hold stay until the last of them lets go;
//! - bytes a put kept that no record ever holds are kept for a day, then
//!   deleted by the tick;
//! - a commit whose delivery was lost leaves its event in the outbox, and
//!   the tick's sweep deletes the bytes;
//! - a file whose bytes are gone can't be kept in a record again.
//!
//! Its tests run interpreted through `jadpo test` here, and compiled with
//! the interpreter's records, the bytes each store of files keeps
//! among them, in the gate's compiled step (`compiled.rs`, "a file's
//! bytes deleted"). The rows and bytes are read here after runs through
//! the interpreter.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::Output;
use jadpo_host_native::Runtime;
use jadpo_interp::{Program, on_large_stack};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::files::MemoryFiles;
use jadpo_runtime::runner::{Deferred, run_deferred};
use jadpo_runtime::schedules::tick;
use jadpo_runtime::{Executor, Host, Outcome, SqlValue};
use jadpo_test::host::Harness;
use jadpo_value::Value;

use crate::support::cli::Jadpo;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default().dated().test_database().run(cwd, args)
}

/// The bakery's suppliers and their price sheets, an action for each way
/// a sheet's bytes are let go of, and the tests every executor runs.
pub(crate) fn files() -> Vec<(String, String)> {
    let action = |name: &str, uses: &str, signature: &str, body: &str| {
        (
            format!("domains/bakery/actions/{name}.jadpo"),
            format!("{uses}\n\n/// {name}.\naction {name}{signature} {{\n{body}}}\n"),
        )
    };
    let put = "    var sheet: File = attempt sheets.put(encoding.to_utf8(sheet_text), FileType.csv) {\n        storage_full: SheetNotKept\n    }\n";
    let mut files: Vec<(String, String)> = vec![
        (
            "app.jadpo".to_string(),
            "application {\n    connections: {\n        sheets: {\n            driver: Driver.disk\n            path: \"/var/lib/bakery/sheets\"\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/types/sheet_text.jadpo".to_string(),
            "/// A price sheet as a supplier sends it.\ntype SheetText = Text {\n    min_length: 1\n    max_length: 100000\n}\n".to_string(),
        ),
        (
            "domains/bakery/types/supplier_name.jadpo".to_string(),
            "/// Who sends price sheets.\ntype SupplierName = Text {\n    min_length: 1\n    max_length: 80\n}\n".to_string(),
        ),
        (
            "domains/bakery/failures/sheet_not_kept.jadpo".to_string(),
            "/// The sheets store had no room for a sheet.\ntype SheetNotKept = Failure {\n    kind: FailureKind.unavailable\n    message: \"There was no room to keep the sheet.\"\n}\n".to_string(),
        ),
        (
            "domains/bakery/entities/supplier.jadpo".to_string(),
            "use bakery/types { SupplierName }\n\n/// Someone who sends the bakery price sheets.\nentity Supplier {\n    id: Uuid\n    name: SupplierName\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        delete: [Access.public]\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/entities/price_sheet.jadpo".to_string(),
            "use bakery/entities { Supplier }\n\n/// A supplier's price sheet, kept as it was sent, which goes with\n/// its supplier.\nentity PriceSheet {\n    id: Uuid\n    supplier_id: Supplier.id {\n        on_delete: OnDelete.cascade\n    }\n    sheet: File? {\n        store: sheets\n        max_size: 1mb\n        types: [FileType.csv]\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n        delete: [Access.public]\n    }\n}\n".to_string(),
        ),
    ];
    files.extend([
        action(
            "add_supplier",
            "use bakery/entities { Supplier }\nuse bakery/types { SupplierName }",
            "(name: SupplierName) -> Supplier",
            "    return Supplier.create {\n        set: {\n            name: name\n        }\n    }\n",
        ),
        (
            "domains/bakery/actions/keep_sheet.jadpo".to_string(),
            format!("use app {{ sheets }}\nuse bakery/entities {{ PriceSheet, Supplier, SupplierNotFound }}\nuse bakery/types {{ SheetText }}\nuse bakery/failures {{ SheetNotKept }}\n\n/// Keeps a supplier's sheet: one whose supplier has gone is put but\n/// held by no record.\ndecline step.late_failure: \"A sheet no record holds is deleted after a day\"\naction keep_sheet(supplier_id: Supplier.id, sheet_text: SheetText) fails SheetNotKept, SupplierNotFound -> PriceSheet {{\n{put}    return attempt PriceSheet.create {{\n        set: {{\n            supplier_id: supplier_id\n            sheet: sheet\n        }}\n    }}\n}}\n"),
        ),
        action(
            "forget_sheet",
            "use bakery/entities { PriceSheet, PriceSheetNotFound }",
            "(sheet_id: PriceSheet.id) fails PriceSheetNotFound -> Unit",
            "    attempt PriceSheet.delete(sheet_id)\n",
        ),
        action(
            "clear_sheet",
            "use bakery/entities { PriceSheet, PriceSheetNotFound }",
            "(sheet_id: PriceSheet.id) fails PriceSheetNotFound -> PriceSheet",
            "    return attempt PriceSheet.update(sheet_id) {\n        set: {\n            sheet: none\n        }\n    }\n",
        ),
        action(
            "replace_sheet",
            "use app { sheets }\nuse bakery/entities { PriceSheet, PriceSheetNotFound }\nuse bakery/types { SheetText }\nuse bakery/failures { SheetNotKept }",
            "(sheet_id: PriceSheet.id, sheet_text: SheetText) fails SheetNotKept, PriceSheetNotFound -> PriceSheet",
            &format!("    var kept: PriceSheet = attempt PriceSheet.get(sheet_id)\n{put}    return PriceSheet.update(kept) {{\n        set: {{\n            sheet: sheet\n        }}\n    }}\n"),
        ),
        action(
            "copy_sheet",
            "use bakery/entities { PriceSheet }",
            "(from: PriceSheet) -> PriceSheet",
            "    return PriceSheet.create {\n        set: {\n            supplier_id: from.supplier_id\n            sheet: from.sheet\n        }\n    }\n",
        ),
        action(
            "drop_supplier",
            "use bakery/entities { Supplier, SupplierNotFound }",
            "(supplier_id: Supplier.id) fails SupplierNotFound -> Unit",
            "    attempt Supplier.delete(supplier_id)\n",
        ),
    ]);
    files.push((
        "domains/bakery/actions/keep_sheet.test.jadpo".to_string(),
        TESTS.to_string(),
    ));
    files
}

/// What every executor runs: each way a sheet's bytes go, the records and
/// bytes left compared both ways.
const TESTS: &str = r#"use bakery/actions { add_supplier, clear_sheet, copy_sheet, drop_supplier, forget_sheet, replace_sheet }
use bakery/entities { PriceSheet, PriceSheetNotFound, Supplier, SupplierNotFound }

test "deleting a sheet deletes its bytes" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    attempt forget_sheet(kept.id)
    assert PriceSheet.get(kept.id) fails PriceSheetNotFound
}

test "clearing a sheet deletes its bytes" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var cleared: PriceSheet = attempt clear_sheet(kept.id)
    assert cleared.sheet == none
}

test "replacing a sheet deletes the bytes it held" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var replaced: PriceSheet = attempt replace_sheet(kept.id, "rye,2.40")
    assert replaced.id == kept.id
}

test "bytes two sheets hold stay until the last lets go" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var copied: PriceSheet = copy_sheet(kept)
    attempt forget_sheet(kept.id)
    var still: PriceSheet = attempt PriceSheet.get(copied.id)
    assert still.id == copied.id
}

test "a supplier's sheets go with them" {
    var millers: Supplier = add_supplier("Millers")
    var first: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var second: PriceSheet = attempt keep_sheet(millers.id, "rye,2.40")
    attempt drop_supplier(millers.id)
    assert PriceSheet.get(first.id) fails PriceSheetNotFound
    assert PriceSheet.get(second.id) fails PriceSheetNotFound
}

test "bytes no record holds are kept for a day" {
    var millers: Supplier = add_supplier("Millers")
    attempt drop_supplier(millers.id)
    assert keep_sheet(millers.id, "flour,1.20") fails SupplierNotFound
}
"#;

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("file-deletes-b3-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files() {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    root
}

#[test]
fn file_deletes_pass_their_tests() {
    let root = project("tests");
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("6 passed"), "{}", tested.stdout);
}

/// The migration that starts a store's record of held files makes the
/// table, the function counting a file's holders and a trigger on each
/// table with a `File` column.
#[test]
fn the_migration_counts_each_files_holders() {
    let root = project("migration");
    let migrations = root.join("database/migrations");
    let folder = fs::read_dir(&migrations)
        .expect("migrations")
        .filter_map(Result::ok)
        .next()
        .expect("one migration")
        .path();
    let sql = fs::read_to_string(folder.join("postgres.sql")).expect("its sql");
    assert!(sql.contains("CREATE TABLE \"jadpo_files\""), "{sql}");
    assert!(
        sql.contains("CREATE OR REPLACE FUNCTION \"jadpo_files_held\"()"),
        "{sql}"
    );
    assert!(
        sql.contains("CREATE TRIGGER \"jadpo_files\" AFTER INSERT OR UPDATE OF \"sheet\" OR DELETE ON \"price_sheet\" FOR EACH ROW EXECUTE FUNCTION \"jadpo_files_held\"('sheet')"),
        "{sql}"
    );
    // Neither the supplier's table, which holds no file, nor a new
    // table's stored rows, of which it has none, are counted.
    assert!(!sql.contains("ON \"supplier\""), "{sql}");
    assert!(!sql.contains("count(*)"), "{sql}");
}

/// 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

fn load(name: &str) -> Option<Loaded> {
    let root = project(name);
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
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

/// The harness, the store of files in memory and a host giving it.
struct Bakery {
    harness: Harness,
    files: Rc<MemoryFiles>,
}

impl Bakery {
    fn new(url: &str) -> Bakery {
        Bakery {
            harness: Harness::postgres(url).at(T0).random_from(0),
            files: Rc::new(MemoryFiles::new()),
        }
    }

    fn host(&self) -> Faked<&Harness> {
        Faked::new(&self.harness).with("sheets", Rc::clone(&self.files) as Rc<dyn Capability>)
    }

    /// The keys the store of files holds bytes under.
    fn kept(&self) -> Vec<String> {
        self.files.keys()
    }

    /// Each file's holders in the record of held files, by key.
    async fn holders(&self) -> Vec<(String, i32)> {
        self.harness
            .rows("SELECT \"key\", \"holders\" FROM \"jadpo_files\" ORDER BY \"key\"")
            .await
            .into_iter()
            .map(|row| match row.as_slice() {
                [SqlValue::Text(key), SqlValue::Int4(holders)] => (key.clone(), *holders),
                other => panic!("not a file: {other:?}"),
            })
            .collect()
    }
}

/// Runs `action` with `args` on `host`, giving what it gave and the work
/// it left for after its response.
async fn call(
    program: &Program,
    bakery: &Bakery,
    host: &dyn Host,
    action: &str,
    args: Vec<Value>,
) -> (Outcome, Vec<Deferred>) {
    let id = program.plan().find(action).expect("the action");
    let mut ctx = bakery.harness.ctx_on(program, host);
    let outcome = program.run(&mut ctx, id, args).await;
    (outcome, ctx.take_deferred())
}

/// What `action` gave, which must be a value, once the work it left has
/// run.
async fn done(
    program: &Program,
    bakery: &Bakery,
    host: &dyn Host,
    action: &str,
    args: Vec<Value>,
) -> Value {
    let (outcome, work) = call(program, bakery, host, action, args).await;
    run_deferred(program, host, work).await;
    match outcome {
        Outcome::Value(value) => value,
        other => panic!("{action}: expected a value, got {other:?}"),
    }
}

fn field(value: &Value, name: &str) -> Value {
    match value {
        Value::Record(record) => record.get(name).cloned().expect(name),
        other => panic!("not a record: {other:?}"),
    }
}

fn key_of(sheet: &Value) -> String {
    match field(&field(sheet, "sheet"), "key") {
        Value::Text(key) => key.to_string(),
        other => panic!("not a key: {other:?}"),
    }
}

/// Deleting, clearing and replacing each delete the bytes the sheet held
/// once the change commits, and a supplier's sheets go with it; bytes
/// another sheet holds stay until it lets go too. Each file's record says
/// its bytes are gone, and the bytes another holds, kept.
#[test]
fn bytes_go_once_no_record_holds_them() {
    let Some(loaded) = load("held") else {
        return;
    };
    let program = &loaded.program;
    let bakery = Bakery::new(&loaded.url);
    let host = bakery.host();
    Runtime::new().expect("runtime").block_on(async {
        let millers = done(program, &bakery, &host, "add_supplier", vec![Value::text("Millers")]).await;
        let millers_id = field(&millers, "id");
        let keep = |text: &str| {
            done(
                program,
                &bakery,
                &host,
                "keep_sheet",
                vec![millers_id.clone(), Value::text(text)],
            )
        };
        let deleted = keep("flour,1.20").await;
        let cleared = keep("rye,2.40").await;
        let replaced = keep("spelt,3.10").await;
        let shared = keep("oats,0.90").await;
        assert_eq!(bakery.kept().len(), 4);

        // Deleted: its delivery deletes the bytes, but only once the
        // delete has committed.
        let (outcome, work) = call(
            program,
            &bakery,
            &host,
            "forget_sheet",
            vec![field(&deleted, "id")],
        )
        .await;
        assert!(matches!(outcome, Outcome::Value(_)), "{outcome:?}");
        assert!(bakery.kept().contains(&key_of(&deleted)), "not before its delivery");
        assert!(!work.is_empty(), "the delete leaves its delivery");
        run_deferred(program, &host, work).await;
        assert!(!bakery.kept().contains(&key_of(&deleted)));

        done(program, &bakery, &host, "clear_sheet", vec![field(&cleared, "id")]).await;
        assert!(!bakery.kept().contains(&key_of(&cleared)));

        let renewed = done(
            program,
            &bakery,
            &host,
            "replace_sheet",
            vec![field(&replaced, "id"), Value::text("spelt,3.30")],
        )
        .await;
        assert!(!bakery.kept().contains(&key_of(&replaced)));
        assert!(bakery.kept().contains(&key_of(&renewed)));

        // Two sheets hold the same bytes: they stay until both let go.
        let copy = done(program, &bakery, &host, "copy_sheet", vec![shared.clone()]).await;
        assert_eq!(key_of(&copy), key_of(&shared));
        done(program, &bakery, &host, "forget_sheet", vec![field(&shared, "id")]).await;
        assert!(bakery.kept().contains(&key_of(&shared)), "the copy still holds them");
        done(program, &bakery, &host, "forget_sheet", vec![field(&copy, "id")]).await;
        assert!(!bakery.kept().contains(&key_of(&shared)));

        // The supplier's sheets cascade from it, and their bytes go too.
        assert_eq!(bakery.kept(), [key_of(&renewed)]);
        done(program, &bakery, &host, "drop_supplier", vec![millers_id.clone()]).await;
        assert!(bakery.kept().is_empty(), "{:?}", bakery.kept());

        let mut expected: Vec<(String, i32)> = [&deleted, &cleared, &replaced, &shared, &renewed]
            .into_iter()
            .map(|sheet| (key_of(sheet), -2))
            .collect();
        expected.sort();
        assert_eq!(bakery.holders().await, expected);
        // Each by its own event to the generated subscriber, delivered.
        let delivered = bakery
            .harness
            .count(
                "SELECT count(*) FROM \"jadpo_deliveries\" WHERE \"subscriber\" = 'files sheets' AND \"status\" = 'succeeded'",
            )
            .await;
        assert_eq!(delivered, 5);
    });
}

/// Bytes a put kept that no record holds are kept for a day, then the
/// tick deletes them; bytes a record holds the tick leaves.
#[test]
fn bytes_no_record_holds_go_after_a_day() {
    let Some(loaded) = load("unheld") else {
        return;
    };
    let program = &loaded.program;
    let bakery = Bakery::new(&loaded.url);
    let host = bakery.host();
    Runtime::new().expect("runtime").block_on(async {
        let millers = done(
            program,
            &bakery,
            &host,
            "add_supplier",
            vec![Value::text("Millers")],
        )
        .await;
        let held = done(
            program,
            &bakery,
            &host,
            "keep_sheet",
            vec![field(&millers, "id"), Value::text("flour,1.20")],
        )
        .await;
        // A put whose action then fails: no record holds its bytes.
        let gone = done(
            program,
            &bakery,
            &host,
            "add_supplier",
            vec![Value::text("Gone")],
        )
        .await;
        done(
            program,
            &bakery,
            &host,
            "drop_supplier",
            vec![field(&gone, "id")],
        )
        .await;
        let (failed, _) = call(
            program,
            &bakery,
            &host,
            "keep_sheet",
            vec![field(&gone, "id"), Value::text("rye,2.40")],
        )
        .await;
        assert!(matches!(failed, Outcome::Failed(_)), "{failed:?}");
        assert_eq!(bakery.kept().len(), 2);
        let unheld = bakery
            .kept()
            .into_iter()
            .find(|key| *key != key_of(&held))
            .expect("the unheld bytes");
        assert!(bakery.holders().await.contains(&(unheld.clone(), 0)));

        bakery.harness.set_now(T0 + 23 * HOUR);
        let young = tick(program, &host, T0 + 23 * HOUR).await;
        assert_eq!(young.files, 0, "{young:?}");
        assert_eq!(bakery.kept().len(), 2);

        bakery.harness.set_now(T0 + DAY + MINUTE);
        let day = tick(program, &host, T0 + DAY + MINUTE).await;
        assert!(day.problems.is_empty(), "{:?}", day.problems);
        assert_eq!(day.files, 1, "{day:?}");
        assert_eq!(bakery.kept(), [key_of(&held)]);
        assert!(bakery.holders().await.contains(&(unheld, -2)));
        assert!(bakery.holders().await.contains(&(key_of(&held), 1)));
    });
}

/// A commit whose delivery never ran, as a crash after it leaves it,
/// leaves its event in the outbox: the tick's sweep deletes the bytes.
/// A file whose bytes are gone can't be kept in a record again.
#[test]
fn a_lost_delivery_is_swept_and_gone_bytes_are_never_held_again() {
    let Some(loaded) = load("lost") else {
        return;
    };
    let program = &loaded.program;
    let bakery = Bakery::new(&loaded.url);
    let host = bakery.host();
    Runtime::new().expect("runtime").block_on(async {
        let millers = done(
            program,
            &bakery,
            &host,
            "add_supplier",
            vec![Value::text("Millers")],
        )
        .await;
        let kept = done(
            program,
            &bakery,
            &host,
            "keep_sheet",
            vec![field(&millers, "id"), Value::text("flour,1.20")],
        )
        .await;
        // The delete commits, and its delivery is dropped.
        let (outcome, work) = call(
            program,
            &bakery,
            &host,
            "forget_sheet",
            vec![field(&kept, "id")],
        )
        .await;
        assert!(matches!(outcome, Outcome::Value(_)), "{outcome:?}");
        drop(work);
        assert!(bakery.kept().contains(&key_of(&kept)));
        assert!(bakery.holders().await.contains(&(key_of(&kept), -1)));

        bakery.harness.set_now(T0 + MINUTE);
        let swept = tick(program, &host, T0 + MINUTE).await;
        assert!(swept.problems.is_empty(), "{:?}", swept.problems);
        assert!(bakery.kept().is_empty(), "{:?}", bakery.kept());
        assert!(bakery.holders().await.contains(&(key_of(&kept), -2)));

        // Its `File`, kept in a record again: refused as a fault, and
        // nothing written.
        let (copied, _) = call(program, &bakery, &host, "copy_sheet", vec![kept.clone()]).await;
        assert!(matches!(copied, Outcome::Fault(_)), "{copied:?}");
        let sheets = bakery
            .harness
            .count("SELECT count(*) FROM \"price_sheet\"")
            .await;
        assert_eq!(sheets, 0);
    });
}

/// One store of files named from two databases (area 16, "Deleting and
/// erasing"; chunk B14): the bakery's sheets in `main`, and its archived
/// sheets in `archive`, each a `File` in `sheets`. Each database counts
/// its own records' holders, and a file's bytes go only once neither
/// holds it. Its tests run interpreted here, and compiled with the
/// interpreter's records in the gate's compiled step (`compiled.rs`, "a
/// file held from two databases").
pub(crate) fn two_database_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with(".test.jadpo"))
        .collect();
    for (path, text) in &mut files {
        if path == "app.jadpo" {
            *text = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        archive: {\n            driver: Driver.postgres\n        }\n        sheets: {\n            driver: Driver.disk\n            path: \"/var/lib/bakery/sheets\"\n        }\n    }\n    schedules: {\n        store: main\n    }\n}\n".to_string();
        }
    }
    files.extend([
        (
            "domains/bakery/entities/archived_sheet.jadpo".to_string(),
            "/// A sheet kept in the archive once its supplier stops sending it.\nentity ArchivedSheet {\n    id: Uuid\n    sheet: File? {\n        store: sheets\n        max_size: 1mb\n        types: [FileType.csv]\n    }\n\n    store: archive\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        delete: [Access.public]\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/archive_sheet.jadpo".to_string(),
            "use bakery/entities { ArchivedSheet, PriceSheet }\n\n/// Keeps a copy of a sheet's file in the archive.\naction archive_sheet(from: PriceSheet) -> ArchivedSheet {\n    return ArchivedSheet.create {\n        set: {\n            sheet: from.sheet\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/forget_archived.jadpo".to_string(),
            "use bakery/entities { ArchivedSheet, ArchivedSheetNotFound }\n\n/// Deletes an archived sheet.\naction forget_archived(archived_id: ArchivedSheet.id) fails ArchivedSheetNotFound -> Unit {\n    attempt ArchivedSheet.delete(archived_id)\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/restore_sheet.jadpo".to_string(),
            "use bakery/entities { ArchivedSheet, PriceSheet, Supplier, SupplierNotFound }\n\n/// Puts an archived sheet's file back on a supplier's sheet.\naction restore_sheet(archived: ArchivedSheet, supplier_id: Supplier.id) fails SupplierNotFound -> PriceSheet {\n    return attempt PriceSheet.create {\n        set: {\n            supplier_id: supplier_id\n            sheet: archived.sheet\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/archive_sheet.test.jadpo".to_string(),
            TWO_DATABASE_TESTS.to_string(),
        ),
    ]);
    files
}

/// What every executor runs over two databases: bytes `archive` still
/// holds stay once `main` lets go, so `main` may hold them again.
const TWO_DATABASE_TESTS: &str = r#"use bakery/actions { add_supplier, forget_archived, forget_sheet, keep_sheet, restore_sheet }
use bakery/entities { ArchivedSheet, PriceSheet, PriceSheetNotFound, Supplier }

test "bytes the archive holds stay once a sheet lets go" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var archived: ArchivedSheet = archive_sheet(kept)
    attempt forget_sheet(kept.id)
    assert PriceSheet.get(kept.id) fails PriceSheetNotFound
    var restored: PriceSheet = attempt restore_sheet(archived, millers.id)
    assert restored.sheet == archived.sheet
}

test "bytes go once both databases let go" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "rye,2.40")
    var archived: ArchivedSheet = archive_sheet(kept)
    attempt forget_archived(archived.id)
    attempt forget_sheet(kept.id)
    assert PriceSheet.get(kept.id) fails PriceSheetNotFound
}
"#;

fn two_database_project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("file-deletes-b14-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in two_database_files() {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    root
}

#[test]
fn a_store_of_files_held_from_two_databases_passes_its_tests() {
    let root = two_database_project("tests");
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    // Each database counts its own records' holders.
    let migrations = root.join("database/migrations");
    let folder = fs::read_dir(&migrations)
        .expect("migrations")
        .filter_map(Result::ok)
        .next()
        .expect("one migration")
        .path();
    for (store, table) in [("main", "price_sheet"), ("archive", "archived_sheet")] {
        let sql = fs::read_dir(&folder)
            .expect("its files")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .map(|path| fs::read_to_string(path).expect("its sql"))
            .find(|sql| sql.contains(&format!("CREATE TABLE \"{table}\"")))
            .unwrap_or_else(|| panic!("{store}'s sql"));
        assert!(
            sql.contains("CREATE TABLE \"jadpo_files\""),
            "{store}: {sql}"
        );
        assert!(
            sql.contains("FOR EACH ROW EXECUTE FUNCTION \"jadpo_files_held\"('sheet')"),
            "{store}: {sql}"
        );
    }
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("2 passed"), "{}", tested.stdout);
}

/// A host over each of the bakery's two databases, with the store of
/// files in memory; its clock and randomness a harness's.
struct TwoBakeries {
    clock: Harness,
    stores: std::collections::BTreeMap<String, jadpo_host_native::Postgres>,
    files: MemoryFiles,
}

impl Host for TwoBakeries {
    fn database(&self, store: &str) -> Option<&dyn jadpo_runtime::Database> {
        self.stores
            .get(store)
            .map(|store| store as &dyn jadpo_runtime::Database)
    }

    fn capability(&self, connection: &str) -> Option<&dyn Capability> {
        (connection == "sheets").then_some(&self.files as &dyn Capability)
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        self.clock.random(bytes)
    }

    fn now_ms(&self) -> Option<i64> {
        self.clock.now_ms()
    }
}

impl TwoBakeries {
    /// Runs `action` with `args`, and the work it left once it answered.
    async fn done(&self, program: &Program, action: &str, args: Vec<Value>) -> Value {
        let id = program.plan().find(action).expect("the action");
        let mut ctx = self.clock.ctx_on(program, self);
        let outcome = program.run(&mut ctx, id, args).await;
        let work = ctx.take_deferred();
        run_deferred(program, self, work).await;
        match outcome {
            Outcome::Value(value) => value,
            other => panic!("{action}: expected a value, got {other:?}"),
        }
    }

    /// Each file's holders in `store`'s record of held files, by key.
    async fn holders(&self, store: &str) -> Vec<(String, i32)> {
        use jadpo_runtime::Database;
        self.stores
            .get(store)
            .expect("a store")
            .query_once(
                "SELECT \"key\", \"holders\" FROM \"jadpo_files\" ORDER BY \"key\"",
                &[],
            )
            .await
            .expect("the record of held files")
            .into_iter()
            .map(|row| match row.as_slice() {
                [SqlValue::Text(key), SqlValue::Int4(holders)] => (key.clone(), *holders),
                other => panic!("not a file: {other:?}"),
            })
            .collect()
    }
}

/// Bytes `archive`'s record still holds stay once `main`'s sheet lets go,
/// and `main` takes back the mark it made, so a sheet there may hold them
/// again; once both let go, the bytes go and both record them gone.
#[test]
fn bytes_held_from_two_databases_go_once_neither_holds_them() {
    let root = two_database_project("held");
    if !jadpo_test::live() {
        return;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    // Asking one database whether it holds a file while the other's mark
    // is open must take no more connections than a worker is sure to have.
    let stores = jadpo_test::host::on_the_fewest_connections(
        jadpo_runtime::Executor::plan(&program),
        copy.stores
            .iter()
            .map(|(store, (_, url))| (store.as_str(), url.as_str())),
    );
    let (_, main) = copy.stores.get("main").expect("main");
    let bakery = TwoBakeries {
        clock: Harness::postgres(main).at(T0).random_from(0),
        stores,
        files: MemoryFiles::new(),
    };
    let program = &program;
    Runtime::new().expect("runtime").block_on(async {
        let millers = bakery
            .done(program, "add_supplier", vec![Value::text("Millers")])
            .await;
        let millers_id = field(&millers, "id");
        let kept = bakery
            .done(
                program,
                "keep_sheet",
                vec![millers_id.clone(), Value::text("flour,1.20")],
            )
            .await;
        let key = key_of(&kept);
        let archived = bakery
            .done(program, "archive_sheet", vec![kept.clone()])
            .await;
        assert_eq!(bakery.holders("main").await, [(key.clone(), 1)]);
        assert_eq!(bakery.holders("archive").await, [(key.clone(), 1)]);

        // `main` lets go: the archive still holds the bytes, so they stay
        // and `main`'s mark is taken back.
        bakery
            .done(program, "forget_sheet", vec![field(&kept, "id")])
            .await;
        assert_eq!(bakery.files.keys(), std::slice::from_ref(&key));
        assert_eq!(bakery.holders("main").await, []);
        assert_eq!(bakery.holders("archive").await, [(key.clone(), 1)]);

        // So `main` may hold them again, and let go again.
        let restored = bakery
            .done(
                program,
                "restore_sheet",
                vec![archived.clone(), millers_id.clone()],
            )
            .await;
        assert_eq!(key_of(&restored), key);
        assert_eq!(bakery.holders("main").await, [(key.clone(), 1)]);
        bakery
            .done(program, "forget_sheet", vec![field(&restored, "id")])
            .await;
        assert_eq!(bakery.files.keys(), std::slice::from_ref(&key));

        // The archive lets go too: the bytes go, gone in both records.
        bakery
            .done(program, "forget_archived", vec![field(&archived, "id")])
            .await;
        assert!(bakery.files.keys().is_empty(), "{:?}", bakery.files.keys());
        assert_eq!(bakery.holders("main").await, [(key.clone(), -2)]);
        assert_eq!(bakery.holders("archive").await, [(key.clone(), -2)]);

        // A sheet only `main` ever held goes as it would with one
        // database.
        let second = bakery
            .done(
                program,
                "keep_sheet",
                vec![millers_id.clone(), Value::text("rye,2.40")],
            )
            .await;
        let second_key = key_of(&second);
        bakery
            .done(program, "forget_sheet", vec![field(&second, "id")])
            .await;
        assert!(!bakery.files.keys().contains(&second_key));
        assert!(
            bakery
                .holders("main")
                .await
                .contains(&(second_key.clone(), -2))
        );
    });
}

/// A `File` held inside a structured value (area 16, "Deleting and
/// erasing"): the bakery's sheet bundles, each keeping sheets in a
/// `List<File>` and one on its cover, an object's field, beside the price
/// sheets whose `File` field names the same store. A file only a bundle
/// holds is held like any other: kept past a put's day, and deleted once
/// the list lets go of it or the bundle goes. Its tests run interpreted
/// here, and compiled with the interpreter's records in the gate's
/// compiled step (`compiled.rs`, "a file held inside a structured value").
pub(crate) fn nested_files() -> Vec<(String, String)> {
    let put = "    var sheet: File = attempt sheets.put(encoding.to_utf8(sheet_text), FileType.csv) {\n        storage_full: SheetNotKept\n    }\n";
    let mut files: Vec<(String, String)> = files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with(".test.jadpo"))
        .collect();
    // A second store of files, `notes`, that no `File` field names.
    for (path, text) in &mut files {
        if path == "app.jadpo" {
            *text = text.replace(
                "    }\n}\n",
                "        notes: {\n            driver: Driver.disk\n            path: \"/var/lib/bakery/notes\"\n        }\n    }\n}\n",
            );
        }
    }
    files.extend([
        (
            "domains/bakery/actions/keep_note.jadpo".to_string(),
            "use app { notes }\nuse bakery/entities { SheetBundle }\nuse bakery/types { SheetText }\nuse bakery/failures { SheetNotKept }\n\n/// Keeps a note, in a store no `File` field names, in a new bundle's list.\naction keep_note(note_text: SheetText) fails SheetNotKept -> SheetBundle {\n    var note: File = attempt notes.put(encoding.to_utf8(note_text), FileType.csv) {\n        storage_full: SheetNotKept\n    }\n    return SheetBundle.create {\n        set: {\n            sheets: [note]\n            cover: none\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/types/cover.jadpo".to_string(),
            "/// A bundle's cover: its title and the sheet on it.\ntype Cover = Object {\n    title: Text\n    sheet: File\n}\n".to_string(),
        ),
        (
            "domains/bakery/entities/sheet_bundle.jadpo".to_string(),
            "use bakery/types { Cover }\n\n/// Sheets kept together, in a list or on a cover.\nentity SheetBundle {\n    id: Uuid\n    sheets: List<File>\n    cover: Cover?\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n        delete: [Access.public]\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/keep_listed.jadpo".to_string(),
            format!("use app {{ sheets }}\nuse bakery/entities {{ SheetBundle }}\nuse bakery/types {{ SheetText }}\nuse bakery/failures {{ SheetNotKept }}\n\n/// Keeps a sheet in a new bundle's list.\naction keep_listed(sheet_text: SheetText) fails SheetNotKept -> SheetBundle {{\n{put}    return SheetBundle.create {{\n        set: {{\n            sheets: [sheet]\n            cover: none\n        }}\n    }}\n}}\n"),
        ),
        (
            "domains/bakery/actions/keep_covered.jadpo".to_string(),
            format!("use app {{ sheets }}\nuse bakery/entities {{ SheetBundle }}\nuse bakery/types {{ Cover, SheetText }}\nuse bakery/failures {{ SheetNotKept }}\n\n/// Keeps a sheet on a new bundle's cover.\naction keep_covered(sheet_text: SheetText) fails SheetNotKept -> SheetBundle {{\n{put}    return SheetBundle.create {{\n        set: {{\n            sheets: []\n            cover: Cover {{\n                title: \"Prices\"\n                sheet: sheet\n            }}\n        }}\n    }}\n}}\n"),
        ),
        (
            "domains/bakery/actions/empty_bundle.jadpo".to_string(),
            "use bakery/entities { SheetBundle, SheetBundleNotFound }\n\n/// Takes every sheet out of a bundle.\naction empty_bundle(bundle_id: SheetBundle.id) fails SheetBundleNotFound -> SheetBundle {\n    return attempt SheetBundle.update(bundle_id) {\n        set: {\n            sheets: []\n            cover: none\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/forget_bundle.jadpo".to_string(),
            "use bakery/entities { SheetBundle, SheetBundleNotFound }\n\n/// Deletes a bundle.\naction forget_bundle(bundle_id: SheetBundle.id) fails SheetBundleNotFound -> Unit {\n    attempt SheetBundle.delete(bundle_id)\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/keep_listed.test.jadpo".to_string(),
            NESTED_TESTS.to_string(),
        ),
    ]);
    files
}

/// What every executor runs: a file a bundle's list or cover holds stays
/// while it does, and goes once it lets go.
const NESTED_TESTS: &str = r#"use bakery/actions { empty_bundle, forget_bundle, keep_covered }
use bakery/entities { SheetBundle, SheetBundleNotFound }

test "a sheet only a bundle's list holds stays while it does" {
    var listed: SheetBundle = attempt keep_listed("flour,1.20")
    var kept: SheetBundle = attempt SheetBundle.get(listed.id)
    assert kept.sheets == listed.sheets
}

test "emptying a bundle's list deletes the sheet it held" {
    var listed: SheetBundle = attempt keep_listed("rye,2.40")
    var emptied: SheetBundle = attempt empty_bundle(listed.id)
    assert emptied.sheets == []
}

test "a sheet on a cover goes with its bundle" {
    var covered: SheetBundle = attempt keep_covered("spelt,3.10")
    attempt forget_bundle(covered.id)
    assert SheetBundle.get(covered.id) fails SheetBundleNotFound
}
"#;

fn nested_project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("file-deletes-nested-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in nested_files() {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    root
}

/// The bundles' table counts the files its list and cover hold, each
/// argument saying where in the value they are.
#[test]
fn a_file_held_inside_a_structured_value_passes_its_tests() {
    let root = nested_project("tests");
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let migrations = root.join("database/migrations");
    let folder = fs::read_dir(&migrations)
        .expect("migrations")
        .filter_map(Result::ok)
        .next()
        .expect("one migration")
        .path();
    let sql = fs::read_to_string(folder.join("postgres.sql")).expect("its sql");
    assert!(
        sql.contains(
            "CREATE OR REPLACE FUNCTION \"jadpo_files_within\"(held jsonb, at jsonb, types jsonb)"
        ),
        "{sql}"
    );
    assert!(
        sql.contains("CREATE TRIGGER \"jadpo_files\" AFTER INSERT OR UPDATE OF \"sheets\", \"cover\" OR DELETE ON \"sheet_bundle\" FOR EACH ROW EXECUTE FUNCTION \"jadpo_files_held\"('{\"column\":\"sheets\",\"at\":{\"items\":\"file\"}}', '{\"column\":\"cover\",\"at\":{\"named\":\"Cover\"},\"types\":{\"Cover\":{\"fields\":{\"sheet\":\"file\"}}}}')"),
        "{sql}"
    );
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("3 passed"), "{}", tested.stdout);
}

// A tick runs the interpreter, whose frames outgrow a test thread's 2 MiB,
// so the tests that tick use the stack a deployment's tick has.
#[test]
fn a_file_held_inside_a_structured_value_stays_until_it_lets_go() {
    on_large_stack(a_file_held_inside_a_structured_value_stays_until_it_lets_go_on_its_stack)
        .expect("a thread");
}

/// Bytes only a bundle's list or cover holds outlast a put's day, as
/// bytes a `File` field holds do; emptying the list lets go of its sheet,
/// and deleting the bundle of its cover's, and each one's bytes go. A
/// file of a store no `File` field names is never deleted.
fn a_file_held_inside_a_structured_value_stays_until_it_lets_go_on_its_stack() {
    let root = nested_project("held");
    if !jadpo_test::live() {
        return;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    let program = &program;
    let bakery = Bakery::new(&url);
    let notes = Rc::new(MemoryFiles::new());
    let host = bakery
        .host()
        .with("notes", Rc::clone(&notes) as Rc<dyn Capability>);
    Runtime::new().expect("runtime").block_on(async {
        let in_list = |bundle: &Value| match field(bundle, "sheets") {
            Value::List(items) => match items.first().map(|file| field(file, "key")) {
                Some(Value::Text(key)) => key.to_string(),
                other => panic!("not a key: {other:?}"),
            },
            other => panic!("not a list: {other:?}"),
        };
        let on_cover = |bundle: &Value| match field(&field(&field(bundle, "cover"), "sheet"), "key")
        {
            Value::Text(key) => key.to_string(),
            other => panic!("not a key: {other:?}"),
        };
        let listed = done(
            program,
            &bakery,
            &host,
            "keep_listed",
            vec![Value::text("flour,1.20")],
        )
        .await;
        let covered = done(
            program,
            &bakery,
            &host,
            "keep_covered",
            vec![Value::text("rye,2.40")],
        )
        .await;
        let (listed_key, covered_key) = (in_list(&listed), on_cover(&covered));
        let mut held = vec![(listed_key.clone(), 1), (covered_key.clone(), 1)];
        held.sort();
        assert_eq!(bakery.holders().await, held);

        // A day after their puts, the tick leaves them: the bundles hold
        // them.
        bakery.harness.set_now(T0 + DAY + MINUTE);
        let day = tick(program, &host, T0 + DAY + MINUTE).await;
        assert!(day.problems.is_empty(), "{:?}", day.problems);
        assert_eq!(day.files, 0, "{day:?}");
        let mut kept = vec![listed_key.clone(), covered_key.clone()];
        kept.sort();
        assert_eq!(bakery.kept(), kept);

        // Emptying the list lets go of its sheet: its bytes go once the
        // update commits.
        done(
            program,
            &bakery,
            &host,
            "empty_bundle",
            vec![field(&listed, "id")],
        )
        .await;
        assert_eq!(bakery.kept(), std::slice::from_ref(&covered_key));
        // Deleting the bundle lets go of its cover's.
        done(
            program,
            &bakery,
            &host,
            "forget_bundle",
            vec![field(&covered, "id")],
        )
        .await;
        assert!(bakery.kept().is_empty(), "{:?}", bakery.kept());
        let mut gone = vec![(listed_key, -2), (covered_key, -2)];
        gone.sort();
        assert_eq!(bakery.holders().await, gone.clone());

        // A note in `notes`, which no `File` field names: nothing deletes
        // its store's bytes, so letting go of it leaves them, with no row
        // and no delivery.
        let noted = done(
            program,
            &bakery,
            &host,
            "keep_note",
            vec![Value::text("oats,0.90")],
        )
        .await;
        let note_key = in_list(&noted);
        done(
            program,
            &bakery,
            &host,
            "empty_bundle",
            vec![field(&noted, "id")],
        )
        .await;
        assert_eq!(notes.keys(), [note_key]);
        assert_eq!(bakery.holders().await, gone);
        bakery.harness.set_now(T0 + 3 * DAY);
        let later = tick(program, &host, T0 + 3 * DAY).await;
        assert!(later.problems.is_empty(), "{:?}", later.problems);
        assert_eq!(later.files, 0, "{later:?}");
        let failed = bakery
            .harness
            .count("SELECT count(*) FROM \"jadpo_deliveries\" WHERE \"status\" <> 'succeeded'")
            .await;
        assert_eq!(failed, 0);
    });
}

/// A structured value's `File` in a database with no `File` field of its
/// own (area 16, "Deleting and erasing"): the bakery's sheets in `main`,
/// and in `archive` bundles keeping them only in a `List<File>`, which
/// names no store, so `archive` counts its records' holders of every
/// store of files. Its tests run interpreted here, and compiled with the
/// interpreter's records in the gate's compiled step (`compiled.rs`, "a
/// file a structured value holds in a second database").
pub(crate) fn nested_two_database_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = two_database_files()
        .into_iter()
        .filter(|(path, _)| {
            !path.ends_with(".test.jadpo")
                && !path.contains("archived_sheet")
                && !path.contains("archive_sheet")
                && !path.contains("forget_archived")
                && !path.contains("restore_sheet")
        })
        .collect();
    files.extend([
        (
            "domains/bakery/entities/archived_bundle.jadpo".to_string(),
            "/// Sheets kept together in the archive.\nentity ArchivedBundle {\n    id: Uuid\n    sheets: List<File>\n\n    store: archive\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        delete: [Access.public]\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/archive_bundle.jadpo".to_string(),
            "use bakery/entities { ArchivedBundle, PriceSheet }\n\n/// Keeps a copy of a sheet's file in an archived bundle.\naction archive_bundle(from: PriceSheet) -> ArchivedBundle {\n    var sheets: List<File> = match from.sheet {\n        some(sheet) -> [sheet]\n        none -> []\n    }\n    return ArchivedBundle.create {\n        set: {\n            sheets: sheets\n        }\n    }\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/forget_bundle.jadpo".to_string(),
            "use bakery/entities { ArchivedBundle, ArchivedBundleNotFound }\n\n/// Deletes an archived bundle.\naction forget_bundle(bundle_id: ArchivedBundle.id) fails ArchivedBundleNotFound -> Unit {\n    attempt ArchivedBundle.delete(bundle_id)\n}\n".to_string(),
        ),
        (
            "domains/bakery/actions/archive_bundle.test.jadpo".to_string(),
            NESTED_TWO_DATABASE_TESTS.to_string(),
        ),
    ]);
    files
}

/// What every executor runs over two databases: bytes an archived
/// bundle's list holds stay once `main` lets go.
const NESTED_TWO_DATABASE_TESTS: &str = r#"use bakery/actions { add_supplier, forget_bundle, forget_sheet, keep_sheet }
use bakery/entities { ArchivedBundle, PriceSheet, PriceSheetNotFound, Supplier }

test "bytes an archived bundle holds stay once a sheet lets go" {
    var millers: Supplier = add_supplier("Millers")
    var kept: PriceSheet = attempt keep_sheet(millers.id, "flour,1.20")
    var bundled: ArchivedBundle = archive_bundle(kept)
    attempt forget_sheet(kept.id)
    assert PriceSheet.get(kept.id) fails PriceSheetNotFound
    attempt forget_bundle(bundled.id)
}
"#;

#[test]
fn a_file_a_structured_value_holds_in_a_second_database_stays_until_it_lets_go() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("file-deletes-nested-b14");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in nested_two_database_files() {
        write(&root, &path, &text);
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("1 passed"), "{}", tested.stdout);
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let program = Program::load(&loaded.db, loaded.project).expect("the project checks");
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    // Asking one database whether it holds a file while the other's mark
    // is open must take no more connections than a worker is sure to have.
    let stores = jadpo_test::host::on_the_fewest_connections(
        jadpo_runtime::Executor::plan(&program),
        copy.stores
            .iter()
            .map(|(store, (_, url))| (store.as_str(), url.as_str())),
    );
    let (_, main) = copy.stores.get("main").expect("main");
    let bakery = TwoBakeries {
        clock: Harness::postgres(main).at(T0).random_from(0),
        stores,
        files: MemoryFiles::new(),
    };
    let program = &program;
    Runtime::new().expect("runtime").block_on(async {
        let millers = bakery
            .done(program, "add_supplier", vec![Value::text("Millers")])
            .await;
        let kept = bakery
            .done(
                program,
                "keep_sheet",
                vec![field(&millers, "id"), Value::text("flour,1.20")],
            )
            .await;
        let key = key_of(&kept);
        let bundled = bakery
            .done(program, "archive_bundle", vec![kept.clone()])
            .await;
        assert_eq!(bakery.holders("archive").await, [(key.clone(), 1)]);

        // `main` lets go: the archived bundle still holds the bytes.
        bakery
            .done(program, "forget_sheet", vec![field(&kept, "id")])
            .await;
        assert_eq!(bakery.files.keys(), std::slice::from_ref(&key));
        assert_eq!(bakery.holders("main").await, []);

        // The bundle goes too: so do the bytes, gone in both records.
        bakery
            .done(program, "forget_bundle", vec![field(&bundled, "id")])
            .await;
        assert!(bakery.files.keys().is_empty(), "{:?}", bakery.files.keys());
        assert_eq!(bakery.holders("main").await, [(key.clone(), -2)]);
        assert_eq!(bakery.holders("archive").await, [(key, -2)]);
    });
}
