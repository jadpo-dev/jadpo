//! Where an event's line was, and where that code is now (area 17,
//! "Production incidents after the code has changed"; area 18, "Production
//! builds" and "Stable identity").
//!
//! The build is rebuilt, not shipped: its commit's source is read from git
//! and checked with this compiler, its deployables' build ids worked out
//! as `jadpo build` works them out (without rustc), and kept in
//! `build/incident/<commit>.json`, so each commit is built once by each
//! compiler: what is kept names the compiler that made it as the package
//! cache tells compilers apart, so a `jadpo` rebuilt at the same version
//! never takes an older one's build ids for its own. The
//! event's innermost `.jadpo` frame names a declaration of that build by
//! its file, line and label; its node's id is its key, the name it was
//! born with, which the identity registry keeps through renames and
//! moves. The same key in today's manifest is where it is now. The lines
//! of the two are compared so the line is followed through edits around
//! it, and when the line itself changed, or the declaration is gone, or
//! the line now sits in a declaration that is new, the answer says so
//! rather than guessing.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::events::{Event, Place};
use crate::help::VERSION;

/// The version of what `build/incident/<commit>.json` keeps: 2 since it
/// keeps the version of Jadpo that rebuilt it and the paths decoded
/// against its builds (chunk E4); 3 since it keeps which compiler rebuilt
/// it, `rebuiltBy`, as well as its version.
const KEPT_FORMAT: u64 = 3;

/// The longest declaration whose lines are compared line by line.
const MOST_COMPARED: usize = 4_000;

/// A declaration as a manifest places it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Its key: `action price_line`, the name it was born with.
    pub id: String,
    pub kind: String,
    /// Its name as written in that build.
    pub name: String,
    pub file: String,
    /// The first and last line it covers.
    pub lines: (u32, u32),
}

/// What a commit's build gives the command.
#[derive(Clone, Debug, Default)]
pub struct Built {
    /// The commit, whole.
    pub commit: String,
    pub nodes: Vec<Node>,
    /// Each deployable's name and build id.
    pub builds: Vec<(String, String)>,
    /// The version of Jadpo it was rebuilt with: this one's, or the
    /// release the event's build names.
    pub compiler: String,
    /// The paths decoded against its builds, by [`path_of`]: `jadpo path
    /// --json`'s data, or `{"unread": <why>}` for a number that isn't a
    /// path of the build.
    pub paths: BTreeMap<String, Value>,
}

/// How [`Built::paths`] names path `number` of `build`.
pub fn path_of(build: &str, number: &str) -> String {
    format!("{build} {number}")
}

impl Built {
    /// Whether it holds every path of `wanted` its builds can decode.
    fn covers(&self, wanted: &[(String, String)]) -> bool {
        wanted
            .iter()
            .filter(|(build, _)| self.builds.iter().any(|(_, id)| id == build))
            .all(|(build, number)| self.paths.contains_key(&path_of(build, number)))
    }
}

/// The commit's build as `build/incident/<commit>.json` keeps it, when it
/// was rebuilt by `by` and holds the paths `wanted`. `by` is the compiler
/// as [`this_compiler`] or a fetched release's version names it, never
/// the version alone: two `jadpo`s of one version can make different
/// build ids.
pub fn kept(root: &Path, commit: &str, by: &str, wanted: &[(String, String)]) -> Option<Built> {
    std::fs::read_to_string(root.join(kept_path(commit)))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|kept| kept["rebuiltBy"] == by && kept["format"] == KEPT_FORMAT)
        .and_then(|kept| read_kept(&kept, commit))
        .filter(|built| built.covers(wanted))
}

fn kept_path(commit: &str) -> String {
    format!("build/incident/{commit}.json")
}

/// This `jadpo`, as what it keeps is told apart from what another made:
/// its version and its binary (the package cache's key), since a rebuilt
/// compiler keeps its version.
pub fn this_compiler() -> String {
    crate::package_cache::compiler()
}

/// Keeps `built`, rebuilt by `by`, in `build/incident/<commit>.json`.
pub fn keep(root: &Path, built: &Built, by: &str) {
    let kept = json!({
        "format": KEPT_FORMAT,
        "compiler": built.compiler,
        "rebuiltBy": by,
        "commit": built.commit,
        "builds": built.builds.iter().map(|(name, id)| json!([name, id])).collect::<Vec<_>>(),
        "nodes": built.nodes.iter().map(|node| json!([node.id, node.kind, node.name, node.file, node.lines.0, node.lines.1])).collect::<Vec<_>>(),
        "paths": built.paths,
    });
    // What can't be kept is made again next time.
    let _ = crate::derived::put(root, &kept_path(&built.commit), &format!("{kept}\n"));
}

