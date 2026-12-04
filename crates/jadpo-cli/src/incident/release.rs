//! Rebuilding a build another release of Jadpo made (area 18, "Production
//! builds"; area 14, "Fetching a release"; chunk E4).
//!
//! A build id digests the Rust its callables become, so only the release
//! that made a build can make it again. When an event's stamp names
//! another release, `jadpo incident` fetches it as the launcher fetches a
//! pinned release, into the same cache and through the same two checks
//! (the SHA-256 the release publishes, and its attestation), and runs it
//! on the event's commit: the commit's files are written to a folder of
//! their own, the release's `jadpo check` writes its manifest there,
//! judging date rules on the commit's day, and its `jadpo path --json`
//! decodes each path the events carry, as that release draws it. What it
//! gives is read as the manifest and `jadpo path` write it, every value of
//! the form this one checks, and kept in `build/incident/<commit>.json`
//! as this release's own rebuild is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use super::events::{is_build, is_file};
use super::follow::{self, Built, Node, path_of};
use crate::releases::{self, Cache, Release};

/// The most releases one run fetches, so log text naming many can't make
/// it fetch them all.
pub const MOST_FETCHED: usize = 3;

/// The most declarations read from a release's manifest.
const MOST_NODES: usize = 200_000;

/// Gives the `jadpo` of the release `version`, fetching it when it isn't
/// kept: what [`follow::rebuild`] runs a build another release made with.
pub struct Releases<'e> {
    env: &'e jadpo_term::Environment,
    network: &'e dyn releases::Network,
    attest: &'e dyn crate::attestation::Attest,
    target: &'e str,
    /// The releases asked for so far, and what each gave.
    asked: BTreeMap<String, Result<PathBuf, String>>,
}

impl<'e> Releases<'e> {
    pub fn new(
        env: &'e jadpo_term::Environment,
        network: &'e dyn releases::Network,
        attest: &'e dyn crate::attestation::Attest,
        target: &'e str,
    ) -> Releases<'e> {
        Releases {
            env,
            network,
            attest,
            target,
            asked: BTreeMap::new(),
        }
    }

    /// The `jadpo` of release `version`, or why it can't be had.
    pub fn get(&mut self, version: &str) -> Result<PathBuf, String> {
        if let Some(asked) = self.asked.get(version) {
            return asked.clone();
        }
        let got = if Release::parse(version).is_none() {
            Err(format!("`{version}` isn't a release's version"))
        } else if self.asked.len() >= MOST_FETCHED {
            Err(format!(
                "only {MOST_FETCHED} releases are fetched a run, and the events name more"
            ))
        } else {
            self.fetch(version)
        };
        self.asked.insert(version.to_string(), got.clone());
        got
    }

    fn fetch(&self, version: &str) -> Result<PathBuf, String> {
        let Some(release) = Release::parse(version) else {
            return Err(format!("`{version}` isn't a release's version"));
        };
        let Some(home) = crate::package_cache::home(self.env) else {
            return Err(
                "there is no cache folder to keep it in, since none of `XDG_CACHE_HOME`, `HOME` and `LOCALAPPDATA` is set"
                    .to_string(),
            );
        };
        let cache = Cache::new(&std::path::absolute(&home).unwrap_or(home), self.target);
        cache
            .install(release, self.network, self.attest, &Said)
            .map_err(|(_, why)| why.trim_end_matches('.').to_string())
    }
}

/// How a release's fetch shows: on the command's live line, with a bar
/// once the archive's size is known, or a line on stderr where it doesn't
/// animate, as `jadpo build` fetching its toolchain does.
struct Said;

impl releases::Report for Said {
    fn fetching(&self, release: Release) {
        crate::run::announce(&format!(
            "Fetching Jadpo {release} for {}",
            crate::toolchain::HOST
        ));
    }

    fn progress(&self, done: u64, total: Option<u64>) {
        crate::run::progress(total.map(|total| (done, total)));
    }
}

/// The files of a commit, written to a folder of their own, which is
/// removed when it is dropped.
struct Tree {
    /// The folder made for them.
    made: PathBuf,
    /// The project in it, named as the project's own folder is, since an
    /// application with no name of its own is named after it.
    path: PathBuf,
}

