//! A project kept in one database across saves gives exactly what a fresh
//! one gives (docs/compiler-runtime.md §2.4): after each of a long run of
//! random edits, on real projects, the kept database's inputs, errors,
//! graph, plan and generated code are compared with those of the same
//! folder loaded from nothing. Each project's seed is fixed, and a failure
//! names the edits that led to it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jadpo_db::Loaded;
use jadpo_graph::manifest::{Stamp, manifest};
use jadpo_plan::Plan;

use crate::call_cycles;
use crate::mutate::Rng;
use crate::project_edits::{Edit, Edits, files};

/// A copy of the repository's `project` in a folder of its own.
fn copy(project: &str, name: &str) -> (PathBuf, BTreeMap<String, String>) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(project);
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    let files = files(&from);
    for (path, text) in &files {
        write(&root, path, Some(text));
    }
    (root, files)
}

fn write(root: &Path, path: &str, text: Option<&str>) {
    let path = root.join(path);
    match text {
        Some(text) => {
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("its folder");
            std::fs::write(path, text).expect("written");
        }
        None => std::fs::remove_file(path).expect("removed"),
    }
}

fn save(root: &Path, edit: &Edit) {
    for (path, text) in &edit.changes {
        write(root, path, text.as_deref());
    }
}

/// Everything the project's queries read.
fn inputs(loaded: &Loaded) -> Vec<String> {
    let (db, project) = (&loaded.db, loaded.project);
    let mut out = vec![
        format!("root {:?}", loaded.root),
        format!("unreadable {:?}", loaded.unreadable),
        format!("links {:?}", loaded.links),
        format!("layout {:?}", project.layout(db)),
        format!("name {:?}", project.name(db)),
        format!("folder {:?}", project.folder(db)),
        format!("committed {:?}", project.committed(db)),
        format!("other files {:?}", project.other_files(db)),
        format!("identities {:?}", project.identities(db)),
        format!("records {:?}", project.records(db)),
    ];
    for (which, files) in [("file", project.files(db)), ("lazy", project.lazy(db))] {
        for file in files {
            out.push(format!("{which} {} {:?}", file.path(db), file.text(db)));
        }
    }
    out
}

/// What the project gives: its inputs, errors, graph and manifest, and
/// with no errors its plan and the code each deployable is built from.
struct Given {
    inputs: Vec<String>,
    errors: Vec<jadpo_diag::Diagnostic>,
    graph: jadpo_graph::Graph,
    manifest: String,
    /// The plan's debug text by line, in line order: it holds a hash map.
    plan: Vec<String>,
    /// The database report, which the database keeps (chunk 9.5b).
    report: Option<jadpo_check::data::report::Report>,
    code: Option<BTreeMap<String, Vec<u8>>>,
}

fn given(loaded: &Loaded) -> Given {
    let (db, project) = (&loaded.db, loaded.project);
    let errors = jadpo_check::check(db, project);
    let graph = jadpo_graph::Graph::clone(jadpo_check::graph::graph(db, project));
    let stamp = Stamp {
        compiler: "test".into(),
        errors: errors.len(),
        ..Stamp::default()
    };
    let manifest = manifest(&graph, &stamp).to_document();
    let plan = errors.is_empty().then(|| Plan::build(db, project));
    let mut lines: Vec<String> = plan
        .iter()
        .flat_map(|plan| {
            let text = format!("{plan:#?}");
            text.lines().map(str::to_string).collect::<Vec<_>>()
        })
        .collect();
    lines.sort();
    let errors_free = errors.is_empty();
    Given {
        inputs: inputs(loaded),
        errors,
        graph,
        manifest,
        plan: lines,
        report: errors_free.then(|| jadpo_check::data::report::database(db, project).clone()),
        code: plan.and_then(|plan| Some(jadpo_codegen::unprinted(&plan).ok()?.files)),
    }
}

/// What differs between a kept project and a fresh one, by name.
fn differences(kept: &Given, fresh: &Given) -> Vec<String> {
    let mut out = Vec::new();
    for line in kept
        .inputs
        .iter()
        .filter(|line| !fresh.inputs.contains(line))
    {
        out.push(format!("an input only the kept project has: {line}"));
    }
    for line in fresh
        .inputs
        .iter()
        .filter(|line| !kept.inputs.contains(line))
    {
        out.push(format!("an input only the fresh project has: {line}"));
    }
    if out.is_empty() && kept.inputs != fresh.inputs {
        out.push("the inputs' order".to_string());
    }
    if kept.errors != fresh.errors {
        out.push(format!(
            "the errors: kept {:#?}\nfresh {:#?}",
            kept.errors, fresh.errors
        ));
    }
    if kept.graph != fresh.graph {
        out.push("the graph".to_string());
    }
    if kept.manifest != fresh.manifest {
        out.push("the manifest".to_string());
    }
    if kept.plan != fresh.plan {
        out.push("the plan".to_string());
    }
    if kept.report != fresh.report {
        out.push("the database report".to_string());
    }
    if kept.code != fresh.code {
        out.push("the generated code".to_string());
    }
    out
}

