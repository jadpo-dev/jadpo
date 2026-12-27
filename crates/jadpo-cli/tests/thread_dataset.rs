//! A `Matter.ThreadDataset` setting (area 11, "Through a border router on
//! your network"; chunk MT9): `jadpo config set` keeps a pasted dataset
//! byte for byte, or says what is wrong with it and keeps nothing, and
//! `--generate` makes a new network's; neither ever shows one. Every
//! dataset here is made as the test runs.
//!
//! What OpenThread makes of a generated one is asked of OpenThread itself
//! by the test that is ignored by name: it wants the project's own
//! simulated node, `ot-cli-ftd`, built from the release this crate's
//! reading of a dataset follows and named by `JADPO_TEST_OPENTHREAD`:
//!
//! ```text
//! git clone --depth 1 --branch v2026.12.0 --recurse-submodules --shallow-submodules https://github.com/openthread/openthread
//! cd openthread && ./script/cmake-build simulation
//! export JADPO_TEST_OPENTHREAD="$PWD/build/simulation/examples/apps/cli/ot-cli-ftd"
//! cargo test -p jadpo-cli --test integration thread_dataset -- --ignored
//! ```

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use jadpo_cli::config::{SetArgs, store};
use jadpo_cli::{Output, run};
use jadpo_std::matter::dataset;
use jadpo_term::{ColorChoice, Environment};

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n            thread: {\n                dataset: config.home_thread_dataset\n            }\n        }\n    }\n    events: {\n        store: main\n    }\n}\n";

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls.\n    home_fabric: Matter.Fabric\n    /// The Thread network new devices join.\n    home_thread_dataset: Matter.ThreadDataset\n}\n";

const LAMP: &str = "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";

const VARIABLE: &str = "HOME_THREAD_DATASET";

fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("thread-mt9-{name}"));
    let _ = fs::remove_dir_all(&root);
    let entities = root.join("domains/lighting/entities");
    fs::create_dir_all(&entities).expect("the project");
    fs::write(root.join("app.jadpo"), APP).expect("app.jadpo");
    fs::write(root.join("config.jadpo"), CONFIG).expect("config.jadpo");
    fs::write(entities.join("lamp.jadpo"), LAMP).expect("lamp.jadpo");
    let migrated = jadpo(&root, &["migrate", "new", "initial"], false);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

fn jadpo(root: &Path, args: &[&str], stdout_terminal: bool) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1798156800")
        .with_var("NO_COLOR", "1")
        .with_terminals(false, stdout_terminal, false)
        .with_cwd(root);
    run(&args, &env)
}

fn random(bytes: &mut [u8]) -> bool {
    getrandom::fill(bytes).is_ok()
}

fn generated() -> String {
    dataset::generate(&random).expect("a dataset")
}

fn paste(root: &Path, text: &str) -> Result<String, String> {
    let args = SetArgs {
        root: root.to_path_buf(),
        field: "home_thread_dataset".to_string(),
        choice: ColorChoice::Never,
    };
    let style = jadpo_term::Style::detect(
        &Environment::empty(),
        false,
        ColorChoice::Never,
        jadpo_term::Stream::Stdout,
    );
    store(&args, text)
        .map(|screen| screen.render(&style))
        .map_err(|problem| format!("{problem:?}"))
}

/// The value `.env.local` holds, as it was written there.
fn kept(root: &Path) -> Option<String> {
    let text = fs::read_to_string(root.join(".env.local")).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{VARIABLE}=")))
        .map(|value| value.trim_matches('"').to_string())
}

/// Whether `said` shows any of `text`, twelve of its digits together.
fn shows(said: &str, text: &str) -> bool {
    let (said, text) = (said.to_lowercase(), text.to_lowercase());
    text.as_bytes()
        .windows(12)
        .filter_map(|digits| std::str::from_utf8(digits).ok())
        .any(|digits| said.contains(digits))
}

