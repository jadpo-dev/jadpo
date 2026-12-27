//! `jadpo thread dataset fetch` (area 11, "Through a border router on your
//! network"; chunk MT10), against a border router of the tests' own
//! (`crates/jadpo-matter/tests/border_router/server.rs`): the setting is
//! written only when the dataset was read whole, and neither it nor the
//! code is ever shown. The whole command, its search and its prompt, against
//! OpenThread's own border agent is `tools/checks/border_router.py`.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::matter_devices::Ran;
use jadpo_cli::thread::{FetchArgs, chosen, fetch_with};
use jadpo_cli::{Output, run};
use jadpo_matter::border_router::Found;
use jadpo_std::matter::dataset;
use jadpo_term::{ColorChoice, Environment};

use crate::border_router_server::{Listening, Way, random};

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n            thread: {\n                dataset: config.home_thread_dataset\n            }\n        }\n    }\n    events: {\n        store: main\n    }\n}\n";

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls.\n    home_fabric: Matter.Fabric\n    /// The Thread network new devices join.\n    home_thread_dataset: Matter.ThreadDataset\n}\n";

const LAMP: &str = "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";

const FETCH: [&str; 4] = ["thread", "dataset", "fetch", "home_thread_dataset"];

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("thread-mt10-{name}"));
    let _ = fs::remove_dir_all(&root);
    let entities = root.join("domains/lighting/entities");
    fs::create_dir_all(&entities).expect("the project");
    fs::write(root.join("app.jadpo"), APP).expect("app.jadpo");
    fs::write(root.join("config.jadpo"), CONFIG).expect("config.jadpo");
    fs::write(entities.join("lamp.jadpo"), LAMP).expect("lamp.jadpo");
    let migrated = jadpo(&root, &["migrate", "new", "initial"], (false, false));
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

fn environment(root: &Path, (stdin, stdout): (bool, bool)) -> Environment {
    Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1798156800")
        .with_var("NO_COLOR", "1")
        .with_terminals(stdin, stdout, false)
        .with_cwd(root)
}

/// Runs `jadpo` with standard input and output terminals or not.
fn jadpo(root: &Path, args: &[&str], terminals: (bool, bool)) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &environment(root, terminals))
}

fn args(root: &Path) -> FetchArgs {
    FetchArgs {
        root: root.to_path_buf(),
        setting: "home_thread_dataset".to_string(),
        variable: "HOME_THREAD_DATASET".to_string(),
        router: None,
        stdout: false,
        json: false,
        choice: ColorChoice::Never,
    }
}

fn found(name: &str, addresses: &[std::net::SocketAddr]) -> Found {
    Found {
        name: name.to_string(),
        addresses: addresses.to_vec(),
    }
}

/// A new network's dataset, as its text and its bytes.
fn network() -> (String, Vec<u8>) {
    let text = dataset::generate(&random).expect("a dataset");
    let bytes = text
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    (text, bytes)
}

/// A code nobody has: letters, so no text here has it by chance.
fn code() -> String {
    let mut bytes = [0; 16];
    assert!(random(&mut bytes));
    bytes
        .iter()
        .map(|byte| char::from(b'a' + byte % 26))
        .collect()
}

/// Fetches from a border router that shows `shown` and holds `held`.
fn fetched(args: &FetchArgs, shown: &str, typed: &str, held: &[u8], way: Way) -> (Ran, usize) {
    let router = Listening::start(shown.as_bytes(), held, way);
    let ran = fetch_with(
        args,
        &found("Example Border Router #1A2B", &[router.address]),
        typed,
        &environment(&args.root, (true, true)),
    );
    let (sessions, _) = router.stop();
    (ran, sessions)
}

/// The value `.env.local` holds, as it was written there.
fn kept(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join(".env.local")).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("HOME_THREAD_DATASET="))
        .map(|value| value.trim_matches('"').to_string())
}

/// Whether `said` shows any of `text`, twelve of its characters together.
fn shows(said: &str, text: &str) -> bool {
    let (said, text) = (said.to_lowercase(), text.to_lowercase());
    text.as_bytes()
        .windows(12)
        .filter_map(|part| std::str::from_utf8(part).ok())
        .any(|part| said.contains(part))
}

#[test]
fn a_border_routers_dataset_is_written_and_never_shown() {
    let root = project("written");
    let ((text, held), code) = (network(), code());
    let (ran, sessions) = fetched(&args(&root), &code, &code, &held, Way::Well);
    assert_eq!((ran.code, sessions), (0, 1), "{ran:?}");
    assert_eq!(kept(&root), Some(text.clone()));
    let said = format!("{}{}", ran.stdout, ran.stderr);
    assert!(!shows(&said, &text) && !shows(&said, &code), "{said}");
    assert!(
        ran.stdout
            .contains("setting   HOME_THREAD_DATASET in .env.local"),
        "{}",
        ran.stdout
    );
    assert!(
        ran.stdout
            .contains("home_thread_dataset · Example Border Router #1A2B · in "),
        "{}",
        ran.stdout
    );
    assert!(ran.stdout.contains("jadpo config check"), "{}", ran.stdout);
    let checked = jadpo(&root, &["config", "check"], (false, false));
    let line = checked
        .stdout
        .lines()
        .find(|line| line.contains("home_thread_dataset"))
        .expect("the setting is listed");
    assert!(line.contains("set"), "{line}");
}