/// Makes `rounds` edits to a copy of `project`, which has no errors,
/// comparing after each, and returns how many left it with none.
fn compare(project: &str, name: &str, seed: u64, rounds: usize) -> usize {
    let (root, files) = copy(project, name);
    assert_eq!(given(&jadpo_db::load(&root)).errors, [], "{project}");
    compare_in(&root, files, seed, rounds)
}

/// [`compare`], in the project of `files` at `root`.
fn compare_in(root: &Path, files: BTreeMap<String, String>, seed: u64, rounds: usize) -> usize {
    let mut edits = Edits::new(files, seed);
    let mut kept = jadpo_db::load(root);
    given(&kept);
    let (mut clean, mut made) = (0, Vec::new());
    for round in 0..rounds {
        let edit = edits.next();
        save(root, &edit);
        made.push(edit.what);
        kept.catch_up(root);
        let (kept, fresh) = (given(&kept), given(&jadpo_db::load(root)));
        let differences = differences(&kept, &fresh);
        assert!(
            differences.is_empty(),
            "{}, seed {seed:#x}, round {round}, after:\n{}\n\n{}",
            root.display(),
            made.join("\n"),
            differences.join("\n")
        );
        clean += usize::from(fresh.errors.is_empty());
    }
    clean
}

#[test]
fn a_kept_golden_todo_gives_what_a_fresh_one_does() {
    let clean = compare(
        "benchmarks/golden-todo",
        "kept-golden-todo",
        0x9e37_79b9,
        200,
    );
    assert!(clean >= 20, "only {clean} edits left no errors");
}

#[test]
fn a_kept_helpdesk_gives_what_a_fresh_one_does() {
    let clean = compare("benchmarks/helpdesk", "kept-helpdesk", 0x51ed_270b, 120);
    assert!(clean >= 12, "only {clean} edits left no errors");
}

/// Its packages' resources wait until the app calls into them, and wait
/// again once it stops.
#[test]
fn a_kept_project_with_packages_gives_what_a_fresh_one_does() {
    let clean = compare(
        "examples/26-delivery-desk",
        "kept-delivery-desk",
        0xc2b2_ae35,
        200,
    );
    assert!(clean >= 12, "only {clean} edits left no errors");
}

/// Functions that call each other are solved together, from whichever an
/// edit makes the checker reach first: what private data passes round them
/// is the same from any of them.
#[test]
fn a_kept_project_whose_functions_call_each_other_gives_what_a_fresh_one_does() {
    for seed in 1..=8 {
        let (root, files) = round(&format!("kept-round-{seed}"));
        compare_in(&root, files, seed * 0x9e37_79b9, 60);
    }
}

/// The same, where each edit still compiles: one call or condition in one
/// file changes what goes round, so the checker enters the cycle there.
#[test]
fn a_cycle_is_solved_the_same_from_whichever_file_was_edited() {
    for seed in 1..=4u64 {
        let (root, mut files) = round(&format!("kept-flips-{seed}"));
        let mut rng = Rng(seed * 0x2545_f491);
        let mut kept = jadpo_db::load(&root);
        given(&kept);
        let mut made = Vec::new();
        let mut seen = BTreeSet::new();
        while made.len() < 150 {
            let Some((path, what)) = call_cycles::flip(&mut files, &mut rng) else {
                continue;
            };
            write(&root, &path, Some(&files[&path]));
            made.push(what);
            kept.catch_up(&root);
            let (kept, fresh) = (given(&kept), given(&jadpo_db::load(&root)));
            let differences = differences(&kept, &fresh);
            assert!(
                differences.is_empty(),
                "seed {seed}, after:\n{}\n\n{}",
                made.join("\n"),
                differences.join("\n")
            );
            for error in &fresh.errors {
                assert!(error.rule.id.starts_with("policy."), "{error:#?}");
            }
            seen.insert(format!("{:?}", fresh.errors));
        }
        assert!(
            seen.len() > 20,
            "the edits change what is found: {}",
            seen.len()
        );
    }
}

/// The project of [`call_cycles`] in a folder of its own.
fn round(name: &str) -> (PathBuf, BTreeMap<String, String>) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    let files = call_cycles::files();
    for (path, text) in &files {
        write(&root, path, Some(text));
    }
    (root, files)
}

