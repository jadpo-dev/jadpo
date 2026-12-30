//! Lazy loading of installed packages' resources (area 11, "The package
//! format"; docs/compiler-runtime.md §2.3; chunk 7.1c2). A package's index
//! lists no files: a file is named after what it declares, so the compiler
//! finds a resource by its name and compiles only the ones the app calls
//! into. A large provider costs only what is called.
//!
//! An installed package's `resources/<resource>.jadpo` is held in
//! [`Project::lazy`](crate::Project) until code outside every package
//! writes `<connection>.<resource>` for a connection to that package; then
//! [`crate::Loaded`] moves it to the files the compiler reads. The bytes
//! of every file still count towards the package's digest. The app's own
//! integrations in `shared/providers/` are the app's code, so they are
//! always compiled whole.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_syntax::SyntaxKind;

use crate::{
    Db, File, ItemKind, Layout, Project, is_builtin, item_tree, locate, package_at, package_folder,
    parse,
};

/// Whether `path` is an installed package's resource file, which is
/// compiled only once the app calls into it.
pub fn is_lazy(path: &str) -> bool {
    let Some((home, rest)) = package_at(path) else {
        return false;
    };
    home.installed
        && matches!(rest.as_slice(), ["resources", file]
            if file.ends_with(".jadpo") && !file.ends_with(".test.jadpo"))
}

/// The built-in `Matter` package's files the app's code names (area 19,
/// "Matter types"; chunk MT4): the controller's types and events, and
/// each cluster's types, whose `Feature` a `Matter.Device` lists, once it
/// writes `Matter.` at all, and a cluster's events once it writes
/// `Matter.<Cluster>`, so an app that names no Matter type compiles none.
fn matter_reached(
    db: &dyn Db,
    project: Project,
    files: &[File],
    waiting: &[File],
    out: &mut BTreeSet<String>,
) {
    let waiting: BTreeSet<&str> = waiting
        .iter()
        .map(|file| file.path(db).as_str())
        .filter(|path| crate::matter_at(path).is_some())
        .collect();
    if waiting.is_empty() {
        return;
    }
    for &file in files {
        if !file.text(db).contains("Matter") || packaged(db, project, file) {
            continue;
        }
        let tokens: Vec<_> = parse(db, file)
            .syntax()
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| !token.kind().is_trivia())
            .collect();
        for window in tokens.windows(3) {
            let [head, dot, member] = window else {
                continue;
            };
            if head.text() != "Matter" || dot.kind() != SyntaxKind::DOT {
                continue;
            }
            // The controller's own types and events, and each cluster's
            // types, whose `Feature` a device's record lists (chunk MT3).
            for file in ["types.jadpo", "events.jadpo"] {
                out.insert(format!("{}/{file}", crate::MATTER_ROOT));
            }
            for known in jadpo_std_data::matter::model::CLUSTERS {
                let path = format!("{}/{}/types.jadpo", crate::MATTER_ROOT, known.snake);
                if waiting.contains(path.as_str()) {
                    out.insert(path);
                }
            }
            let cluster = crate::to_snake(member.text());
            for file in ["types.jadpo", "events.jadpo"] {
                let path = format!("{}/{cluster}/{file}", crate::MATTER_ROOT);
                if waiting.contains(path.as_str()) {
                    out.insert(path);
                }
            }
        }
    }
}

/// The resource files, by path, that the app's code calls into: each
/// `<connection>.<resource>` it writes, for a connection whose `package:`
/// is installed, names `resources/<resource>.jadpo` in that package's
/// folder. A file of that name that doesn't exist names nothing.
pub fn reached(db: &dyn Db, project: Project) -> BTreeSet<String> {
    reached_among(db, project, project.files(db), project.lazy(db))
}

/// Whether `file` is a package's rather than the app's, from its path
/// alone, so a file not yet among the project's can be asked about.
fn packaged(db: &dyn Db, project: Project, file: File) -> bool {
    locate(file.path(db), project.layout(db))
        .ownership
        .package()
        .is_some()
}

