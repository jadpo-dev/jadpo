//! `jadpo ci` and `jadpo ci init` (area 14, "Generated CI" and "`jadpo
//! ci`"): the steps a change must pass, in order, each with `CI` set,
//! stopping at the first that fails; and the workflow files that run it.
//! A whole passing run builds a deployable, which `compiled.rs` covers;
//! the order of every step is `src/ci.rs`'s own tests. The written
//! workflow passes actionlint in the gate (`tools/checks/generated_ci.py`).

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

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_str(&output.stdout).expect("one JSON document")
}

/// A fresh, empty folder for one test under cargo's temporary directory.
fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ci-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("folders");
    for entry in fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            if ![".jadpo", "node_modules"].contains(&entry.file_name().to_string_lossy().as_ref()) {
                copy_folder(&path, &target);
            }
        } else {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

/// The golden todo (`benchmarks/golden-todo/`), its Jadpo project copied
/// whole into a folder of its own, without its TypeScript twin.
fn golden_todo(name: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo");
    let root = folder(name).join("golden-todo");
    copy_folder(&from, &root);
    for twin in ["typescript", "build"] {
        let _ = fs::remove_dir_all(root.join(twin));
    }
    root
}

/// The rows of the screen's `Steps` table, below its heading and header
/// row, to the blank line after it, each with its words single-spaced.
fn steps(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .skip_while(|line| *line != "Steps")
        .skip(2)
        .take_while(|line| !line.is_empty())
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

/// Each step's name and state, as `--json` gives them.
fn states(document: &serde_json::Value) -> Vec<(String, String)> {
    document["data"]["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(|step| {
            (
                step["step"].as_str().expect("a step").to_string(),
                step["state"].as_str().expect("a state").to_string(),
            )
        })
        .collect()
}

/// This jadpo's release.
const RELEASE: &str = env!("CARGO_PKG_VERSION");

#[test]
fn on_the_golden_todo_ci_stops_at_a_check_error_before_any_test() {
    let root = golden_todo("check-error");
    fs::write(
        root.join("domains/todo/types/loaves.jadpo"),
        "/// How many loaves.\ntype Loaves = Int {\n    min: 0\n    max: \"many\"\n}\n",
    )
    .expect("a broken type");
    let output = jadpo(&root, &["ci"]);
    assert_eq!(output.code, 1, "{}{}", output.stdout, output.stderr);
    assert_eq!(output.stderr, "");
    // The check's own errors first, as `jadpo check` shows them.
    assert!(output.stdout.starts_with("error:"), "{}", output.stdout);
    let listed = steps(&output.stdout);
    assert_eq!(listed.len(), 4, "{}", output.stdout);
    assert!(
        listed[0].starts_with("check x failed 2 errors"),
        "{}",
        output.stdout
    );
    assert_eq!(
        listed[1..],
        ["fmt --check - not run", "test - not run", "build - not run"],
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .ends_with("ci stopped: check failed, 0 of 4 steps passed\n"),
        "{}",
        output.stdout
    );
    // Nothing after the check ran: no test database, nothing built.
    assert!(!root.join("build/target").exists());
    assert!(!root.join("build/rust").exists());

    let document = json(&jadpo(&root, &["ci", "--json"]));
    assert_eq!(document["ok"], false, "{document}");
    assert_eq!(
        states(&document),
        [
            ("check".to_string(), "failed".to_string()),
            ("fmt --check".to_string(), "skipped".to_string()),
            ("test".to_string(), "skipped".to_string()),
            ("build".to_string(), "skipped".to_string()),
        ]
    );
    assert_eq!(document["data"]["failed"], "check", "{document}");
    let check = &document["data"]["steps"][0];
    assert_eq!(check["command"], "jadpo check");
    assert!(check["durationMs"].is_i64(), "{document}");
    // The step's own data, and its errors as the document's.
    assert!(check["data"]["fileCount"].is_i64(), "{document}");
    let diagnostics = document["diagnostics"].as_array().expect("diagnostics");
    assert_eq!(diagnostics.len(), 2, "{document}");
    assert!(document["data"]["steps"][1].get("data").is_none());
}

#[test]
fn each_step_runs_with_ci_set_so_an_out_of_date_record_fails_and_is_left() {
    let root = golden_todo("record");
    let record = root.join("access.jadpo_record");
    let before = fs::read_to_string(&record).expect("the record");
    fs::write(&record, before.replacen('\n', "\n\n", 1)).expect("an edit");
    let edited = fs::read_to_string(&record).expect("the record");
    let output = jadpo(&root, &["ci"]);
    assert_eq!(output.code, 1, "{}{}", output.stdout, output.stderr);
    assert!(
        steps(&output.stdout)[0].starts_with("check x failed"),
        "{}",
        output.stdout
    );
    // Outside CI `jadpo check` writes the record; here it is left.
    assert_eq!(fs::read_to_string(&record).expect("the record"), edited);
}

#[test]
fn a_project_that_checks_but_isnt_formatted_stops_before_its_tests() {
    let parent = folder("fmt");
    assert_eq!(jadpo(&parent, &["new", "shop"]).code, 0);
    let root = parent.join("shop");
    let action = root.join("domains/hello/actions/greet.jadpo");
    let text = fs::read_to_string(&action).expect("the action");
    fs::write(&action, text.replace("    ", "      ")).expect("misformatted");
    let output = jadpo(&root, &["ci"]);
    assert_eq!(output.code, 1, "{}{}", output.stdout, output.stderr);
    let listed = steps(&output.stdout);
    assert!(listed[0].starts_with("check + passed"), "{}", output.stdout);
    assert!(
        listed[1].starts_with("fmt --check x failed"),
        "{}",
        output.stdout
    );
    assert_eq!(
        listed[2..],
        ["test - not run", "build - not run"],
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .ends_with("ci stopped: fmt --check failed, 1 of 4 steps passed\n"),
        "{}",
        output.stdout
    );
    // `--check` only reports.
    assert_ne!(fs::read_to_string(&action).expect("the action"), text);
}

#[test]
fn outside_a_project_there_is_nothing_to_run() {
    let root = folder("nowhere");
    let output = jadpo(&root, &["ci"]);
    assert_eq!(output.code, 1, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stdout.contains("No Jadpo project here"),
        "{}",
        output.stdout
    );
}

/// The workflow `host`'s file holds, as this jadpo writes it.
fn written(host: &str) -> String {
    let template = match host {
        "github" => include_str!("../ci/github.yml"),
        _ => include_str!("../ci/gitlab.yml"),
    };
    template.replace("{release}", RELEASE)
}

#[test]
fn ci_init_github_writes_the_workflow_once() {
    let parent = folder("init-github");
    assert_eq!(jadpo(&parent, &["new", "shop", "--ci", "none"]).code, 0);
    let root = parent.join("shop");
    let output = jadpo(&root, &["ci", "init", "github"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(
        output.stdout,
        "Wrote .github/workflows/jadpo.yml
    runs  jadpo ci on every push and pull request

next: git add .github/workflows/jadpo.yml  GitHub runs it from the next push
"
    );
    let path = root.join(".github/workflows/jadpo.yml");
    let text = fs::read_to_string(&path).expect("the workflow");
    assert_eq!(text, written("github"));
    // No provider reached, so no contract run to schedule.
    assert!(!root.join(".github/workflows/jadpo-contract.yml").exists());
    // The file is the project's once written: a second run leaves it.
    fs::write(&path, format!("{text}# ours\n")).expect("an edit");
    let again = jadpo(&root, &["ci", "init", "github"]);
    assert_eq!(again.code, 1, "{}{}", again.stdout, again.stderr);
    assert!(
        again
            .stderr
            .contains("error: `.github/workflows/jadpo.yml` is already there"),
        "{}",
        again.stderr
    );
    assert!(again.stderr.contains("rule: toolchain.ci_file_exists"));
    assert!(
        fs::read_to_string(&path)
            .expect("the workflow")
            .ends_with("# ours\n")
    );
    let document = json(&jadpo(
        &parent.join("shop"),
        &["ci", "init", "gitlab", "--json"],
    ));
    assert_eq!(document["ok"], true, "{document}");
    assert_eq!(document["data"]["host"], "gitlab");
    assert_eq!(document["data"]["path"], ".gitlab-ci.yml");
    assert_eq!(
        fs::read_to_string(root.join(".gitlab-ci.yml")).expect("GitLab's file"),
        written("gitlab")
    );
}

#[test]
fn the_github_workflow_is_secure_by_default() {
    let text = written("github");
    // Read access and nothing else, for every job.
    assert!(
        text.contains("\npermissions:\n  contents: read\n"),
        "{text}"
    );
    assert!(!text.contains("write"), "{text}");
    // Every action pinned to a commit.
    let uses: Vec<&str> = text
        .lines()
        .filter_map(|line| {
            line.trim_start()
                .trim_start_matches("- ")
                .strip_prefix("uses: ")
        })
        .collect();
    assert_eq!(uses.len(), 2, "{text}");
    for action in uses {
        let (_, pin) = action.split_once('@').expect("a pin");
        let sha = pin.split_whitespace().next().expect("a commit");
        assert!(
            sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
            "{action}"
        );
    }
    assert!(!text.contains("pull_request_target"), "{text}");
    assert!(!text.contains("secrets."), "{text}");
    assert!(text.contains("persist-credentials: false"), "{text}");
    // It holds no step of its own: `jadpo ci` is the one it runs.
    let commands: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("jadpo ") && !line.trim_start().starts_with('#'))
        .collect();
    assert_eq!(commands, ["      - run: jadpo ci"], "{text}");
    assert!(
        text.contains(&format!(
            "/releases/download/v{RELEASE}/jadpo-cli-installer.sh"
        )),
        "{text}"
    );
    let gitlab = written("gitlab");
    assert!(!gitlab.contains("secrets"), "{gitlab}");
    assert!(gitlab.contains("    - jadpo ci\n"), "{gitlab}");
    for image in ["image: debian:", "- name: postgres:"] {
        let line = gitlab
            .lines()
            .find(|line| line.contains(image))
            .expect("an image");
        assert!(line.contains("@sha256:"), "{line}");
    }
}

#[test]
fn ci_init_needs_a_host_it_knows() {
    let parent = folder("hosts");
    assert_eq!(jadpo(&parent, &["new", "shop", "--ci", "none"]).code, 0);
    let root = parent.join("shop");
    let missing = jadpo(&root, &["ci", "init"]);
    assert_eq!(missing.code, 2, "{}", missing.stderr);
    assert!(
        missing
            .stderr
            .contains("error: `jadpo ci init` needs a host"),
        "{}",
        missing.stderr
    );
    assert!(missing.stderr.contains("rule: cli.ci_arguments"));
    let near = jadpo(&root, &["ci", "init", "gitlb"]);
    assert_eq!(near.code, 2, "{}", near.stderr);
    assert!(
        near.stderr.contains("Did you mean `gitlab`?"),
        "{}",
        near.stderr
    );
    let other = jadpo(&root, &["ci", "deploy"]);
    assert_eq!(other.code, 2, "{}", other.stderr);
    assert!(
        other
            .stderr
            .contains("error: `jadpo ci` has no action `deploy`"),
        "{}",
        other.stderr
    );
    assert!(!root.join(".github").exists());
    assert!(!root.join(".gitlab-ci.yml").exists());
}