impl Tree {
    fn write(root: &Path, commit: &str) -> Result<Tree, String> {
        let made = std::env::temp_dir().join(format!(
            "jadpo-incident-{}-{}",
            std::process::id(),
            follow::short(commit)
        ));
        let _ = std::fs::remove_dir_all(&made);
        let name = root
            .file_name()
            .map_or_else(|| "project".into(), std::ffi::OsStr::to_os_string);
        let tree = Tree {
            path: made.join(name),
            made,
        };
        let files = crate::before::tree(root, commit);
        if files.files.is_empty() {
            return Err(format!(
                "the files of {} couldn't be read from git",
                follow::short(commit)
            ));
        }
        for (file, text) in &files.files {
            let Ok(text) = text else { continue };
            // git names paths inside the project; nothing else is written.
            if file.starts_with('/') || file.split('/').any(|part| part.is_empty() || part == "..")
            {
                continue;
            }
            let at = tree.path.join(file);
            if let Some(folder) = at.parent() {
                std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
            }
            std::fs::write(&at, text).map_err(|error| error.to_string())?;
        }
        Ok(tree)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.made);
    }
}

/// The build of `commit` that release `version`, kept at `binary`, makes,
/// holding the paths `wanted` its builds decode: kept from an earlier
/// run, or made now with that release and kept. `Err` says why it
/// couldn't be.
pub fn built_by(
    root: &Path,
    commit: &str,
    version: &str,
    binary: &Path,
    wanted: &[(String, String)],
    env: &jadpo_term::Environment,
) -> Result<Built, String> {
    if let Some(kept) = follow::kept(root, commit, version, wanted) {
        return Ok(kept);
    }
    let tree = Tree::write(root, commit)?;
    let seconds = follow::commit_seconds(root, commit).to_string();
    let run = |args: &[&str]| {
        let mut command = Command::new(binary);
        command
            .args(args)
            .current_dir(&tree.path)
            .env_clear()
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        for (key, value) in env.vars() {
            command.env(key, value);
        }
        command
            // It runs the commit itself rather than hand it to another.
            .env(crate::launcher::LAUNCHED, version)
            // Its date rules judged on the commit's day, as a build is.
            .env("SOURCE_DATE_EPOCH", &seconds)
            .output()
            .map_err(|error| format!("Jadpo {version} couldn't start: {error}"))
    };
    run(&["check", "--json"])?;
    let manifest = std::fs::read_to_string(tree.path.join("build/manifest.json"))
        .map_err(|_| format!("Jadpo {version}'s `jadpo check` wrote no manifest"))?;
    let (nodes, builds) = read_manifest(&manifest)
        .ok_or_else(|| format!("Jadpo {version} wrote a manifest this one can't read"))?;
    let mut paths = BTreeMap::new();
    for (build, number) in wanted {
        if !builds.iter().any(|(_, id)| id == build) {
            continue;
        }
        let output = run(&["path", build, number, "--json"])?;
        let Ok(document) = serde_json::from_slice::<Value>(&output.stdout) else {
            continue;
        };
        let kept = if output.status.success() {
            document["data"].clone()
        } else {
            let reason = document["diagnostics"][0]["reason"]
                .as_str()
                .unwrap_or("It isn't a path of the build.");
            json!({ "unread": reason })
        };
        paths.insert(path_of(build, number), kept);
    }
    let built = Built {
        commit: commit.to_string(),
        nodes,
        builds,
        compiler: version.to_string(),
        paths,
    };
    // A fetched release is the one its version names: its archive is
    // checked against the digest the release publishes.
    follow::keep(root, &built, version);
    Ok(built)
}

/// Each deployable's name and build id.
type Builds = Vec<(String, String)>;