/// [`reached`], among `files` the compiler reads and `waiting` ones.
fn reached_among(
    db: &dyn Db,
    project: Project,
    files: &[File],
    waiting: &[File],
) -> BTreeSet<String> {
    let mut connected: BTreeMap<String, String> = BTreeMap::new();
    for &file in files {
        if packaged(db, project, file) {
            continue;
        }
        for item in &item_tree(db, file).items {
            if item.kind != ItemKind::Singleton {
                continue;
            }
            for (connection, package) in &item.connected {
                connected.insert(connection.clone(), package_folder(package));
            }
        }
    }
    let mut out = BTreeSet::new();
    matter_reached(db, project, files, waiting, &mut out);
    for &file in files {
        if connected.is_empty() || packaged(db, project, file) {
            continue;
        }
        let tokens: Vec<_> = parse(db, file)
            .syntax()
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| !token.kind().is_trivia())
            .collect();
        for window in tokens.windows(3) {
            let [connection, dot, resource] = window else {
                continue;
            };
            if dot.kind() != SyntaxKind::DOT {
                continue;
            }
            if let Some(folder) = connected.get(connection.text()) {
                out.insert(format!("{folder}/resources/{}.jadpo", resource.text()));
            }
        }
    }
    // A package's capability mappings call its own operations,
    // `call: <resource>.<operation>`, so those resources are reached too
    // (chunk 7.7c), as are those its polls call (chunk 7.6c). Every
    // installed package's are, connected or not, since its mappings are
    // checked either way and each would otherwise call no such operation
    // (chunk 8.2n).
    for &file in files {
        let path = file.path(db);
        let Some((home, rest)) = package_at(path) else {
            continue;
        };
        if !home.installed || !matches!(rest.as_slice(), ["provides", _] | [crate::PROVIDER_FILE]) {
            continue;
        }
        let folder = home.folder;
        let tokens: Vec<_> = parse(db, file)
            .syntax()
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| !token.kind().is_trivia())
            .collect();
        for window in tokens.windows(4) {
            let [key, colon, resource, dot] = window else {
                continue;
            };
            if key.text() == "call"
                && colon.kind() == SyntaxKind::COLON
                && dot.kind() == SyntaxKind::DOT
            {
                out.insert(format!("{folder}/resources/{}.jadpo", resource.text()));
            }
        }
    }
    out
}

/// `files` and `waiting` as loading them now would divide them: the lazy
/// files the app calls into among the ones the compiler reads, in path
/// order, and the rest still waiting. `files` holds none that may wait.
pub(crate) fn split(
    db: &dyn Db,
    project: Project,
    mut files: Vec<File>,
    waiting: Vec<File>,
) -> (Vec<File>, Vec<File>) {
    if waiting.is_empty() {
        return (files, waiting);
    }
    let reached = reached_among(db, project, &files, &waiting);
    let (now, waiting): (Vec<File>, Vec<File>) = waiting
        .into_iter()
        .partition(|file| reached.contains(file.path(db)));
    if !now.is_empty() {
        files.extend(now);
        files.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    }
    (files, waiting)
}

/// The files the compiler reads and the ones waiting, as they stand after
/// an edit ([`split`]): a resource the app has stopped calling waits
/// again. `lazily` as the project was loaded.
pub(crate) fn settle(db: &dyn Db, project: Project, lazily: bool) -> (Vec<File>, Vec<File>) {
    let in_project = project.layout(db) == Layout::Project;
    let waits = |file: &File| {
        let path = file.path(db);
        is_builtin(path) || (lazily && in_project && is_lazy(path))
    };
    let (mut lazy, files): (Vec<File>, Vec<File>) =
        project.files(db).iter().copied().partition(waits);
    lazy.extend(project.lazy(db));
    lazy.sort_by(|a, b| a.path(db).cmp(b.path(db)));
    split(db, project, files, lazy)
}
