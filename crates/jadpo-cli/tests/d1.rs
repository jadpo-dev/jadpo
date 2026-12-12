//! The D1 driver (area 5, "Actions on D1"; chunk Q20): the golden todo
//! with its `main` store on D1, its migrations written for SQLite, and its
//! reads and single writes run on workerd's local D1, by the interpreter
//! and inside a Worker under workerd.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

use crate::support;

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut output = run(&args, &Environment::empty().with_cwd(cwd));
    output.stdout = support::without_run_time(&output.stdout);
    output
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if entry.file_name() != ".jadpo" {
                copy_folder(&path, &target);
            }
        } else {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// The golden todo's reads and single writes, each through its route as
/// its owner: a todo added, edited, read, listed and listed as its
/// owner's.
pub(crate) const READS_AND_SINGLE_WRITES: &str = r#"use todo/entities { User }
use todo/types { CreateTodo, ListTodos, PatchTodo }
use todo/fixtures { alice }

test "a todo is added, edited, read and listed on D1" {
    clock: "2026-01-15T12:00:00Z"
    var owner: User = alice()
    var added: Response = request {
        method: HttpMethod.post
        path: "/todos"
        input: CreateTodo {
            title: "Buy milk"
            due_at: "2026-02-01T00:00:00Z"
        }
        as: Principal.user(owner)
    }
    assert added.status == 201
    match added.output {
        none -> {}
        some(item) -> {
            var edited: Response = request {
                method: HttpMethod.patch
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                input: PatchTodo {
                    title: "Buy oat milk"
                    due_at: none
                }
                as: Principal.user(owner)
            }
            assert edited.status == 200
            var read: Response = request {
                method: HttpMethod.get
                path: "/todos/{todo_id}"
                params: {
                    todo_id: item.id
                }
                as: Principal.user(owner)
            }
            assert read.status == 200
            match read.output {
                none -> {}
                some(found) -> {
                    assert found.title == "Buy oat milk"
                }
            }
        }
    }
    var listed: Response = request {
        method: HttpMethod.get
        path: "/todos"
        input: ListTodos {}
        as: Principal.user(owner)
    }
    assert listed.status == 200
    var theirs: Response = request {
        method: HttpMethod.get
        path: "/users/{user_id}/todos"
        params: {
            user_id: owner.id
        }
        as: Principal.user(owner)
    }
    assert theirs.status == 200
}
"#;

/// The golden todo copied into `folder`, its `main` store on D1 and its
/// migrations written again for it, with [`READS_AND_SINGLE_WRITES`]
/// beside its routes.
pub(crate) fn golden_todo_on_d1(folder: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo");
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let _ = fs::remove_dir_all(&root);
    copy_folder(&from, &root);
    for twin in ["typescript", "build", "database/migrations"] {
        let _ = fs::remove_dir_all(root.join(twin));
    }
    let app = fs::read_to_string(root.join("app.jadpo")).expect("app.jadpo");
    let on_d1 = app.replace(
        "            driver: Driver.postgres\n            url: config.database_url\n",
        "            driver: Driver.d1\n",
    );
    assert_ne!(app, on_d1, "the golden todo's `main` is on PostgreSQL");
    fs::write(root.join("app.jadpo"), on_d1).expect("app.jadpo");
    // Its settings without the address no connection reads now.
    let config = fs::read_to_string(root.join("config.jadpo")).expect("config.jadpo");
    let without: Vec<&str> = config
        .lines()
        .filter(|line| !line.trim_start().starts_with("database_url:"))
        .collect();
    fs::write(root.join("config.jadpo"), without.join("\n") + "\n").expect("config.jadpo");
    fs::write(
        root.join("domains/todo/routes/todos.test.jadpo"),
        READS_AND_SINGLE_WRITES,
    )
    .expect("a test");
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

/// The one migration's folder.
fn migration(root: &Path) -> PathBuf {
    let folder = root.join("database/migrations");
    let mut found: Vec<PathBuf> = fs::read_dir(&folder)
        .expect("migrations")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    found.sort();
    found.pop().expect("a migration")
}

#[test]
fn a_d1_store_s_migration_is_written_for_sqlite() {
    let root = golden_todo_on_d1("d1-migration");
    let folder = migration(&root);
    assert!(
        !folder.join("postgres.sql").exists(),
        "a project whose stores are all on D1 has no PostgreSQL to migrate"
    );
    let sql = fs::read_to_string(folder.join("sqlite.sql")).expect("sqlite.sql");
    // Each entity's table whole, with its row version.
    assert!(
        sql.contains(
            "CREATE TABLE \"todo\" (\n    \"id\" TEXT NOT NULL,\n    \"owner_id\" TEXT NOT NULL,"
        ),
        "{sql}"
    );
    assert!(
        sql.contains("\"jadpo_version\" INTEGER NOT NULL DEFAULT 1,\n    CONSTRAINT \"todo_pkey\" PRIMARY KEY (\"id\")"),
        "{sql}"
    );
    assert!(
        sql.contains("CONSTRAINT \"todo_owner_id_fkey\" FOREIGN KEY (\"owner_id\") REFERENCES \"user\" (\"id\") ON DELETE RESTRICT"),
        "{sql}"
    );
    // The runtime's own tables keep no row version.
    let sessions = sql
        .split("CREATE TABLE \"jadpo_sessions\"")
        .nth(1)
        .and_then(|rest| rest.split(");").next())
        .expect("the sessions' table");
    assert!(!sessions.contains("jadpo_version"), "{sessions}");
    // Checked, the project needs nothing more.
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
}

#[test]
fn the_golden_todo_s_reads_and_single_writes_run_on_the_local_d1() {
    let root = golden_todo_on_d1("d1-interpreted");
    let tested = jadpo(&root, &["test", "domains/todo/routes/todos.test.jadpo"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("1 passed"), "{}", tested.stdout);
}

/// A note whose `id` its phone made (area 5, "Ids the client makes";
/// chunk F2), its `main` store on D1: created with the id it gives,
/// changed by that id, a second create with it refused by the table's
/// primary key as the create's own conflict, and an id from two days
/// ahead or of version 4 refused with that conflict too.
const SUPPLIED_ID: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/types/note_body.jadpo",
        "type NoteBody = Text {\n    min_length: 1\n    max_length: 2000\n}\n",
    ),
    (
        "domains/notes/entities/note.jadpo",
        "use notes/types { NoteBody }\n\n/// A note, made on a phone that may be offline.\nentity Note {\n    id: Uuid {\n        supplied: true\n    }\n    body: NoteBody\n}\n",
    ),
    (
        "domains/notes/failures/note_id_taken.jadpo",
        "type NoteIdTaken = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/notes/types/new_note.jadpo",
        "use notes/entities { Note }\n\n/// A note as the phone made it, with its id.\ntype NewNote = Input {\n    pick: [Note.id, Note.body]\n}\n",
    ),
    (
        "domains/notes/actions/save_note.jadpo",
        "use notes/entities { Note }\nuse notes/types { NewNote }\nuse notes/failures { NoteIdTaken }\n\naction save_note(note: NewNote) fails NoteIdTaken -> Note {\n    return attempt Note.create {\n        set: {\n            id: note.id\n            body: note.body\n        }\n        conflict: {\n            Note.id: NoteIdTaken\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/actions/edit_note.jadpo",
        "use notes/entities { Note, NoteNotFound }\n\naction edit_note(note_id: Note.id, body: Note.body) fails NoteNotFound -> Note {\n    return attempt Note.update(note_id) {\n        set: {\n            body: body\n        }\n    }\n}\n",
    ),
    (
        "domains/notes/actions/save_note.test.jadpo",
        "use notes/entities { Note }\nuse notes/types { NewNote }\nuse notes/failures { NoteIdTaken }\nuse notes/actions { edit_note }\n\ntest \"a note keeps the id its phone made on D1\" {\n    clock: \"2026-12-12T12:00:00Z\"\n    var saved: Note = attempt save_note(NewNote {\n        id: \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Buy milk\"\n    })\n    var edited: Note = attempt edit_note(saved.id, \"Buy oat milk\")\n    assert edited.id == \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n    assert edited.body == \"Buy oat milk\"\n    assert save_note(NewNote {\n        id: \"01a26996-7dc0-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Buy milk\"\n    }) fails NoteIdTaken\n    assert save_note(NewNote {\n        id: \"01a2746c-8a00-7c1a-9d2e-4f6a8b0c1d2e\"\n        body: \"Pay rent\"\n    }) fails NoteIdTaken\n    assert save_note(NewNote {\n        id: \"0b9a5f8e-3c1d-4e2f-8a7b-6c5d4e3f2a1b\"\n        body: \"Pay rent\"\n    }) fails NoteIdTaken\n}\n",
    ),
];

#[test]
fn a_supplied_id_is_created_changed_and_refused_again_on_the_local_d1() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("d1-supplied-id");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in SUPPLIED_ID {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("folders");
        fs::write(&file, text).expect("a file");
    }
    let migrated = jadpo(&root, &["migrate", "new", "initial"]);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(tested.stdout.contains("1 passed"), "{}", tested.stdout);
}