#[test]
fn json_names_what_was_written_and_never_the_value() {
    let root = project("json");
    let ((text, held), code) = (network(), code());
    let args = FetchArgs {
        json: true,
        ..args(&root)
    };
    let (ran, _) = fetched(&args, &code, &code, &held, Way::Well);
    let document: serde_json::Value = serde_json::from_str(&ran.stdout).expect("one document");
    assert_eq!(document["data"]["setting"], "home_thread_dataset");
    assert_eq!(document["data"]["variable"], "HOME_THREAD_DATASET");
    assert_eq!(document["data"]["file"], ".env.local");
    assert_eq!(
        document["data"]["border_router"],
        "Example Border Router #1A2B"
    );
    assert!(!shows(&ran.stdout, &text) && !shows(&ran.stdout, &code));
    assert_eq!(kept(&root), Some(text));

    let root = project("json-refused");
    let args = FetchArgs {
        root: root.clone(),
        ..args
    };
    let (ran, _) = fetched(&args, "shown-one-time", "typed-one-time", &held, Way::Well);
    let document: serde_json::Value = serde_json::from_str(&ran.stdout).expect("one document");
    assert_eq!(ran.code, 1);
    assert_eq!(document["diagnostics"][0]["rule"], "thread.code_refused");
}

#[test]
fn stdout_has_the_dataset_alone_and_no_file_does() {
    let root = project("stdout");
    let ((text, held), code) = (network(), code());
    let args = FetchArgs {
        stdout: true,
        ..args(&root)
    };
    let (ran, _) = fetched(&args, &code, &code, &held, Way::Well);
    assert_eq!(ran.code, 0, "{ran:?}");
    assert_eq!(ran.stdout, format!("{text}\n"));
    assert!(ran.stderr.contains("fetched"), "{}", ran.stderr);
    assert!(!shows(&ran.stderr, &text), "{}", ran.stderr);
    assert_eq!(kept(&root), None);
}

#[test]
fn a_wrong_code_is_refused_by_name_tried_once_and_writes_nothing() {
    let root = project("wrong-code");
    let (_, held) = network();
    let (shown, typed) = (code(), code());
    let (ran, sessions) = fetched(&args(&root), &shown, &typed, &held, Way::Well);
    assert_eq!((ran.code, sessions), (1, 1), "{ran:?}");
    assert!(ran.stderr.contains("thread.code_refused"), "{}", ran.stderr);
    assert!(
        ran.stderr
            .contains("`Example Border Router #1A2B` refused the one-time code"),
        "{}",
        ran.stderr
    );
    assert!(!shows(&ran.stderr, &typed), "{}", ran.stderr);
    assert_eq!((ran.stdout.as_str(), kept(&root)), ("", None));

    // One that can't be a code never reaches the border router.
    for typed in ["123456780", "12345", "a code with spaces"] {
        let (ran, sessions) = fetched(&args(&root), &shown, typed, &held, Way::Well);
        assert_eq!((ran.code, sessions), (1, 0), "{typed}: {ran:?}");
        assert!(ran.stderr.contains("thread.code_refused"), "{}", ran.stderr);
        assert!(ran.stderr.contains("Nothing was sent"), "{}", ran.stderr);
        assert!(!ran.stderr.contains(typed), "{}", ran.stderr);
    }
    assert_eq!(kept(&root), None);
}