/// A pasted dataset is a border router's own: its order, its case and the
/// parts this release doesn't know are kept.
#[test]
fn a_pasted_dataset_is_kept_byte_for_byte() {
    let root = project("pasted");
    // A wake-up channel, which `generate` never writes, before the rest.
    let text = format!("4a0300000f{}", generated()).to_uppercase();
    let shown = paste(&root, &text).expect("stored");
    assert!(shown.contains("configured locally"), "{shown}");
    assert!(!shows(&shown, &text), "{shown}");
    assert_eq!(kept(&root), Some(text.clone()));

    let checked = jadpo(&root, &["config", "check"], false);
    let line = checked
        .stdout
        .lines()
        .find(|line| line.contains("home_thread_dataset"))
        .expect("the setting is listed");
    assert!(line.contains("set") && line.contains(VARIABLE), "{line}");
    let said = format!("{}{}", checked.stdout, checked.stderr);
    assert!(!shows(&said, &text), "{said}");
}

/// What is wrong is said, so a person knows to copy it again, and nothing
/// of what they pasted is.
#[test]
fn a_broken_dataset_is_refused_with_why_and_is_never_shown() {
    let root = project("broken");
    let whole = generated();
    for (text, why) in [
        (
            whole[..whole.len() - 60].to_string(),
            "it ends partway through one of its parts",
        ),
        (
            format!("{whole}{}", &whole[..20]),
            "it gives its active timestamp twice",
        ),
        (whole[20..].to_string(), "it has no active timestamp"),
        (format!("dataset {whole}"), "written as hexadecimal digits"),
        ("ab".repeat(4000), "at most 508 hexadecimal digits"),
    ] {
        let said = paste(&root, &text).expect_err("refused");
        assert!(said.contains(why), "{why}: {said}");
        assert!(said.contains("configuration.value_invalid"), "{said}");
        assert!(!shows(&said, &text), "{said}");
        assert_eq!(kept(&root), None);
    }
}

#[test]
fn set_generate_makes_a_network_and_prints_nothing() {
    let root = project("generate");
    let set = ["config", "set", "home_thread_dataset", "--generate"];
    let made = jadpo(&root, &set, false);
    assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    assert_eq!((made.stdout.as_str(), made.stderr.as_str()), ("", ""));
    let text = kept(&root).expect("written");
    assert_eq!(dataset::check_text(&text), Ok(()));

    // A second would cut off the devices on the first.
    let again = jadpo(&root, &set, false);
    assert_ne!(again.code, 0);
    assert!(
        again.stderr.contains("cli.config_generate_refused"),
        "{}",
        again.stderr
    );
    assert!(again.stderr.contains("Thread network"), "{}", again.stderr);
    assert!(!again.stderr.contains("_PREVIOUS"), "{}", again.stderr);
    assert!(!shows(&again.stderr, &text), "{}", again.stderr);
    assert_eq!(kept(&root), Some(text));
}

#[test]
fn generate_writes_a_dataset_into_a_pipe_only() {
    let root = project("pipe");
    let args = ["config", "generate", "home_thread_dataset"];
    let piped = jadpo(&root, &args, false);
    assert_eq!(piped.code, 0, "{}{}", piped.stdout, piped.stderr);
    let text = piped.stdout.strip_suffix('\n').expect("one line");
    assert_eq!(dataset::check_text(text), Ok(()));
    assert_ne!(jadpo(&root, &args, false).stdout, piped.stdout);
    assert_eq!(kept(&root), None, "nothing is kept");

    let terminal = jadpo(&root, &args, true);
    assert_ne!(terminal.code, 0);
    let said = format!("{}{}", terminal.stdout, terminal.stderr);
    assert!(said.contains("cli.config_generate_refused"), "{said}");
}