/// The declarations `graph` places.
pub fn nodes(graph: &jadpo_graph::Graph) -> Vec<Node> {
    graph
        .ids()
        .filter_map(|id| {
            let node = graph.node(id);
            let place = node.place.as_ref()?;
            Some(Node {
                id: node.key.as_str().to_string(),
                kind: node.kind.word().to_string(),
                name: node.name.clone(),
                file: place.file.clone(),
                lines: place.lines,
            })
        })
        .collect()
}

/// Runs git in `root`; its output when it succeeds.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// When the commit was made, in seconds since 1970, which its build
/// judged date rules on.
pub fn commit_seconds(root: &Path, commit: &str) -> i64 {
    git(root, &["show", "-s", "--format=%ct", commit])
        .and_then(|out| out.trim().parse().ok())
        .unwrap_or(0)
}

/// The day the commit was made.
fn commit_day(root: &Path, commit: &str) -> i32 {
    i32::try_from(commit_seconds(root, commit).div_euclid(86_400)).unwrap_or(0)
}

/// The build of `commit`, a whole commit's name, with this compiler,
/// holding the paths `wanted` its builds decode: kept from an earlier run
/// of this compiler, or made now and kept.
pub fn built(root: &Path, commit: &str, wanted: &[(String, String)]) -> Built {
    let by = this_compiler();
    if let Some(kept) = kept(root, commit, &by, wanted) {
        return kept;
    }
    let files = crate::before::tree(root, commit);
    let lock = files
        .files
        .get(jadpo_db::LOCK)
        .and_then(|text| text.as_ref().ok())
        .map(|text| text.as_bytes().to_vec())
        .unwrap_or_default();
    let mut loaded = jadpo_db::load_files(root.to_path_buf(), &files);
    loaded.set_judged_on(Some(commit_day(root, commit)));
    let errors = jadpo_check::check(&loaded.db, loaded.project).len();
    let graph = jadpo_check::graph::graph(&loaded.db, loaded.project);
    let builds: Vec<(String, String)> =
        crate::stamp::deployables(&loaded.db, loaded.project, errors, VERSION, &lock)
            .into_iter()
            .filter_map(|deployable| Some((deployable.name, deployable.build?)))
            .collect();
    let mut paths = BTreeMap::new();
    for (build, number) in wanted {
        if !builds.iter().any(|(_, id)| id == build) {
            continue;
        }
        let decoded = crate::path::decode(
            &loaded.db,
            loaded.project,
            graph.as_ref(),
            &lock,
            build,
            number,
        );
        let kept = match decoded {
            Ok(data) => data,
            Err(crate::path::Undecoded::Unread(why)) => json!({ "unread": why }),
            Err(_) => continue,
        };
        paths.insert(path_of(build, number), kept);
    }
    let made = Built {
        commit: commit.to_string(),
        nodes: nodes(graph.as_ref()),
        builds,
        compiler: VERSION.to_string(),
        paths,
    };
    keep(root, &made, &by);
    made
}

