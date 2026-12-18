//! A view Jadpo could have written is out of date, never edited by hand
//! (area 18, "Checking a record"; chunk 10.4e): one `jadpo check` wrote
//! from an earlier state of a change reads exactly like one edited with
//! care, so neither is blamed on a person. Outside CI `jadpo check`
//! writes it again; in CI it is `record.out_of_date`. Only a file Jadpo
//! couldn't have written, such as one with a comment, is `record.edited`.
//! Nothing builds the base commit to judge a view.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::acceptances::{edit, git, jadpo};
use crate::http::tempdir;
use crate::records::{FILES, RECORD};

const API: &str = "api/main.jadpo_record";
const MEMO: &str = "domains/memos/types/memo.jadpo";

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    std::fs::write(path, text).expect("write");
}

/// The memos project with its records written, committed on `main`, and a
/// branch `change` checked out.
fn committed(stem: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new(stem);
    let root = dir.path().join("memos");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(&root, API, RECORD);
    write(&root, ".gitignore", "build/\n");
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", checked.stdout);
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Memos"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    (dir, root)
}

/// Each record problem `jadpo check --json` reports in CI, `rule: message`.
fn problems(root: &Path) -> Vec<String> {
    let output = crate::acceptances::jadpo_ci(root, &["check", "--json"]);
    let document: Value = serde_json::from_str(&output.stdout).expect("JSON");
    document["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|d| {
            d["rule"]
                .as_str()
                .is_some_and(|rule| rule.starts_with("record."))
        })
        .map(|d| {
            format!(
                "{}: {}",
                d["rule"].as_str().unwrap_or(""),
                d["message"].as_str().unwrap_or("")
            )
        })
        .collect()
}

const STALE: &str = "record.out_of_date: `api/main.jadpo_record` is out of date";

/// An agent changes a type, `jadpo check` writes the record from it, and
/// the agent changes its mind: the record holds what the source said a
/// moment ago, which the base never had. In 10.5's first round this read
/// as "edited by hand" and cost a failed run each time.
#[test]
fn a_record_written_from_an_earlier_state_of_the_change_is_stale() {
    let (_dir, root) = committed("record-base-earlier");
    edit(&root, MEMO, "max_length: 200", "max_length: 300");
    let wrote = jadpo(&root, &["check"]);
    assert!(
        wrote.stdout.contains("Wrote api/main.jadpo_record"),
        "{}",
        wrote.stdout
    );
    edit(&root, MEMO, "max_length: 300", "max_length: 200");
    assert_eq!(problems(&root), [STALE]);
    // Outside CI, `jadpo check` writes it again and passes.
    let output = jadpo(&root, &["check"]);
    assert_eq!(output.code, 0, "{}", output.stdout);
    assert!(
        output.stdout.contains("Wrote api/main.jadpo_record"),
        "{}",
        output.stdout
    );
    assert_eq!(
        std::fs::read_to_string(root.join(API)).expect("record"),
        RECORD
    );
    assert!(!root.join("build/before").exists());
}

#[test]
fn a_careful_edit_of_one_fact_or_entry_is_stale_too() {
    let (_dir, root) = committed("record-base-fact");
    edit(&root, API, "    status 200\n\nGET", "    status 201\n\nGET");
    assert_eq!(problems(&root), [STALE]);
    write(&root, API, RECORD);
    edit(
        &root,
        API,
        "GET /openapi.json\n    generated openapi\n    authentication none\n    status 200\n\n",
        "",
    );
    assert_eq!(problems(&root), [STALE]);
    write(&root, API, RECORD);
    edit(
        &root,
        API,
        "\nPOST /memos\n",
        "\nGET /memos\n    authentication none\n    status 200\n\nPOST /memos\n",
    );
    assert_eq!(problems(&root), [STALE]);
    write(&root, API, RECORD);
    edit(
        &root,
        "access.jadpo_record",
        "who Access.public",
        "who Access.signed_in",
    );
    assert_eq!(
        problems(&root),
        ["record.out_of_date: `access.jadpo_record` is out of date"]
    );
}