#[test]
fn whatever_else_goes_wrong_is_named_and_writes_nothing() {
    let root = project("failed");
    let (text, held) = network();
    let code = code();
    for (way, said) in [
        (Way::Empty, "has no Thread network"),
        (Way::Refuses, "won't give its dataset"),
        (Way::Leaves, "ended the session"),
        (Way::OtherSuite, "It chose another kind of session"),
        (Way::BadProof, "It didn't prove one of its keys"),
        (Way::Long, "It sent a dataset longer than one can be"),
    ] {
        let (ran, _) = fetched(&args(&root), &code, &code, &held, way);
        assert_eq!(ran.code, 1, "{way:?}");
        assert!(ran.stderr.contains(said), "{way:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("thread.fetch_failed"), "{}", ran.stderr);
        assert_eq!(kept(&root), None, "{way:?}");
    }
    // What it gives is read as any other dataset is.
    let short = &held[..held.len() - 1];
    let (ran, _) = fetched(&args(&root), &code, &code, short, Way::Well);
    assert_eq!(ran.code, 1);
    assert!(
        ran.stderr.contains("it ends partway through"),
        "{}",
        ran.stderr
    );
    assert!(!shows(&ran.stderr, &text), "{}", ran.stderr);
    assert_eq!(kept(&root), None);
}

#[test]
fn a_setting_with_a_value_is_left_alone() {
    let root = project("kept");
    let made = jadpo(
        &root,
        &["config", "set", "home_thread_dataset", "--generate"],
        (false, false),
    );
    assert_eq!(made.code, 0, "{}", made.stderr);
    let before = kept(&root).expect("a value");

    // Before a code is asked for,
    let refused = jadpo(&root, &FETCH, (true, true));
    assert_ne!(refused.code, 0);
    assert!(refused.session.is_none());
    assert!(
        refused.stderr.contains("cli.config_generate_refused"),
        "{}",
        refused.stderr
    );
    assert!(!shows(&refused.stderr, &before), "{}", refused.stderr);
    // and after, for one set while it was typed.
    let ((_, held), code) = (network(), code());
    let (ran, _) = fetched(&args(&root), &code, &code, &held, Way::Well);
    assert_eq!(ran.code, 1);
    assert!(
        ran.stderr.contains("cli.config_generate_refused"),
        "{}",
        ran.stderr
    );
    assert_eq!(kept(&root), Some(before));
    // A pipe replaces nothing, so it isn't refused.
    let piped = jadpo(&root, &[&FETCH[..], &["--stdout"]].concat(), (true, false));
    assert!(piped.session.is_some(), "{}", piped.stderr);
}

#[test]
fn what_cannot_end_well_is_refused_before_a_code_is_asked_for() {
    let root = project("refused");
    let with = |more: &[&'static str]| [&FETCH[..], more].concat();
    for (args, terminals, rule, said) in [
        (
            FETCH.to_vec(),
            (false, false),
            "cli.thread_arguments",
            "needs a terminal",
        ),
        (
            with(&["123456788"]),
            (true, true),
            "cli.thread_arguments",
            "takes one setting",
        ),
        (
            with(&["--stdout"]),
            (true, true),
            "cli.config_generate_refused",
            "this is a terminal",
        ),
        (
            with(&["--stdout", "--json"]),
            (true, false),
            "cli.thread_arguments",
            "can't write JSON",
        ),
        (
            with(&["--border-router", " "]),
            (true, true),
            "cli.thread_arguments",
            "names no border router",
        ),
        (
            vec!["thread", "dataset", "fetch"],
            (true, true),
            "cli.thread_arguments",
            "needs the setting",
        ),
        (
            vec!["thread", "dataset", "fetch", "home_fabric"],
            (true, true),
            "cli.thread_arguments",
            "isn't a `Matter.ThreadDataset` setting",
        ),
        (
            vec!["thread", "dataset", "fetch", "home_dataset"],
            (true, true),
            "cli.thread_arguments",
            "Use `home_thread_dataset`",
        ),
        (
            vec!["thread", "dataset", "read"],
            (true, true),
            "cli.thread_arguments",
            "isn't something `jadpo thread dataset` does",
        ),
        (
            vec!["thread"],
            (true, true),
            "toolchain.not_built_yet",
            "can't show the app's radio and network yet",
        ),
    ] {
        let refused = jadpo(&root, &args, terminals);
        let all = format!("{}{}", refused.stdout, refused.stderr);
        assert_ne!(refused.code, 0, "{args:?}");
        assert!(refused.session.is_none(), "{args:?}");
        assert!(all.contains(rule), "{args:?}: {all}");
        assert!(all.contains(said), "{args:?}: {all}");
        // An argument that may be a code isn't said back.
        assert!(!all.contains("123456788"), "{all}");
    }
    let asked = jadpo(&root, &FETCH, (true, true));
    assert!(asked.session.is_some(), "{}", asked.stderr);
    assert_eq!(kept(&root), None);
}

#[test]
fn a_border_router_is_never_picked_for_you() {
    let root = project("chosen");
    let args = args(&root);
    let named = |name: &str| FetchArgs {
        router: Some(name.to_string()),
        ..args.clone()
    };
    let address = "192.0.2.7:49191".parse().unwrap();
    let two = || {
        Ok(vec![
            found("Hall hub", &[address]),
            found("Study hub", &[address]),
        ])
    };

    assert_eq!(
        chosen(&args, Ok(vec![found("Hall hub", &[address])]))
            .unwrap()
            .name,
        "Hall hub"
    );
    assert_eq!(
        chosen(&named("study HUB"), two()).unwrap().name,
        "Study hub"
    );
    let said = |problem: Box<jadpo_diag::Diagnostic>| format!("{problem:?}");
    for problem in [
        said(chosen(&args, Ok(Vec::new())).unwrap_err()),
        said(chosen(&args, Err("no network".to_string())).unwrap_err()),
        said(chosen(&args, two()).unwrap_err()),
        said(chosen(&named("Attic hub"), two()).unwrap_err()),
    ] {
        assert!(
            problem.contains("thread.border_router_unavailable"),
            "{problem}"
        );
    }
    let several = said(chosen(&args, two()).unwrap_err());
    assert!(
        several.contains("They are `Hall hub` and `Study hub`"),
        "{several}"
    );
    assert!(
        several.contains("--border-router <name>"),
        "a stranger's name is in no command: {several}"
    );
    let many = (0..20).map(|at| found(&format!("Hub {at}"), &[address]));
    let many = said(chosen(&args, Ok(many.collect())).unwrap_err());
    assert!(many.contains("and 12 more"), "{many}");
}