fn read_kept(kept: &Value, commit: &str) -> Option<Built> {
    let builds = kept["builds"]
        .as_array()?
        .iter()
        .map(|pair| {
            Some((
                pair.get(0)?.as_str()?.to_string(),
                pair.get(1)?.as_str()?.to_string(),
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let nodes = kept["nodes"]
        .as_array()?
        .iter()
        .map(|node| {
            let text = |at: usize| node.get(at)?.as_str().map(str::to_string);
            let line = |at: usize| node.get(at)?.as_u64().and_then(|n| u32::try_from(n).ok());
            Some(Node {
                id: text(0)?,
                kind: text(1)?,
                name: text(2)?,
                file: text(3)?,
                lines: (line(4)?, line(5)?),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let paths = kept["paths"]
        .as_object()?
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    Some(Built {
        commit: commit.to_string(),
        nodes,
        builds,
        compiler: kept["compiler"].as_str()?.to_string(),
        paths,
    })
}

/// What the event's build is to this checkout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rebuilt {
    /// Rebuilt from its commit with this compiler, to the same build id.
    Matches,
    /// Rebuilt to other build ids, so what ran wasn't this commit's source
    /// as it is here (a lock or package that differed).
    Differs,
    /// Built by another version of Jadpo, which couldn't be fetched or
    /// run, and why, so its id can't be checked; the frames and names in
    /// the event are still exact.
    OtherCompiler(String, String),
    /// Built from a tree with changes its commit doesn't hold.
    ModifiedTree,
    /// Built where git didn't track the project.
    NoCommit,
    /// Its commit isn't in this repository.
    CommitMissing,
    /// The event names no build.
    NoBuild,
}

impl Rebuilt {
    pub fn word(&self) -> &'static str {
        match self {
            Rebuilt::Matches => "matches",
            Rebuilt::Differs => "differs",
            Rebuilt::OtherCompiler(..) => "other_compiler",
            Rebuilt::ModifiedTree => "modified_tree",
            Rebuilt::NoCommit => "no_commit",
            Rebuilt::CommitMissing => "commit_missing",
            Rebuilt::NoBuild => "no_build",
        }
    }
}

/// Where the line is now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    /// The declaration's code is as it was: the same line, wherever the
    /// declaration now is and whatever it is now called.
    Unchanged(At),
    /// The declaration changed since. `line` is the line followed through
    /// the change, or `None` when the line itself changed and `at` is the
    /// declaration's first.
    Changed {
        at: At,
        followed: bool,
        /// Commits since the build's that changed it, when git can say.
        commits: Option<usize>,
        /// Whether the working tree changes it too.
        uncommitted: bool,
    },
    /// The line left the declaration for one that is new since.
    Split { at: At, into: String },
    /// Nothing has the declaration's identity now.
    Removed,
    /// It can't be followed, and why.
    Unknown(String),
}

impl Now {
    pub fn word(&self) -> &'static str {
        match self {
            Now::Unchanged(_) => "unchanged",
            Now::Changed { .. } => "changed",
            Now::Split { .. } => "split",
            Now::Removed => "removed",
            Now::Unknown(_) => "unknown",
        }
    }
}

/// A place now, and what about the declaration changed besides its code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct At {
    pub file: String,
    pub line: u32,
    /// Its name then, when it is called something else now.
    pub renamed_from: Option<String>,
    /// Its file then, when it is in another now.
    pub moved_from: Option<String>,
}

/// The declaration of `built` the place `place` is in.
pub fn declaration<'b>(built: &'b Built, place: &Place) -> Option<&'b Node> {
    let mut found: Vec<&Node> = built
        .nodes
        .iter()
        .filter(|node| {
            node.file == place.file
                && node.lines.0 <= place.line
                && place.line <= node.lines.1
                && node.kind == place.kind()
        })
        .collect();
    // The innermost, and the one named as the frame names it.
    found.sort_by_key(|node| (node.name != place.name(), node.lines.1 - node.lines.0));
    found.first().copied()
}

/// Where `place`, a line of `then`'s build, is in `now`, the project at
/// `root` today.
pub fn follow(root: &Path, then: &Built, now: &[Node], place: &Place) -> Now {
    let Some(was) = declaration(then, place) else {
        return Now::Unknown(format!(
            "the build at {} has no {} at {}:{}",
            short(&then.commit),
            place.label,
            place.file,
            place.line
        ));
    };
    let Some(is) = now.iter().find(|node| node.id == was.id) else {
        return Now::Removed;
    };
    let then_text = crate::before::file_at(root, &then.commit, &was.file).unwrap_or_default();
    let now_text = std::fs::read_to_string(root.join(&is.file)).unwrap_or_default();
    let then_lines = lines_of(&then_text, was.lines);
    let now_lines = lines_of(&now_text, is.lines);
    let offset = (place.line - was.lines.0) as usize;
    let renamed_from = (was.name != is.name).then(|| was.name.clone());
    // A declaration's file is named after it, so a rename moves it too:
    // only another folder is a move of its own.
    let folder = |file: &str| {
        file.rsplit_once('/')
            .map_or("", |(folder, _)| folder)
            .to_string()
    };
    let moved_from = (folder(&was.file) != folder(&is.file)).then(|| was.file.clone());
    let at = |line: u32| At {
        file: is.file.clone(),
        line,
        renamed_from: renamed_from.clone(),
        moved_from: moved_from.clone(),
    };
    let renamed: Vec<String> = then_lines
        .iter()
        .map(|line| line.replace(&was.name, &is.name))
        .collect();
    if renamed == now_lines {
        return Now::Unchanged(at(is.lines.0 + offset as u32));
    }
    let followed = matched(&then_lines, &now_lines)
        .into_iter()
        .find_map(|(from, to)| (from == offset).then_some(to));
    if followed.is_none()
        && let Some((node, line)) = moved_into(root, then, now, then_lines.get(offset))
    {
        return Now::Split {
            at: At {
                file: node.file.clone(),
                line,
                renamed_from: None,
                moved_from: None,
            },
            into: format!("{} {}", node.kind, node.name),
        };
    }
    let range = format!("-L{},{}:{}", is.lines.0, is.lines.1, is.file);
    let since = format!("{}..HEAD", then.commit);
    let commits = git(root, &["log", "-s", "--format=%H", &range, &since])
        .map(|out| out.lines().filter(|line| !line.is_empty()).count());
    let uncommitted = git(root, &["diff", "--quiet", "HEAD", "--", &is.file]).is_none();
    Now::Changed {
        at: at(followed.map_or(is.lines.0, |to| is.lines.0 + to as u32)),
        followed: followed.is_some(),
        commits,
        uncommitted,
    }
}

/// The line `line`, a line of the declaration as it was, sits in now, in a
/// callable that is new since `then`: what a split leaves.
fn moved_into<'n>(
    root: &Path,
    then: &Built,
    now: &'n [Node],
    line: Option<&String>,
) -> Option<(&'n Node, u32)> {
    let wanted = line?.trim();
    // A brace or a word could be anywhere.
    if wanted.len() < 8 {
        return None;
    }
    let mut found = Vec::new();
    for node in now.iter().filter(|node| {
        matches!(
            node.kind.as_str(),
            "action" | "function" | "query" | "subscriber" | "fixture" | "schedule"
        ) && !then.nodes.iter().any(|was| was.id == node.id)
    }) {
        let text = std::fs::read_to_string(root.join(&node.file)).unwrap_or_default();
        for (at, written) in lines_of(&text, node.lines).iter().enumerate() {
            if written.trim() == wanted {
                found.push((node, node.lines.0 + at as u32));
            }
        }
    }
    match found.as_slice() {
        [one] => Some(*one),
        _ => None,
    }
}

