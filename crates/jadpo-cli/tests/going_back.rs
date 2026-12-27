//! Going back a version (area 5, "Going back to the build before"): what
//! `jadpo migrate apply` records about each migration, one change at a time
//! to a small app against a live database, so a build made before it starts
//! only when the change is one it needn't know of.

use std::fs;
use std::path::{Path, PathBuf};

use crate::leaving::{CHORES, database, jadpo, psql_rows, write};

struct App {
    root: PathBuf,
    address: String,
}

impl App {
    /// The chores app with its first migration applied; `None` when live
    /// PostgreSQL is skipped.
    fn migrated(stem: &str) -> Option<App> {
        if !jadpo_test::live() {
            return None;
        }
        let address = database(stem)?;
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(stem);
        let _ = fs::remove_dir_all(&root);
        for (path, text) in CHORES {
            write(&root, path, text);
        }
        write(&root, ".env.local", &format!("DATABASE_URL={address}\n"));
        let app = App { root, address };
        app.migrate_new("initial");
        app.apply();
        Some(app)
    }

    fn migrate_new(&self, purpose: &str) {
        let made = jadpo(&self.root, &["migrate", "new", purpose]);
        assert_eq!(made.code, 0, "{purpose}: {}{}", made.stdout, made.stderr);
    }

    fn apply(&self) -> String {
        let applied = jadpo(&self.root, &["migrate", "apply"]);
        assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
        applied.stdout
    }

    /// Edits the chore, writes the migration and applies it: whether the
    /// build before it can start. `gives` is what adding one says of it.
    fn change(&self, purpose: &str, from: &str, to: &str, gives: &str) -> bool {
        self.edit("domains/house/entities/chore.jadpo", from, to);
        self.give(gives);
        self.migrate_new(purpose);
        self.applied(purpose)
    }

    fn give(&self, field: &str) {
        let given = "            priority: priority\n";
        self.edit(
            "domains/house/actions/add_chore.jadpo",
            given,
            &format!("{given}{field}"),
        );
    }

    fn applied(&self, purpose: &str) -> bool {
        let said = self.apply();
        let starts = self.starts(purpose);
        assert_eq!(
            said.contains("a build made before it won't start"),
            !starts,
            "{purpose}: {said}"
        );
        starts
    }

    /// The folder of the migration made for `purpose`.
    fn migration(&self, purpose: &str) -> PathBuf {
        fs::read_dir(self.root.join("database/migrations"))
            .expect("migrations")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| path.to_string_lossy().ends_with(&format!("_{purpose}")))
            .expect("the migration")
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.root.join(path)).expect("read");
        assert_eq!(text.matches(from).count(), 1, "{from}: {text}");
        write(&self.root, path, &text.replace(from, to));
    }

    fn starts(&self, purpose: &str) -> bool {
        let rows = psql_rows(
            &self.address,
            &format!("SELECT older_builds FROM jadpo_migrations WHERE name LIKE '%\\_{purpose}'"),
        );
        assert_eq!(rows.len(), 1, "{purpose}: {rows:?}");
        rows[0] == "t"
    }
}

const PRIORITY: &str = "    priority: Priority\n";

#[test]
fn an_older_build_starts_after_what_only_adds() {
    let Some(app) = App::migrated("going_back_adds") else {
        return;
    };
    assert!(!app.starts("initial"));
    // An optional field with a rule, in the middle of the entity.
    assert!(app.change(
        "add_room",
        "    done: Bool\n",
        "    room: Text? {\n        max_length: 40\n    }\n    done: Bool\n",
        "            room: none\n",
    ));
    // Another entity, whose records go with the chore's.
    write(
        &app.root,
        "domains/house/entities/chore_note.jadpo",
        r#"use house/entities { Chore }

/// Something worth knowing about a chore.
entity ChoreNote {
    id: Uuid
    chore_id: Chore.id {
        on_delete: OnDelete.cascade
    }
    words: Text {
        max_length: 200
    }
}
"#,
    );
    app.migrate_new("add_notes");
    assert!(app.applied("add_notes"));
    // An index.
    assert!(app.change(
        "add_index",
        "    priority: Priority\n}",
        "    priority: Priority\n\n    indexes: {\n        by_done: [done]\n    }\n}",
        "",
    ));
    // Applying again changes nothing it recorded.
    app.apply();
    assert!(app.starts("add_room") && app.starts("add_notes") && !app.starts("initial"));
}

#[test]
fn an_older_build_is_refused_after_what_it_would_break_or_miss() {
    let Some(app) = App::migrated("going_back_refused") else {
        return;
    };
    // A person's data, which the older build wouldn't erase.
    assert!(!app.change(
        "add_email",
        PRIORITY,
        "    priority: Priority\n    helper_email: Email?\n",
        "            helper_email: none\n",
    ));
    // A rule the older build doesn't know to keep, or to answer for.
    app.edit(
        "domains/house/actions/add_chore.jadpo",
        "            Chore.title: ChoreExists\n",
        "            Chore.title: ChoreExists\n            Chore.code: ChoreExists\n",
    );
    assert!(!app.change(
        "add_unique",
        PRIORITY,
        "    priority: Priority\n    code: Text? {\n        max_length: 8\n        unique: true\n    }\n",
        "            code: none\n",
    ));
    // A record that stops a chore being deleted.
    write(
        &app.root,
        "domains/house/entities/receipt.jadpo",
        r#"use house/entities { Chore }

/// What a chore cost.
entity Receipt {
    id: Uuid
    chore_id: Chore.id {
        on_delete: OnDelete.restricted
    }
    pence: Int
}
"#,
    );
    app.migrate_new("add_receipts");
    assert!(!app.applied("add_receipts"));
    // A wider value, which the older build couldn't read.
    app.edit(
        "domains/house/types/priority.jadpo",
        "    high\n",
        "    high\n    urgent\n",
    );
    app.migrate_new("add_urgent");
    assert!(!app.applied("add_urgent"));
    // A field gone.
    app.edit(
        "domains/house/actions/add_chore.jadpo",
        "            done: false\n",
        "",
    );
    app.edit("domains/house/entities/chore.jadpo", "    done: Bool\n", "");
    app.migrate_new("retire_done");
    let changes = app.migration("retire_done").join("changes.jadpo");
    app.edit(
        changes.to_str().expect("a path"),
        "Chore.done: {}",
        "Chore.done: FieldChange.retired",
    );
    app.migrate_new("retire_done");
    assert!(!app.applied("retire_done"));
    // SQL someone edited, though the change alone would do.
    app.edit(
        "domains/house/entities/chore.jadpo",
        PRIORITY,
        "    priority: Priority\n    room: Text? {\n        max_length: 40\n    }\n",
    );
    app.give("            room: none\n");
    app.migrate_new("add_room");
    let folder = app.migration("add_room");
    let sql = fs::read_to_string(folder.join("postgres.sql")).expect("its SQL");
    fs::write(
        folder.join("postgres.sql"),
        format!(
            "{}\nUPDATE \"chore\" SET \"room\" = 'attic' WHERE false;\n",
            sql.trim_end()
        ),
    )
    .expect("write");
    assert!(!app.applied("add_room"));
}
