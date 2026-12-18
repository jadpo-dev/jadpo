//! `jadpo package outdated` (area 18, "Which packages have a newer release";
//! area 14, "Commands for packages"; chunk K7): every installed package, one
//! line each, against a local registry on this machine and a repository's
//! tags read from a folder. It reads what the registry and the tags say and
//! nothing else: it compiles nothing, runs no package code and changes no
//! file.

use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_db::{Locked, Source, parse_lock, write_lock};
use jadpo_registry::local::{LocalRegistry, ReleaseSeed};
use jadpo_registry::names::{ScopedName, Version};
use jadpo_registry::protocol::Advisory;
use jadpo_term::Environment;

use super::http::tempdir;
use super::packages::git;

fn name(text: &str) -> ScopedName {
    ScopedName::parse(text).unwrap()
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// RFC 3339 for `days` days ago.
fn days_ago(days: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let at = now - days * 86_400;
    let (day, rest) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn with(url: &str, cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(
        &args,
        &Environment::empty()
            .with_var("JADPO_REGISTRY", url)
            .with_cwd(cwd),
    )
}

fn json(url: &str, cwd: &Path, args: &[&str]) -> (serde_json::Value, u8) {
    let mut args = args.to_vec();
    args.push("--json");
    let output = with(url, cwd, &args);
    let document: serde_json::Value = serde_json::from_str(&output.stdout)
        .unwrap_or_else(|_| panic!("JSON: {}{}", output.stdout, output.stderr));
    (document, output.code)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folders");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if entry.file_name() != ".jadpo" && entry.file_name() != "build" {
                copy(&path, &target);
            }
        } else {
            std::fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// Every file under `root`, with its bytes.
fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("a folder")
            .map(|entry| entry.expect("an entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out
}

/// The package's files as a release holds them.
fn snapshot(folder: &Path) -> Vec<(String, Vec<u8>)> {
    jadpo_db::package_files(folder)
        .into_iter()
        .map(|path| {
            let relative = path
                .strip_prefix(folder)
                .unwrap()
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (relative, std::fs::read(&path).unwrap())
        })
        .collect()
}

struct Desk {
    _dir: tempdir::Dir,
    root: PathBuf,
    registry: LocalRegistry,
    url: String,
    _served: jadpo_registry::local::Served,
}

/// The delivery desk as the tests hold it: Resend from the local
/// registry, where `@jadpo/resend` has a release `update` takes, a newer one
/// still waiting its three days and a new major; Amazon SQS from a
/// repository on this machine with newer tags; and its two Postcodes from
/// folders.
fn desk(stem: &str) -> Desk {
    let dir = tempdir::Dir::new(stem);
    let root = dir.path().join("delivery-desk");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/26-delivery-desk"),
        &root,
    );

    // A repository of Amazon SQS's releases, by their tags.
    let sqs = dir.path().join("package-amazon-sqs");
    std::fs::create_dir_all(&sqs).unwrap();
    git(&sqs, &["init", "-q", "-b", "main"]);
    for tag in ["v1.0.0", "v1.1.0", "v1.2.0-rc.1", "v2.0.0"] {
        std::fs::write(sqs.join("RELEASE"), tag).unwrap();
        git(&sqs, &["add", "-A"]);
        git(&sqs, &["commit", "-q", "-m", tag]);
        git(&sqs, &["tag", tag]);
    }

    let registry = LocalRegistry::new();
    registry.publisher("@jadpo", true, true);
    let files = snapshot(&root.join("packages/resend/v1"));
    for (at, released) in [
        ("1.0.0", days_ago(60)),
        ("1.1.0", days_ago(20)),
        ("1.2.0", days_ago(1)),
        ("2.0.0", days_ago(10)),
    ] {
        let mut seed = ReleaseSeed::new(name("@jadpo/resend"), version(at), files.clone());
        seed.released_at = released;
        registry.release(seed);
    }
    registry.advisory(Advisory {
        id: "ADV-3".into(),
        package: name("@jadpo/resend"),
        declarations: vec!["Resend.emails.send".into()],
        from: version("1.0.0"),
        to: version("1.0.0"),
        summary: "Sends the reply-to header unescaped.".into(),
        copies: Vec::new(),
    });
    let served = registry.serve().expect("serves");
    let url = served.url();

    // The lock as if Resend had come from the registry and Amazon SQS from
    // the repository above: the same folders, so the same digests.
    let lock = parse_lock(&std::fs::read_to_string(root.join("jadpo.lock")).unwrap()).unwrap();
    let lines: Vec<Locked> = lock
        .into_iter()
        .map(|line| {
            let source = match line.source {
                Source::Git {
                    version, digest, ..
                } if line.package == "Resend.v1" => Source::Registry {
                    version,
                    name: "@jadpo/resend".to_string(),
                    digest,
                },
                Source::Git {
                    version,
                    digest,
                    tag,
                    commit,
                    ..
                } => Source::Git {
                    version,
                    digest,
                    repository: sqs.to_string_lossy().into_owned(),
                    tag,
                    commit,
                },
                other => other,
            };
            Locked {
                package: line.package,
                source,
            }
        })
        .collect();
    std::fs::write(root.join("jadpo.lock"), write_lock(&lines)).unwrap();
    Desk {
        _dir: dir,
        root,
        registry,
        url,
        _served: served,
    }
}

#[test]
fn outdated_lists_the_delivery_desks_packages_and_changes_nothing() {
    let desk = desk("outdated-desk");
    let before = tree(&desk.root);
    let listed = with(&desk.url, &desk.root, &["package", "outdated"]);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    let out = &listed.stdout;
    let line = |package: &str| {
        out.lines()
            .find(|line| line.trim_start().starts_with(package))
            .unwrap_or_else(|| panic!("no line for {package}:\n{out}"))
            .to_string()
    };

    // Registry: the newest of its major three days old, the one still
    // waiting, the new major, and the advisory against what is installed.
    let resend = line("Resend.v1");
    assert!(resend.contains("1.0.0"), "{out}");
    assert!(resend.contains("1.1.0"), "{out}");
    assert!(resend.contains("1.1.0  1.2.0 waiting"), "{out}");
    assert!(resend.contains("2.0.0"), "{out}");
    assert!(resend.contains("registry"), "{out}");
    assert!(
        out.contains("ADV-3         Resend.v1, 1.0.0 to 1.0.0: Sends the reply-to"),
        "{out}"
    );

    // Git: the repository's tags, a pre-release left out.
    let sqs = line("AmazonSqs.v2012_11_05");
    assert!(sqs.contains("1.1.0"), "{out}");
    assert!(sqs.contains("2.0.0"), "{out}");
    assert!(sqs.contains("git"), "{out}");
    assert!(!out.contains("rc.1"), "{out}");

    // Folders aren't checked.
    for package in ["Postcodes.v1", "Postcodes.v2"] {
        let folder = line(package);
        assert!(folder.contains("folder"), "{out}");
        assert!(folder.contains("not checked"), "{out}");
    }

    assert!(
        out.contains("2 of 4 packages have a newer release"),
        "{out}"
    );
    assert!(out.contains("1 advisory"), "{out}");
    assert!(out.contains("2 not checked"), "{out}");
    assert!(out.contains("jadpo package audit"), "{out}");

    // Nothing written, and nothing compiled: no build folder, no manifest.
    assert_eq!(tree(&desk.root), before);
    assert!(!desk.root.join("build").exists());

    let (document, code) = json(&desk.url, &desk.root, &["package", "outdated"]);
    assert_eq!(code, 0);
    let data = &document["data"];
    assert_eq!(data["newer"], 2);
    assert_eq!(data["not_checked"], 2);
    assert_eq!(data["unreachable"], 0);
    let packages = data["packages"].as_array().expect("a list");
    assert_eq!(packages.len(), 4);
    let find = |package: &str| {
        packages
            .iter()
            .find(|entry| entry["package"] == package)
            .unwrap_or_else(|| panic!("{package}: {data}"))
    };
    let resend = find("Resend.v1");
    assert_eq!(resend["source"], "registry");
    assert_eq!(resend["from"], "@jadpo/resend");
    assert_eq!(resend["installed"], "1.0.0");
    assert_eq!(resend["update"], "1.1.0");
    assert_eq!(resend["urgent"], false);
    assert_eq!(resend["waiting"][0]["version"], "1.2.0");
    assert!(resend["waiting"][0]["from"].is_string(), "{resend}");
    assert_eq!(
        resend["advisories"][0]["summary"],
        "Sends the reply-to header unescaped."
    );
    assert_eq!(resend["later_major"], "2.0.0");
    assert_eq!(resend["advisories"][0]["id"], "ADV-3");
    assert_eq!(resend["checked"], true);
    let sqs = find("AmazonSqs.v2012_11_05");
    assert_eq!(sqs["source"], "git");
    assert_eq!(sqs["update"], "1.1.0");
    assert_eq!(sqs["later_major"], "2.0.0");
    let postcodes = find("Postcodes.v2");
    assert_eq!(postcodes["source"], "folder");
    assert_eq!(postcodes["checked"], false);
    assert_eq!(postcodes["update"], serde_json::Value::Null);
}

#[test]
fn an_urgent_release_is_what_update_takes_at_once() {
    let desk = desk("outdated-urgent");
    let mut seed = ReleaseSeed::new(
        name("@jadpo/resend"),
        version("1.1.1"),
        snapshot(&desk.root.join("packages/resend/v1")),
    );
    seed.released_at = days_ago(0);
    desk.registry.release(seed);
    desk.registry
        .urgent(&name("@jadpo/resend"), &version("1.1.1"));
    let (document, code) = json(&desk.url, &desk.root, &["package", "outdated"]);
    assert_eq!(code, 0);
    let resend = document["data"]["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["package"] == "Resend.v1")
        .unwrap()
        .clone();
    assert_eq!(resend["update"], "1.1.1");
    assert_eq!(resend["urgent"], true);
    let listed = with(&desk.url, &desk.root, &["package", "outdated"]);
    assert!(listed.stdout.contains("1.1.1  urgent"), "{}", listed.stdout);
}

#[test]
fn a_source_out_of_reach_is_said_on_its_line_and_still_passes() {
    let desk = desk("outdated-unreachable");
    // Nothing listens here, and the repository is gone.
    std::fs::remove_dir_all(desk.root.parent().unwrap().join("package-amazon-sqs")).unwrap();
    let listed = with(
        "http://127.0.0.1:9/registry/v1/",
        &desk.root,
        &["package", "outdated"],
    );
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    let out = &listed.stdout;
    let resend = out
        .lines()
        .find(|line| line.trim_start().starts_with("Resend.v1"))
        .unwrap();
    assert!(resend.contains("can't be reached"), "{out}");
    let sqs = out
        .lines()
        .find(|line| line.trim_start().starts_with("AmazonSqs"))
        .unwrap();
    assert!(sqs.contains("can't be reached"), "{out}");
    assert!(out.contains("2 unreachable"), "{out}");

    let (document, code) = json(
        "http://127.0.0.1:9/registry/v1/",
        &desk.root,
        &["package", "outdated"],
    );
    assert_eq!(code, 0);
    assert_eq!(document["data"]["unreachable"], 2);
    let resend = document["data"]["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["package"] == "Resend.v1")
        .unwrap()
        .clone();
    assert_eq!(resend["checked"], false);
    assert!(resend["unreachable"].is_string(), "{resend}");
}

#[test]
fn an_app_with_no_packages_has_nothing_to_list() {
    let dir = tempdir::Dir::new("outdated-none");
    std::fs::write(dir.path().join("app.jadpo"), "application {}\n").unwrap();
    let listed = with(
        "http://127.0.0.1:9/registry/v1/",
        dir.path(),
        &["package", "outdated"],
    );
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(
        listed.stdout.contains("no packages installed"),
        "{}",
        listed.stdout
    );
}

#[test]
fn outdated_takes_no_package_name() {
    let desk = desk("outdated-arguments");
    let refused = with(&desk.url, &desk.root, &["package", "outdated", "resend"]);
    assert_eq!(refused.code, 2, "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("jadpo package update resend --plan"),
        "{}",
        refused.stderr
    );
}