/// Lines `first` to `last` of `text`, 1-based, each without what ends it.
pub fn lines_of(text: &str, (first, last): (u32, u32)) -> Vec<String> {
    text.lines()
        .skip(first.saturating_sub(1) as usize)
        .take((last.saturating_sub(first) + 1) as usize)
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// The lines `a` and `b` share, in order, as pairs of their indexes: the
/// longest common subsequence, so a line is followed past lines added or
/// removed around it.
fn matched(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    if a.len() > MOST_COMPARED || b.len() > MOST_COMPARED {
        return Vec::new();
    }
    let (n, m) = (a.len(), b.len());
    let mut table = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            table[i][j] = if a[i] == b[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < n && j < m {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

/// The first seven digits of a commit.
pub fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// What the event's build is to this checkout, and that build when it
/// could be made, holding the paths `wanted` its builds decode. A build
/// made by another release of Jadpo is rebuilt with that release, which
/// `release` gives (fetched and checked, as the launcher fetches a pinned
/// release) and [`super::release::built_by`] runs; when it can't be had,
/// it is rebuilt with this one so its line can still be followed.
pub fn rebuild(
    root: &Path,
    event: &Event,
    wanted: &[(String, String)],
    release: &mut dyn FnMut(&str) -> Result<std::path::PathBuf, String>,
    env: &jadpo_term::Environment,
) -> (Rebuilt, Option<Built>) {
    let Some(build) = &event.build else {
        return (Rebuilt::NoBuild, None);
    };
    if event.modified == Some(true) {
        return (Rebuilt::ModifiedTree, None);
    }
    let Some(commit) = &event.commit else {
        return (Rebuilt::NoCommit, None);
    };
    let Some(full) = crate::before::full_commit(root, commit) else {
        return (Rebuilt::CommitMissing, None);
    };
    let built = match &event.compiler {
        Some(compiler) if compiler != VERSION => {
            let by_release = release(compiler).and_then(|binary| {
                super::release::built_by(root, &full, compiler, &binary, wanted, env)
            });
            match by_release {
                Ok(built) => built,
                Err(why) => {
                    return (
                        Rebuilt::OtherCompiler(compiler.clone(), why),
                        Some(self::built(root, &full, &[])),
                    );
                }
            }
        }
        _ => self::built(root, &full, wanted),
    };
    let rebuilt = if built.builds.iter().any(|(_, id)| id == build) {
        Rebuilt::Matches
    } else {
        Rebuilt::Differs
    };
    (rebuilt, Some(built))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn a_line_is_followed_past_lines_added_around_it() {
        let then = lines("action a() {\n    let x = 1\n    return x * 9\n}");
        let now =
            lines("action a() {\n    // why\n    let x = 1\n    let y = 2\n    return x * 9\n}");
        let pairs = matched(&then, &now);
        assert!(pairs.contains(&(2, 4)), "{pairs:?}");
        assert!(pairs.contains(&(3, 5)), "{pairs:?}");
    }

    #[test]
    fn a_line_that_changed_isnt_followed() {
        let then = lines("action a() {\n    return x * 9\n}");
        let now = lines("action a() {\n    return x * 10\n}");
        assert!(!matched(&then, &now).iter().any(|(from, _)| *from == 1));
    }

    #[test]
    fn lines_of_a_range_are_one_based_and_inclusive() {
        assert_eq!(lines_of("a\nb\nc\nd\n", (2, 3)), ["b", "c"]);
        assert_eq!(lines_of("a\n", (4, 9)), Vec::<String>::new());
    }
}