/// OpenThread's simulated node, its command line on this test's pipes.
struct Node {
    process: Child,
    commands: ChildStdin,
    lines: Receiver<String>,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Node {
    /// Starts one in `folder`, where it keeps its settings.
    fn start(folder: &Path) -> Node {
        let program = std::env::var_os("JADPO_TEST_OPENTHREAD").unwrap_or_else(|| {
            panic!(
                "`JADPO_TEST_OPENTHREAD` names no `ot-cli-ftd`: the top of {} says how to build it",
                file!()
            )
        });
        let mut process = Command::new(program)
            .arg("1")
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("OpenThread's node starts");
        let commands = process.stdin.take().expect("its commands");
        let stdout = BufReader::new(process.stdout.take().expect("its answers"));
        let (say, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if say.send(line).is_err() {
                    break;
                }
            }
        });
        Node {
            process,
            commands,
            lines,
        }
    }

    /// What it answers `command` with, up to its `Done` or `Error`, which
    /// is last.
    fn ask(&mut self, command: &str) -> Vec<String> {
        writeln!(self.commands, "{command}").expect("it takes a command");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut answer = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).expect("it answers");
            // Its prompt, and the command it echoes.
            let line = line.trim_start_matches("> ").trim().to_string();
            if line.is_empty() || line == command {
                continue;
            }
            let ends = line == "Done" || line.starts_with("Error");
            answer.push(line);
            if ends {
                return answer;
            }
        }
    }

    /// Whether it takes `text` as its active dataset.
    fn takes(&mut self, text: &str) -> bool {
        let answer = self.ask(&format!("dataset set active {text}"));
        answer == ["Done"]
    }
}

/// `text` with the part of type `number` holding `value` instead.
fn with(text: &str, number: u8, value: &[u8]) -> String {
    let mut room = [0; dataset::MAX_BYTES];
    let mut rest = dataset::read(text, &mut room).expect("a dataset").tlvs();
    let mut out = String::new();
    while let [known, length, after @ ..] = rest {
        let (held, after) = after.split_at(usize::from(*length));
        let held = if *known == number { value } else { held };
        for byte in [*known, held.len() as u8].iter().chain(held) {
            out.push_str(&format!("{byte:02x}"));
        }
        rest = after;
    }
    out
}

/// OpenThread's own check of a dataset passes a generated one, gives it
/// back byte for byte, and forms its network; and it refuses what this
/// crate's reader does.
#[test]
#[ignore = "needs OpenThread's simulated node, which JADPO_TEST_OPENTHREAD names"]
fn openthread_forms_a_network_from_a_generated_dataset() {
    let folder = project("openthread");
    let mut node = Node::start(&folder);
    let mut last = String::new();
    for _ in 0..50 {
        last = generated();
        assert!(node.takes(&last));
        assert_eq!(node.ask("dataset active -x"), [last.as_str(), "Done"]);
    }

    let mut wrong = vec![
        last[..last.len() - 60].to_string(),
        format!("{last}{}", &last[..20]),
    ];
    for (number, value) in [
        // A channel no radio has, a mask of none, the broadcast PAN ID,
        // an id of nothing, a prefix that isn't local, half a key and a
        // name that isn't text.
        (0, &[0, 0, 10][..]),
        (53, &[0, 4, 0, 0, 0, 0]),
        (1, &[0xff; 2]),
        (2, &[0; 8]),
        (7, &[0x20; 8]),
        (5, &[7; 8]),
        (3, &[0xff; 4]),
    ] {
        wrong.push(with(&last, number, value));
    }
    for wrong in wrong {
        assert!(dataset::check_text(&wrong).is_err());
        assert!(!node.takes(&wrong));
    }
    assert_eq!(node.ask("dataset active -x"), [last.as_str(), "Done"]);

    assert_eq!(node.ask("ifconfig up"), ["Done"]);
    assert_eq!(node.ask("thread start"), ["Done"]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while node.ask("state")[0] != "leader" {
        assert!(Instant::now() < deadline, "it never led its network");
        std::thread::sleep(Duration::from_millis(200));
    }
    let said = node.ask("networkname");
    assert_eq!(said.last().map(String::as_str), Some("Done"));
    assert!(said[0].starts_with("jadpo-"), "{said:?}");
}