/// A disk store's folder is judged by where its links lead now, though no
/// file of the project's says when one changes.
#[cfg(unix)]
#[test]
fn a_link_that_changes_between_saves_is_followed_again() {
    let name = "kept-disk-link";
    let (root, mut files) = copy("benchmarks/golden-todo", name);
    let root = root.canonicalize().expect("its real path");
    let store = root.with_file_name("kept-disk-link-store");
    let _ = std::fs::remove_file(&store);
    let app = files.remove("app.jadpo").expect("the app's file");
    let at = app.find("connections: {").expect("its connections") + "connections: {".len();
    let app = format!(
        "{}\n        uploads: {{\n            driver: Driver.disk\n            path: \"{}\"\n        }}{}",
        &app[..at],
        store.display(),
        &app[at..]
    );
    write(&root, "app.jadpo", Some(&app));
    let mut session = jadpo_db::load(&root);
    let inside = |given: &Given| {
        (given.errors.iter())
            .filter(|error| error.rule.id == "connection.disk_path_invalid")
            .count()
    };
    assert_eq!(inside(&given(&session)), 0);
    std::os::unix::fs::symlink(root.join("domains"), &store).expect("a link");
    let title = "domains/todo/types/todo_title.jadpo";
    write(&root, title, Some(&format!("\n{}", files[title])));
    session.catch_up(&root);
    let (kept, fresh) = (given(&session), given(&jadpo_db::load(&root)));
    assert_eq!(inside(&fresh), 1);
    assert_eq!(differences(&kept, &fresh), Vec::<String>::new());
    // And with nothing in the project saved at all.
    std::fs::remove_file(&store).expect("the link removed");
    session.catch_up(&root);
    let (kept, fresh) = (given(&session), given(&jadpo_db::load(&root)));
    assert_eq!(inside(&fresh), 0);
    assert_eq!(differences(&kept, &fresh), Vec::<String>::new());
}

/// A save read while it is half done, or a folder that can't be read, is
/// what a fresh load then sees, and leaves the next save right.
#[test]
fn a_save_read_part_way_through_leaves_the_next_one_right() {
    let (root, files) = copy("examples/26-delivery-desk", "kept-part-way");
    let source: Vec<&String> = files
        .keys()
        .filter(|path| path.ends_with(".jadpo") && path.starts_with("domains/"))
        .collect();
    let mut kept = jadpo_db::load(&root);
    let whole = given(&kept);
    assert_eq!(whole.errors, []);
    let mut same = |when: &str| {
        kept.catch_up(&root);
        let (kept, fresh) = (given(&kept), given(&jadpo_db::load(&root)));
        assert_eq!(differences(&kept, &fresh), Vec::<String>::new(), "{when}");
        fresh
    };
    for path in source.iter().step_by(source.len() / 6) {
        let text = &files[*path];
        // Cut short, empty, cut inside a character, then whole again.
        write(
            &root,
            path,
            Some(&text[..text.floor_char_boundary(text.len() / 2)]),
        );
        same(&format!("{path} half written"));
        write(&root, path, Some(""));
        same(&format!("{path} empty"));
        std::fs::write(root.join(path), b"type Name\xc3").expect("written");
        let read = same(&format!("{path} cut inside a character"));
        assert!(
            read.inputs
                .iter()
                .any(|line| line.contains("unreadable [Un"))
        );
        // A folder where the file was, as a checkout can leave for a moment.
        std::fs::remove_file(root.join(path)).expect("removed");
        std::fs::create_dir(root.join(path)).expect("a folder");
        same(&format!("{path} a folder"));
        std::fs::remove_dir(root.join(path)).expect("removed");
        write(&root, path, Some(text));
        assert_eq!(
            differences(&same("whole again"), &whole),
            Vec::<String>::new()
        );
    }
    // The project's own file gone for a moment: it isn't one, then is.
    for path in ["app.jadpo", "jadpo.lock"] {
        write(&root, path, None);
        same(&format!("{path} gone"));
        write(&root, path, Some(&files[path]));
        assert_eq!(differences(&same("back"), &whole), Vec::<String>::new());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = root.join("domains");
        let allow = |mode| {
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
                .expect("permissions set");
        };
        allow(0o000);
        kept.catch_up(&root);
        let (closed, fresh) = (given(&kept), given(&jadpo_db::load(&root)));
        // Before any assertion, so a failure leaves nothing unreadable.
        allow(0o755);
        assert_eq!(differences(&closed, &fresh), Vec::<String>::new());
        kept.catch_up(&root);
        assert_eq!(differences(&given(&kept), &whole), Vec::<String>::new());
    }
}

/// The comparison sees a dependency that was missed: here the kept project
/// is told of one of the two files an edit changed.
#[test]
fn a_change_the_kept_project_missed_is_seen() {
    let (root, files) = copy("benchmarks/golden-todo", "kept-missed");
    let title = "domains/todo/types/todo_title.jadpo";
    let status = "domains/todo/types/todo_status.jadpo";
    let mut kept = jadpo_db::load(&root);
    given(&kept);
    let longer = files[title].replace("200", "201");
    write(&root, title, Some(&longer));
    write(&root, status, Some(&format!("\n{}", files[status])));
    kept.refresh(status);
    let fresh = given(&jadpo_db::load(&root));
    let missed = differences(&given(&kept), &fresh);
    for what in [
        "the graph",
        "the manifest",
        "the plan",
        "the generated code",
    ] {
        assert!(missed.iter().any(|line| line == what), "{what}: {missed:?}");
    }
    kept.catch_up(&root);
    assert_eq!(differences(&given(&kept), &fresh), Vec::<String>::new());
}
