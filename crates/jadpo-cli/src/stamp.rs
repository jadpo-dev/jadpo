//! The build stamp (area 18, "Production builds"; docs/compiler-runtime.md
//! §2.8; chunks 8.1o, 8.1o2 and 8.1o3): what `jadpo build` puts in a
//! deployable and `jadpo check` writes in the manifest, so an event's
//! build id finds the manifest that explains it.
//!
//! A build id is `b_` and the first twelve hex digits of a SHA-256 over
//! the source it is built from, the compiler, the target and the package
//! lock ([`build_id`]). The source is the deployable's program as it is
//! compiled from what it reaches (chunk 8.1o3; [`program`]): the Rust its
//! callables become, as the text of its tokens, and its plan's bytes,
//! with the deployable's name and each store's migrations, which it
//! compares as it starts. So a change it doesn't reach leaves its id
//! alone, and two deployables of one app never share one. A change that
//! moves a callable it reaches to other lines is a change to it: its
//! frames name those lines.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use jadpo_check::deployables::Deployable;
use jadpo_graph::manifest::{DeployableStamp, Source};
use jadpo_plan::Plan;
use sha2::{Digest, Sha256};

/// Each store's migrations, by the store's connection, in the order they
/// apply: each one's name and digest.
pub type Stores = BTreeMap<String, Vec<(String, String)>>;