/// The declarations and each deployable's build id from a manifest
/// `jadpo check` wrote (area 18, "The manifest"), as format 2 holds them;
/// `None` when it isn't one.
fn read_manifest(text: &str) -> Option<(Vec<Node>, Builds)> {
    let manifest: Value = serde_json::from_str(text).ok()?;
    if manifest["format"] != 2 {
        return None;
    }
    let builds = manifest["deployables"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, deployable)| {
            let build = deployable["build"].as_str()?;
            (is_build(build) && super::events::is_word(name))
                .then(|| (name.clone(), build.to_string()))
        })
        .collect();
    let nodes = manifest["nodes"]
        .as_array()?
        .iter()
        .take(MOST_NODES)
        .filter_map(|node| {
            let text = |name: &str| node.get(name)?.as_str().map(str::to_string);
            let lines = node.get("lines")?.as_array()?;
            let line = |at: usize| u32::try_from(lines.get(at)?.as_u64()?).ok();
            let file = text("file")?;
            is_file(&file).then_some(())?;
            Some(Node {
                id: text("id")?,
                kind: text("kind")?,
                name: text("name")?,
                file,
                lines: (line(0)?, line(1)?),
            })
        })
        .collect();
    Some((nodes, builds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::releases::tests::{Attested, Served, serve, tempdir};

    const TARGET: &str = "aarch64-apple-darwin";

    fn env(cache: &Path) -> jadpo_term::Environment {
        jadpo_term::Environment::empty().with_var("XDG_CACHE_HOME", &cache.display().to_string())
    }

    /// A release whose archive isn't the one it publishes is never kept or
    /// run, and the command says why.
    #[test]
    fn a_release_that_fails_its_checks_is_not_run() {
        let dir = tempdir::Dir::new();
        let mut served = Served::default();
        serve(
            &mut served,
            "0.4.2",
            TARGET,
            b"#!/bin/sh\n",
            Some(&"0".repeat(64)),
        );
        let env = env(dir.path());
        let mut releases = Releases::new(&env, &served, &Attested(None), TARGET);
        let why = releases.get("0.4.2").expect_err("refused");
        assert!(why.contains("SHA-256"), "{why}");
        assert!(!dir.path().join("jadpo/releases/0.4.2").exists());
    }

    /// A release whose checks pass is kept where the launcher keeps it,
    /// fetched once however many events name it.
    #[test]
    fn a_release_is_fetched_once_into_the_launchers_cache() {
        let dir = tempdir::Dir::new();
        let mut served = Served::default();
        serve(&mut served, "0.4.2", TARGET, b"#!/bin/sh\n", None);
        let env = env(dir.path());
        let mut releases = Releases::new(&env, &served, &Attested(None), TARGET);
        let binary = releases.get("0.4.2").expect("fetched");
        assert_eq!(binary, dir.path().join("jadpo/releases/0.4.2/jadpo"));
        let asked = served.asked.lock().expect("asked").len();
        assert_eq!(releases.get("0.4.2"), Ok(binary));
        assert_eq!(served.asked.lock().expect("asked").len(), asked);
    }

    /// Only a few releases are fetched a run, and a version that isn't a
    /// release's is never asked for.
    #[test]
    fn a_run_fetches_few_releases_and_only_real_versions() {
        let dir = tempdir::Dir::new();
        let served = Served::default();
        let env = env(dir.path());
        let mut releases = Releases::new(&env, &served, &Attested(None), TARGET);
        for version in ["0.1.0", "0.1.1", "0.1.2"] {
            assert!(releases.get(version).is_err());
        }
        let why = releases.get("0.1.3").expect_err("not fetched");
        assert!(why.contains("only 3 releases"), "{why}");
        let why = releases.get("0.1.0-rc.1").expect_err("not a release");
        assert!(why.contains("isn't a release's version"), "{why}");
        assert_eq!(served.asked.lock().expect("asked").len(), 3);
    }

    #[test]
    fn a_manifest_is_read_as_format_2_holds_it() {
        let text = r#"{"format":2,"compiler":"0.4.2","errors":0,
            "deployables":{"shop":{"target":"native","build":"b_0123456789ab"},"bad":{"build":"--x"}},
            "nodes":[{"id":"action price_line","kind":"action","name":"price_line","file":"domains/ordering/actions/price_line.jadpo","lines":[4,7]},
                     {"id":"action evil","kind":"action","name":"evil","file":"../../etc/passwd.jadpo","lines":[1,2]}]}"#;
        let (nodes, builds) = read_manifest(text).expect("read");
        assert_eq!(builds, [("shop".to_string(), "b_0123456789ab".to_string())]);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].lines, (4, 7));
        assert!(read_manifest(&text.replace("\"format\":2", "\"format\":3")).is_none());
    }
}