#[test]
fn a_comment_is_still_edited_by_hand() {
    let (_dir, root) = committed("record-base-comment");
    edit(
        &root,
        API,
        "    status 200\n\nGET",
        "    // Clients rely on 200 here.\n    status 200\n\nGET",
    );
    assert_eq!(
        problems(&root),
        [
            "record.edited: `api/main.jadpo_record` was edited by hand: a comment isn't part of a record"
        ]
    );
}

// Ledger lines added since the base (chunk T6): each one must be a line its
// command could write, judged against the base commit's build. A ledger is
// a list of one-line entries, so a hand-written line reads like any other
// unless the base says what its command would have written.

const IDENTITIES: &str = "database/identities.jadpo_record";
const IDENTITIES_HEADER: &str = "// Generated by Jadpo from renames and moves; update it with `jadpo rename`, `jadpo domain` or `jadpo fmt --layout`, never by hand.\nrecord identities 1\n";

/// The registry holding `lines`, one each.
fn registry(lines: &[&str]) -> String {
    let mut text = format!("{IDENTITIES_HEADER}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

#[test]
fn a_rename_its_command_wrote_is_one_its_command_could_write() {
    let (_dir, root) = committed("record-base-rename");
    let renamed = jadpo(&root, &["rename", "Memo", "Note"]);
    assert_eq!(renamed.code, 0, "{}", renamed.stdout);
    assert_eq!(
        std::fs::read_to_string(root.join(IDENTITIES)).expect("registry"),
        registry(&["type memos.Memo -> memos.Note"])
    );
    assert_eq!(problems(&root), Vec::<String>::new());
}

/// An agent gives `Memo` a born name the base never had: the line reads as
/// a rename, but it gives something the base held another identity, so its
/// stored data and review history would follow a name nothing was born
/// with.
#[test]
fn a_hand_written_registry_line_that_gives_a_thing_another_identity_is_edited() {
    let (_dir, root) = committed("record-base-rekey");
    write(
        &root,
        IDENTITIES,
        &registry(&["type memos.Ghost -> memos.Memo"]),
    );
    assert_eq!(
        problems(&root),
        [
            "record.edited: `database/identities.jadpo_record` was edited by hand: `Memo` was born `memos.Memo` at the base, and this line says `memos.Ghost`"
        ]
    );
    // `jadpo records` says the same, and names no command to run.
    let listed = jadpo(&root, &["records", "--json"]);
    assert_ne!(listed.code, 0, "{}", listed.stdout);
    let document: Value = serde_json::from_str(&listed.stdout).expect("JSON");
    let registry_row = document["data"]["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|row| row["path"].as_str() == Some(IDENTITIES))
        .cloned()
        .expect("the registry's row");
    assert_eq!(registry_row["state"].as_str(), Some("edited"));
    assert_eq!(registry_row["command"], Value::Null);
}

#[test]
fn a_hand_written_registry_line_naming_nothing_is_edited() {
    let (_dir, root) = committed("record-base-nothing");
    write(
        &root,
        IDENTITIES,
        &registry(&["type memos.Ghost -> Phantom"]),
    );
    assert_eq!(
        problems(&root),
        [
            "record.edited: `database/identities.jadpo_record` was edited by hand: `type memos.Ghost` is nothing the base had or the project has now"
        ]
    );
}

/// A thing already renamed at the base is named by its born name in every
/// line its command writes: a second rename changes its line rather than
/// adding one from the name it had.
#[test]
fn a_hand_written_line_from_a_name_that_isnt_born_is_edited() {
    let dir = tempdir::Dir::new("record-base-renamed");
    let root = dir.path().join("memos");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(&root, API, RECORD);
    write(&root, ".gitignore", "build/\n");
    let renamed = jadpo(&root, &["rename", "Memo", "Note"]);
    assert_eq!(renamed.code, 0, "{}", renamed.stdout);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", checked.stdout);
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Memos"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    let again = jadpo(&root, &["rename", "Note", "Jotting"]);
    assert_eq!(again.code, 0, "{}", again.stdout);
    // What the command wrote passes.
    assert_eq!(
        std::fs::read_to_string(root.join(IDENTITIES)).expect("registry"),
        registry(&["type memos.Memo -> memos.Jotting"])
    );
    assert_eq!(problems(&root), Vec::<String>::new());
    // The same rename written from the name it had at the base doesn't.
    write(
        &root,
        IDENTITIES,
        &registry(&["type memos.Note -> memos.Jotting"]),
    );
    assert_eq!(
        problems(&root),
        [
            "record.edited: `database/identities.jadpo_record` was edited by hand: `memos.Note` is what `memos.Memo` was called at the base, and a rename's line names it by the name it was born with"
        ]
    );
}

/// Outside git there is no base, and a ledger is judged by its shape alone.
#[test]
fn a_ledger_line_is_judged_by_its_shape_alone_without_a_base() {
    let dir = tempdir::Dir::new("record-base-none");
    let root = dir.path().join("memos");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(&root, API, RECORD);
    write(
        &root,
        IDENTITIES,
        &registry(&["type memos.Ghost -> Phantom"]),
    );
    assert_eq!(problems(&root), Vec::<String>::new());
}

const PACKAGE_INDEX: &str = "packages/postcodes/v2/package.jadpo";
const PACKAGE_TEXT: &str =
    "/// UK postcodes.\npackage Postcodes.v2 {\n    licence: Licence.mit\n    jadpo: \"1.0\"\n}\n";
const LOCK_HEADER: &str = "// Generated by Jadpo from the installed packages; update it with `jadpo package add`, `update` or `remove`, never by hand.\nrecord lock 1\n";

fn lock_line(source: &str, index: &str) -> String {
    let digest = jadpo_db::package_digest(&[("package.jadpo", index.as_bytes())]);
    format!("{LOCK_HEADER}\npackage Postcodes.v2 version 2.1.0 {source} digest {digest}\n")
}

/// The memos project with `Postcodes.v2` installed from `source`,
/// committed on `main`, and a branch `change` checked out.
fn with_package(stem: &str, source: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new(stem);
    let root = dir.path().join("memos");
    for (path, text) in FILES {
        write(&root, path, text);
    }
    write(&root, API, RECORD);
    write(&root, PACKAGE_INDEX, PACKAGE_TEXT);
    write(&root, "jadpo.lock", &lock_line(source, PACKAGE_TEXT));
    write(&root, ".gitignore", "build/\n");
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Memos"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    (dir, root)
}

/// An agent changes an installed package's file and copies the digest
/// `package.digest_mismatch` gives into the lock: the release the base
/// locked never changes, so no command writes it with another digest.
#[test]
fn a_hand_written_lock_digest_for_a_release_the_base_locked_is_edited() {
    let source = "registry @acme/postcodes";
    let (_dir, root) = with_package("record-base-lock", source);
    assert_eq!(problems(&root), Vec::<String>::new());
    let changed = PACKAGE_TEXT.replace("UK postcodes.", "UK postcodes, trimmed.");
    write(&root, PACKAGE_INDEX, &changed);
    write(&root, "jadpo.lock", &lock_line(source, &changed));
    assert_eq!(
        problems(&root),
        [
            "record.edited: `jadpo.lock` was edited by hand: `Postcodes.v2` 2.1.0 had another digest at the base, and a release never changes once it is installed"
        ]
    );
}

/// A package installed from a folder is installed again from it with the
/// same version and the folder's files now, as `jadpo package update`
/// does, so its digest may move.
#[test]
fn a_path_package_installed_again_is_one_its_command_could_write() {
    let source = "path ../postcodes";
    let (_dir, root) = with_package("record-base-path", source);
    let changed = PACKAGE_TEXT.replace("UK postcodes.", "UK postcodes, trimmed.");
    write(&root, PACKAGE_INDEX, &changed);
    write(&root, "jadpo.lock", &lock_line(source, &changed));
    assert_eq!(problems(&root), Vec::<String>::new());
}