/// Area 18's build id: `b_` and the first twelve hex digits of a SHA-256
/// over the source's digest, the compiler, the target and the package
/// lock.
pub fn build_id(source: &str, compiler: &str, target: &str, lock: &[u8]) -> String {
    let mut hasher = Sha256::new();
    for part in [
        b"jadpo build id 2".as_slice(),
        source.as_bytes(),
        compiler.as_bytes(),
        target.as_bytes(),
        lock,
    ] {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    format!("b_{}", &hex(&hasher.finalize())[..12])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The migrations of each of `project`'s stores it has a connection to. A
/// store it has left, with only retired tables behind (area 5,
/// "Migrations"), holds nothing a deployable reads.
pub fn stores(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Stores {
    let databases = jadpo_check::data::connections(db, project).databases();
    jadpo_check::data::migrations::store_steps(jadpo_check::data::migrations::migrations(
        db, project,
    ))
    .into_iter()
    .filter(|(store, _)| databases.contains(store))
    .map(|(store, migrations)| {
        let migrations = migrations
            .into_iter()
            .map(|migration| (migration.name, migration.digest))
            .collect();
        (store, migrations)
    })
    .collect()
}

/// A deployable's program: its plan, holding only what it reaches, which
/// records its build id.
pub struct Program {
    pub plan: Plan,
    pub build: String,
}

/// `deployable`'s program, one of `project`'s, which checked without
/// errors, and its build id. `Err` with why, which is Jadpo's own mistake:
/// its plan names what it doesn't hold, or a form isn't compiled.
pub fn program(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    deployable: &Deployable,
    compiler: &str,
    lock: &[u8],
    stores: &Stores,
) -> Result<Program, String> {
    let plan =
        Plan::for_deployable(db, project, deployable).map_err(|unkept| unkept.to_string())?;
    let written = jadpo_codegen::unprinted(&plan).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut part = |bytes: &[u8]| {
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    part(b"deployable");
    part(deployable.name.as_bytes());
    // What a build with the `testing` feature holds isn't the
    // deployable's.
    for (path, bytes) in &written.files {
        if path.ends_with("plan-testing.bin") {
            continue;
        }
        part(path.as_bytes());
        part(bytes);
    }
    for (store, migrations) in stores {
        part(store.as_bytes());
        for (name, digest) in migrations {
            part(name.as_bytes());
            part(digest.as_bytes());
        }
    }
    let source = hex(&hasher.finalize());
    let build = build_id(&source, compiler, deployable.builds_for().name(), lock);
    Ok(Program {
        plan: plan.with_build(build.clone()),
        build,
    })
}

/// Each of the project's deployables as the manifest lists it: the
/// target `jadpo build` builds it for, its build id, which a project with
/// errors, which builds nothing, has none of, and the stores on the
/// server's own disk and the Matter connection it reaches, which keep it
/// on one server.
pub fn deployables(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    errors: usize,
    compiler: &str,
    lock: &[u8],
) -> Vec<DeployableStamp> {
    let stores = (errors == 0).then(|| stores(db, project));
    let kinds = jadpo_check::data::connections(db, project);
    let reaches = jadpo_check::deployables::reaches(db, project);
    jadpo_check::deployables::deployables(db, project)
        .list
        .iter()
        .zip(reaches)
        .map(|(deployable, reached)| DeployableStamp {
            name: deployable.name.clone(),
            target: deployable.builds_for().name().to_string(),
            one_server: reached
                .connections
                .keys()
                .filter(|name| {
                    // A Matter connection's fabric, which one server holds
                    // (area 11, "Where it runs"; chunk MT1).
                    kinds.kind(name) == Some(jadpo_check::data::ConnectionKind::Matter)
                        || (kinds.kind(name) == Some(jadpo_check::data::ConnectionKind::Files)
                            && jadpo_check::data::files_connections(db, project)
                                .iter()
                                .any(|store| {
                                    store.name == **name && store.driver == jadpo_std::Driver::Disk
                                }))
                })
                .cloned()
                .collect(),
            build: stores.as_ref().and_then(|stores| {
                program(db, project, deployable, compiler, lock, stores)
                    .ok()
                    .map(|program| program.build)
            }),
        })
        .collect()
}

/// The commit the project at `root` is at, and whether its tree holds
/// changes the commit doesn't (`build/` and `.jadpo/` aside): no commit,
/// and changed, when git doesn't track the project.
pub fn commit(root: &Path) -> Source {
    Asked::of(root).answer()
}

/// Git asked for [`commit`]'s answer, which it works out while the caller
/// does something else. Starting git takes longer than its answers do, so
/// its three questions are asked at once.
#[derive(Debug)]
pub struct Asked {
    commit: Option<Child>,
    tracked: Option<Child>,
    changes: Option<Child>,
}

impl Asked {
    pub fn of(root: &Path) -> Asked {
        let git = |args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        };
        Asked {
            commit: git(&["rev-parse", "HEAD"]),
            tracked: git(&["ls-files", "--error-unmatch", jadpo_db::PROJECT_FILE]),
            changes: git(&[
                "status",
                "--porcelain",
                "--",
                ".",
                ":(exclude)build",
                ":(exclude).jadpo",
            ]),
        }
    }

    pub fn answer(self) -> Source {
        // Each is waited for, whatever the others say.
        let [commit, tracked, changes] = [self.commit, self.tracked, self.changes].map(|git| {
            git?.wait_with_output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        });
        match (commit, tracked) {
            (Some(commit), Some(_)) => Source {
                commit: Some(commit),
                modified: changes.is_none_or(|changes| !changes.is_empty()),
            },
            _ => Source {
                commit: None,
                modified: true,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In a repository of its own: no commit, then one, then a change, and
    /// what `jadpo` writes itself is none.
    #[test]
    fn a_commit_is_the_projects_and_says_whether_its_tree_changed() {
        let root = std::env::temp_dir().join(format!("jadpo-stamp-commit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("build")).expect("its folder");
        let write =
            |path: &str, text: &str| std::fs::write(root.join(path), text).expect("written");
        let git = |args: &[&str]| {
            let ran = Command::new("git").arg("-C").arg(&root).args(args).output();
            assert!(ran.expect("git runs").status.success(), "{args:?}");
        };
        let source = |commit: Option<String>, modified| Source { commit, modified };
        git(&["init", "-q"]);
        write(jadpo_db::PROJECT_FILE, "application {}\n");
        assert_eq!(commit(&root), source(None, true));
        write("notes.txt", "one\n");
        git(&["add", "notes.txt"]);
        let who = [
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ];
        git(&[&who[..], &["commit", "-qm", "notes"]].concat());
        // A commit, but not of the project.
        assert_eq!(commit(&root), source(None, true));
        git(&["add", jadpo_db::PROJECT_FILE]);
        git(&[&who[..], &["commit", "-qm", "project"]].concat());
        write("build/manifest.json", "{}\n");
        let clean = commit(&root);
        assert_eq!(clean.commit.as_ref().map(String::len), Some(40));
        assert!(!clean.modified);
        write("notes.txt", "two\n");
        assert_eq!(commit(&root), source(clean.commit, true));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_build_id_digests_the_source_the_compiler_the_target_and_the_lock() {
        let id = build_id("4b1d", "0.1.0", "native", b"");
        assert!(
            id.starts_with("b_")
                && id.len() == 14
                && id[2..].chars().all(|c| c.is_ascii_hexdigit()),
            "{id}"
        );
        assert_eq!(id, build_id("4b1d", "0.1.0", "native", b""));
        for other in [
            build_id("4b1e", "0.1.0", "native", b""),
            build_id("4b1d", "0.1.1", "native", b""),
            build_id("4b1d", "0.1.0", "wasm", b""),
            build_id("4b1d", "0.1.0", "native", b"link ../couriers\n"),
        ] {
            assert_ne!(id, other);
        }
    }
}
