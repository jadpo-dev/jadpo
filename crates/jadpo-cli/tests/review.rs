//! `jadpo review <pr>` (area 17, "Reviewing a pull request"; chunk U2),
//! with the built `jadpo` and a git remote on disk that keeps pull requests
//! as a git host does, `refs/pull/<number>/head` and `/merge`: the page is
//! written from a worktree of its own and the developer's checkout stays
//! as it was; what a hostile pull request holds is read and never run, and
//! leads nowhere else; and the report is the base's release's, whichever
//! the pull request names.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::acceptances::{change, edit, git, library, write};
use crate::review_page::data_at;

const JADPO: &str = env!("CARGO_BIN_EXE_jadpo");
const PAGE: &str = "build/review/approval.html";

/// The library on `main` in a checkout with a remote, `origin`, and the
/// reviewer's home and cache beside them.
struct Fixture {
    root: PathBuf,
    beside: PathBuf,
}

impl Fixture {
    /// The library with `prepare`'s edits on `main`, and a `change` branch
    /// checked out, which [`Fixture::open`] pushes as a pull request.
    fn new(name: &str, prepare: impl Fn(&Path)) -> Fixture {
        let root = library(&format!("review-{name}"));
        let beside = root.with_file_name(format!("review-{name}-beside"));
        let _ = fs::remove_dir_all(&beside);
        fs::create_dir_all(beside.join("home")).expect("a home");
        git(&root, &["checkout", "-q", "main"]);
        write(&root, ".gitignore", "build/\n");
        git(
            &root,
            &["rm", "-rq", "--cached", "--ignore-unmatch", "build"],
        );
        prepare(&root);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-q", "-m", "Ready for review"]);
        let origin = beside.join("origin.git");
        git(&beside, &["init", "-q", "--bare", "origin.git"]);
        git(
            &root,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        git(&root, &["push", "-q", "origin", "main"]);
        git(&root, &["checkout", "-q", "-B", "change"]);
        Fixture { root, beside }
    }

    /// Commits what the checkout holds as pull request `number`, then puts
    /// the checkout back on `main`.
    fn open(&self, number: u64) {
        git(&self.root, &["add", "-A", "-f", "."]);
        git(&self.root, &["commit", "-q", "-m", "The change"]);
        git(
            &self.root,
            &[
                "push",
                "-q",
                "-f",
                "origin",
                &format!("HEAD:refs/pull/{number}/head"),
            ],
        );
        git(&self.root, &["checkout", "-q", "main"]);
    }

    /// `jadpo review` in the checkout, as a reviewer with this home runs it.
    fn review(&self, args: &[&str]) -> Output {
        Command::new(JADPO)
            .arg("review")
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.beside.join("home"))
            .env("XDG_CACHE_HOME", self.beside.join("cache"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("jadpo runs")
    }

    /// The reviewer's own git settings.
    fn settings(&self, text: &str) {
        fs::write(self.beside.join("home/.gitconfig"), text).expect("written");
    }

    /// Pull request `number`'s worktree.
    fn worktree(&self, number: u64) -> PathBuf {
        let reviews = self.beside.join("cache/jadpo/reviews");
        let repository = fs::read_dir(reviews)
            .expect("the reviews")
            .next()
            .expect("one repository")
            .expect("its folder")
            .path();
        repository
            .join(number.to_string())
            .join(self.root.file_name().expect("a name"))
    }

    fn says(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(&self.root)
            .output()
            .expect("git runs");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_pull_request_opens_from_a_worktree_and_the_checkout_stays_as_it_was() {
    let fixture = Fixture::new("opens", |_| {});
    change(&fixture.root);
    fixture.open(41);
    // `main` moves on, so the base is where the pull request left it.
    let left = fixture.says(&["rev-parse", "main"]);
    write(&fixture.root, "README.md", "The library.\n");
    git(&fixture.root, &["add", "README.md"]);
    git(&fixture.root, &["commit", "-q", "-m", "Say what it is"]);
    git(&fixture.root, &["push", "-q", "origin", "main"]);
    // Work in hand: one edit staged, one not, and a file git doesn't know.
    write(&fixture.root, "README.md", "The library, staged.\n");
    git(&fixture.root, &["add", "README.md"]);
    write(&fixture.root, "README.md", "The library, unstaged.\n");
    write(&fixture.root, "notes.txt", "mine\n");
    let state = || {
        (
            fixture.says(&["status", "--porcelain=v2", "--branch"]),
            fixture.says(&["diff", "HEAD"]),
            fixture.says(&["branch", "--list"]),
            fixture.root.join(".git/FETCH_HEAD").exists(),
        )
    };
    let before = state();

    let output = fixture.review(&["41"]);
    assert!(output.status.success(), "{}", said(&output));
    assert_eq!(state(), before);

    let head = fixture.says(&["rev-parse", "change"]);
    let text = said(&output);
    for line in [
        "decisions need a person",
        "anyone can now call `GET /books`",
        &format!("main at {}", &left[..7]),
        &format!("Wrote the page of pull request 41 at {}", &head[..7]),
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    let worktree = fixture.worktree(41);
    assert!(
        text.contains(&*worktree.join(PAGE).to_string_lossy()),
        "{text}"
    );
    let data = data_at(&worktree);
    assert_eq!(data["pull_request"]["number"], 41);
    assert_eq!(data["pull_request"]["head"], head);
    assert_eq!(data["pull_request"]["base"], left);
    assert_eq!(data["pull_request"]["release"], env!("CARGO_PKG_VERSION"));
    assert!(data["pull_request"]["release_changes"].is_null(), "{data}");
    assert!(
        !data["report"]["decisions"]
            .as_array()
            .expect("decisions")
            .is_empty()
    );

    // Again, once the pull request has moved on: the worktree is replaced.
    git(&fixture.root, &["stash", "-q", "-u"]);
    git(&fixture.root, &["checkout", "-q", "change"]);
    write(&fixture.root, "README.md", "More.\n");
    fixture.open(41);
    let output = fixture.review(&["41", "--json"]);
    assert!(output.status.success(), "{}", said(&output));
    let document: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(
        document["data"]["head"],
        fixture.says(&["rev-parse", "change"])
    );
    assert_eq!(document["data"]["opened"], false);
    assert!(worktree.join("README.md").exists());

    // What the reviewer changed there since is theirs, and stays.
    write(&worktree, "README.md", "My note.\n");
    let output = fixture.review(&["41"]);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(
        said(&output).contains("review.worktree_changed"),
        "{}",
        said(&output)
    );
    assert_eq!(
        fs::read_to_string(worktree.join("README.md")).expect("kept"),
        "My note.\n"
    );
}

#[test]
fn a_lock_that_links_outside_the_pull_request_is_refused_unread() {
    let fixture = Fixture::new("link", |_| {});
    // A folder on the reviewer's machine, where the link leads from the
    // worktree.
    let secret = fixture.beside.join("cache/jadpo/secret");
    write(&secret, "package.jadpo", "the reviewer's own words\n");
    let lock = jadpo_db::write_lock(&[jadpo_db::Locked {
        package: "Secret.v1".to_string(),
        source: jadpo_db::Source::Link {
            path: "../../../../secret".to_string(),
        },
    }]);
    write(&fixture.root, "jadpo.lock", &lock);
    fixture.open(7);
    let output = fixture.review(&["7"]);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    let text = said(&output);
    assert!(text.contains("review.link_outside"), "{text}");
    assert!(text.contains("../../../../secret"), "{text}");
    assert!(!text.contains("own words"), "{text}");
    let worktree = fixture.worktree(7);
    assert!(worktree.join("../../../../secret/package.jadpo").exists());
    assert!(!worktree.join(PAGE).exists());
}

#[test]
fn nothing_in_a_pull_request_runs_or_leads_out_of_it() {
    let fixture = Fixture::new("hostile", |_| {});
    let ran = fixture.beside.join("ran");
    let mark = |what: &str| format!("#!/bin/sh\necho {what} >> '{}'\ncat\n", ran.display());
    // The reviewer's hooks are a folder of the repository's, as husky has
    // them, and a filter of theirs runs on the files attributes name.
    fixture.settings(&format!(
        "[core]\n\thooksPath = .husky\n\tfsmonitor = .husky/monitor\n[filter \"mine\"]\n\tsmudge = {0}\n\tclean = {0}\n\trequired = true\n",
        fixture.beside.join("filter").display()
    ));
    let script = |path: &Path, what: &str| {
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        fs::write(path, mark(what)).expect("written");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("runs");
    };
    script(&fixture.beside.join("filter"), "filter");
    for hook in ["post-checkout", "reference-transaction", "monitor"] {
        script(&fixture.root.join(".husky").join(hook), hook);
    }
    write(&fixture.root, ".gitattributes", "*.jadpo filter=mine\n");
    // A source and a folder that lead to the reviewer's own files.
    let secret = fixture.beside.join("secret");
    write(&secret, "key.jadpo", "type StolenWords = Text\n");
    symlink(
        secret.join("key.jadpo"),
        fixture
            .root
            .join("domains/lending/types/stolen_words.jadpo"),
    )
    .expect("a link");
    symlink(&secret, fixture.root.join("shared")).expect("a link");
    fixture.open(8);
    let output = fixture.review(&["8"]);
    // The link is a file holding a path, which isn't Jadpo.
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(
        said(&output).contains("review.not_written"),
        "{}",
        said(&output)
    );
    assert!(
        !ran.exists(),
        "{}",
        fs::read_to_string(&ran).unwrap_or_default()
    );
    let worktree = fixture.worktree(8);
    let link = worktree.join("domains/lending/types/stolen_words.jadpo");
    assert!(!fs::symlink_metadata(&link).expect("there").is_symlink());
    assert!(
        !fs::symlink_metadata(worktree.join("shared"))
            .expect("there")
            .is_symlink()
    );
    let page = fs::read_to_string(worktree.join(PAGE)).expect("the page of its errors");
    assert!(!page.contains("StolenWords"));
    assert_eq!(data_at(&worktree)["pull_request"]["number"], 8);
}

#[test]
fn a_report_the_pull_request_commits_is_not_believed() {
    let fixture = Fixture::new("forged", |_| {});
    change(&fixture.root);
    let base = fixture.says(&["rev-parse", "main"]);
    let forged = format!("build/before/{base}");
    write(&fixture.root, &format!("{forged}/manifest.json"), "{}\n");
    write(
        &fixture.root,
        "build/review/approval.html",
        "All is well.\n",
    );
    write(&fixture.root, "build/theirs.txt", "All is well.\n");
    fixture.open(9);
    let output = fixture.review(&["9"]);
    assert!(output.status.success(), "{}", said(&output));
    assert!(
        said(&output).contains("decisions need a person"),
        "{}",
        said(&output)
    );
    // Nothing of its `build/` is there for the report to find.
    assert!(!fixture.worktree(9).join("build/theirs.txt").exists());
    // Nor does its committed `build/` read as the reviewer's own edits.
    let again = fixture.review(&["9"]);
    assert!(again.status.success(), "{}", said(&again));
}

/// This jadpo's line.
fn own_line() -> String {
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    format!("{}.{}", parts.next().unwrap(), parts.next().unwrap())
}

fn name_line(root: &Path, line: &str) {
    edit(
        root,
        "app.jadpo",
        "application {\n",
        &format!("application {{\n    jadpo: \"{line}\"\n"),
    );
}

#[test]
fn the_bases_release_reports_on_a_pull_request_naming_another() {
    // The base names this line; the pull request a later one.
    let fixture = Fixture::new("later", |root| name_line(root, &own_line()));
    edit(
        &fixture.root,
        "app.jadpo",
        &format!("jadpo: \"{}\"", own_line()),
        "jadpo: \"99.0\"",
    );
    change(&fixture.root);
    fixture.open(10);
    let output = fixture.review(&["10"]);
    assert!(output.status.success(), "{}", said(&output));
    let changed = format!("`jadpo:` from {} to 99.0", own_line());
    let worktree = fixture.worktree(10);
    let data = data_at(&worktree);
    assert_eq!(data["pull_request"]["release_changes"][0], changed);
    assert_eq!(data["pull_request"]["release"], env!("CARGO_PKG_VERSION"));
    // The worktree holds the pull request's own file again.
    let app = fs::read_to_string(worktree.join("app.jadpo")).expect("read");
    assert!(app.contains("jadpo: \"99.0\""), "{app}");
}

#[test]
fn another_release_writes_the_report_where_the_base_names_it() {
    let fixture = Fixture::new("earlier", |root| name_line(root, "0.0"));
    edit(
        &fixture.root,
        "app.jadpo",
        "jadpo: \"0.0\"",
        &format!("jadpo: \"{}\"", own_line()),
    );
    fixture.open(11);
    // The base's release, kept: it says what it was given and writes a page
    // in the form they share.
    let kept = fixture.beside.join("cache/jadpo/releases/0.0.4/jadpo");
    fs::create_dir_all(kept.parent().expect("a folder")).expect("kept");
    fs::write(
        &kept,
        "#!/bin/sh\nmkdir -p build/review\necho \"$* launched=$JADPO_TOOLCHAIN_LAUNCHED\" > build/given\ncp app.jadpo build/app\ncat > build/review/approval.html <<'PAGE'\n<script type=\"application/json\" id=\"review-data\">{\"schema\": 1, \"report\": {\"before\": {\"described\": \"main\"}, \"decisions\": []}}</script>\nPAGE\n",
    )
    .expect("kept");
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o755)).expect("runs");
    let output = fixture.review(&["11"]);
    assert!(output.status.success(), "{}", said(&output));
    assert!(said(&output).contains("Jadpo 0.0.4"), "{}", said(&output));
    let worktree = fixture.worktree(11);
    assert_eq!(
        fs::read_to_string(worktree.join("build/given")).expect("given"),
        "approval --json --before jadpo/review/11/base launched=0.0.4\n"
    );
    let read_as = fs::read_to_string(worktree.join("build/app")).expect("read");
    assert!(read_as.contains("jadpo: \"0.0\""), "{read_as}");
    let data = data_at(&worktree);
    assert_eq!(data["pull_request"]["release"], "0.0.4");
    assert_eq!(
        data["pull_request"]["release_changes"][0],
        format!("`jadpo:` from 0.0 to {}", own_line())
    );
}

#[test]
fn the_base_is_the_branch_the_pull_request_merges_into() {
    let fixture = Fixture::new("base", |_| {});
    // A release branch with a commit `main` doesn't have, and a pull
    // request onto it, with the host's trial merge.
    git(
        &fixture.root,
        &["checkout", "-q", "-B", "release-2", "main"],
    );
    write(&fixture.root, "RELEASE.md", "Two.\n");
    git(&fixture.root, &["add", "RELEASE.md"]);
    git(&fixture.root, &["commit", "-q", "-m", "Release two"]);
    git(&fixture.root, &["push", "-q", "origin", "release-2"]);
    let release = fixture.says(&["rev-parse", "release-2"]);
    git(&fixture.root, &["checkout", "-q", "-B", "change"]);
    change(&fixture.root);
    fixture.open(12);
    git(&fixture.root, &["checkout", "-q", "--detach", "release-2"]);
    git(
        &fixture.root,
        &["merge", "-q", "--no-ff", "-m", "Trial", "change"],
    );
    git(
        &fixture.root,
        &["push", "-q", "origin", "HEAD:refs/pull/12/merge"],
    );
    git(&fixture.root, &["checkout", "-q", "main"]);
    let based = |args: &[&str]| {
        let output = fixture.review(args);
        assert!(output.status.success(), "{}", said(&output));
        data_at(&fixture.worktree(12))["pull_request"].clone()
    };
    let found = based(&["12"]);
    assert_eq!(found["base"], release);
    assert!(found["base_guessed"].is_null(), "{found}");
    // Without the trial merge it can only be the default branch, and says so.
    git(
        &fixture.root,
        &["push", "-q", "origin", ":refs/pull/12/merge"],
    );
    let guessed = based(&["12"]);
    assert_eq!(guessed["base"], fixture.says(&["rev-parse", "main"]));
    assert_eq!(guessed["base_guessed"], true);
    let named = based(&["12", "--base", "release-2"]);
    assert_eq!(named["base"], release);
    assert_eq!(named["onto"], "release-2");
}

#[test]
fn what_cannot_be_reviewed_says_why() {
    let fixture = Fixture::new("refused", |_| {});
    for (args, rule) in [
        (&["forty"] as &[&str], "cli.review_arguments"),
        (&["--", "--upload-pack=x"], "cli.review_arguments"),
        (
            &["https://github.com/acme/library/pull/41"],
            "cli.review_arguments",
        ),
        (&["41"], "review.fetch_failed"),
    ] {
        let output = fixture.review(args);
        assert!(!output.status.success());
        assert!(said(&output).contains(rule), "{args:?}: {}", said(&output));
    }
    edit(
        &fixture.root,
        "domains/lending/types/handle.jadpo",
        "max_length: 40",
        "max_lenth: 40",
    );
    fixture.open(13);
    let output = fixture.review(&["13"]);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(
        said(&output).contains("review.not_written"),
        "{}",
        said(&output)
    );
    let data = data_at(&fixture.worktree(13));
    assert!(
        !data["blocked"]["errors"]
            .as_array()
            .expect("errors")
            .is_empty()
    );
    let branch = fixture.review(&["13", "--base", "nowhere"]);
    assert!(
        said(&branch).contains("cli.review_arguments"),
        "{}",
        said(&branch)
    );
}
