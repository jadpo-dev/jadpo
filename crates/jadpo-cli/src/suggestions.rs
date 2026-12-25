//! `jadpo suggest` (area 14, "Suggestions"; chunk 5.5x): where code could
//! use a standard type or operation, read through `jadpo_check::suggest`,
//! and the agent's routine around it: `--catalogue` to review the rest,
//! `ignore` to keep a finding quiet, `found` to teach a miss, `share` to
//! send what was learned (roadmap 5.5y). It hints and never edits source,
//! apart from formatting it first as `jadpo fmt` does.
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, matching `jadpo fix` and `jadpo declines`, run
//! unattended, so its assumptions are marked):
//!
//! - *Job.* An agent that has written code finds where a standard type or
//!   operation would do the job, makes the edits itself, and tells Jadpo
//!   what it found or chose to leave. Mode: review. The agent reads every
//!   line, so the screen is a list it can act on, then the routine.
//! - The scan is one list, as `jadpo fix` is: the bold heading
//!   `Suggestions`, a row per finding in file order, its number (`S1`), its
//!   place (`path:line`, never cut), what it suggests, the signal, and the
//!   snippet; when a snippet doesn't fit in 80 columns, every snippet goes
//!   on the line under its row, as `jadpo declines list` does with long
//!   reasons, cut with `…` only past that line. Then the bold heading `What
//!   to do` and the routine, one instruction per line, each command whole.
//!   The footer counts the suggestions and files, and the findings taken
//!   since the last run (assumption: a count, since the findings
//!   themselves are gone). No hint: the routine says what to do.
//! - *States.* Suggestions; none (`✓ No suggestions`, the routine kept,
//!   since reviewing the rest still applies, without the ignore line);
//!   files that don't parse (stopped on the syntax errors, as every
//!   command that writes source is); a hand-edited record
//!   (`suggest.record_invalid`).
//! - `ignore` and `found` are each one status line with rows, as `jadpo
//!   config set` is: `✓ Ignored S1, Money conversion` with the snippet,
//!   place and reason; `✓ Recorded a missed Money at <place>` with the
//!   snippet and reason, and the hint `jadpo suggest`, which finds the
//!   pattern elsewhere.
//! - `--catalogue` is one list headed `Catalogue`: each type or operation,
//!   the signal and what it looks for, wrapped under its row when long.
//! - *Refused* (a missing or unknown number, a place with nothing to read,
//!   an unknown type or operation, no reason) is `cli.suggest_arguments`,
//!   with the nearest name.
//!
//! The registry's findings (roadmap R8; the same shape pass, unattended):
//!
//! - A copy of a published function and a function named for a standard
//!   one join the one list, in file order and in its columns, so there is
//!   nothing new to learn to read them. What a copy suggests is its
//!   package and declaration, `@acme/postcodes uk.parse`, as `jadpo package
//!   search` lists a result; its snippet is the declaration's first line,
//!   never its body.
//! - The routine gains one line only while a copy is listed: add the
//!   package and call it, the one step an agent can't infer from a name.
//! - *States.* Answered (nothing more: calm); turned off, or nothing of
//!   the app's own to ask about (nothing on the screen; `--json` says
//!   which); not reached or not served yet (the summary's last fact,
//!   `registry not reached`, in the warning colour: the scan worked but is
//!   missing something; assumption: no hint, since only a person can fix
//!   a connection and the agent should carry on).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use jadpo_check::suggest::functions::{self, Published};
use jadpo_check::suggest::{self, Finding, Signal, Snippet, Taught, record, taught};
use jadpo_diag::{Diagnostic, rule};
use jadpo_registry::protocol::{FingerprintAnswer, FingerprintQuery, MOST_PREFIXES, Request};
use jadpo_term::{Block, Fact, Json, Outcome, Screen, Token, shown_path};
use serde_json::Value;

use crate::fmt::project_needed;
use crate::migrate::blocked;
use crate::run::{Call, Reply, either, quoted};
use crate::suggest::nearest;

/// What `jadpo suggest` does besides scanning.
pub const ACTIONS: &[crate::table::Value] = &[
    crate::table::Value {
        name: "ignore",
        description: "Keep a suggestion quiet until its code changes",
    },
    crate::table::Value {
        name: "found",
        description: "Record something the scan missed, before changing it",
    },
    crate::table::Value {
        name: "share",
        description: "Send what was learned to Jadpo HQ",
    },
];

/// The local, untracked folder, and the files in it.
const LOCAL: &str = ".jadpo";
const LAST: &str = ".jadpo/suggest_last";
const PENDING: &str = ".jadpo/suggest_pending";
const SIGNALS: &str = ".jadpo/suggest_signals";

/// The widest a list row may be.
const WIDTH: usize = 80;

pub fn suggest(call: &Call) -> Reply {
    if call.flag("--catalogue") {
        if !call.arguments.is_empty() {
            return Reply::failed(
                Diagnostic::new(
                    &rule::CLI_SUGGEST_ARGUMENTS,
                    "`--catalogue` lists the signals on its own",
                )
                .reason("The catalogue is the same for every project, so it takes no action.")
                .next("Run `jadpo suggest --catalogue`"),
            );
        }
        return catalogue();
    }
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_needed("suggest");
    };
    let action = call.arguments.first().map(String::as_str);
    if action != Some("share")
        && let Some(flag) = crate::share::FLAGS.iter().find(|flag| call.flag(flag))
    {
        return arguments(
            format!("`{flag}` goes with `jadpo suggest share`"),
            "Only sharing sends, approves, declines or replaces the token.",
            format!("Run `jadpo suggest share {flag}`"),
        );
    }
    match action {
        None => scan(call, &cwd, &root),
        Some("ignore") => ignore(call, &root),
        Some("found") => found(call, &cwd, &root),
        Some("share") => crate::share::share(call, &cwd, &root),
        Some(other) => {
            let names: Vec<&str> = ACTIONS.iter().map(|action| action.name).collect();
            let diagnostic = Diagnostic::new(
                &rule::CLI_SUGGEST_ARGUMENTS,
                format!("`{other}` isn't something `jadpo suggest` does"),
            );
            Reply::failed(match nearest(other, names.iter().copied()) {
                Some(near) => diagnostic
                    .reason(format!(
                        "`jadpo suggest` scans, or can {}. Did you mean `{near}`?",
                        either(&quoted(&names))
                    ))
                    .next(format!("Use `jadpo suggest {near}`")),
                None => diagnostic
                    .reason(format!(
                        "`jadpo suggest` scans, or can {}.",
                        either(&quoted(&names))
                    ))
                    .next("Run `jadpo suggest` to scan the project"),
            })
        }
    }
}

pub(crate) fn arguments(
    message: impl Into<String>,
    reason: impl Into<String>,
    next: impl Into<String>,
) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::CLI_SUGGEST_ARGUMENTS, message)
            .reason(reason)
            .next(next),
    )
}

pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

// --- local files --------------------------------------------------------

/// The JSON objects of a JSON-lines file; nothing when it is missing, and
/// a line that isn't one is skipped, since the file is local state.
pub(crate) fn read_lines(root: &Path, file: &str) -> Vec<serde_json::Map<String, Value>> {
    let Ok(text) = std::fs::read_to_string(root.join(file)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| match serde_json::from_str(line) {
            Ok(Value::Object(object)) => Some(object),
            _ => None,
        })
        .collect()
}

/// Makes `.jadpo/` and keeps it out of git.
pub(crate) fn local_folder(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root.join(LOCAL))?;
    let path = root.join(".gitignore");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let ignored = text
        .lines()
        .any(|line| matches!(line.trim(), ".jadpo" | ".jadpo/" | "/.jadpo" | "/.jadpo/"));
    if !ignored {
        let mut added = text;
        if !added.is_empty() && !added.ends_with('\n') {
            added.push('\n');
        }
        added.push_str(".jadpo/\n");
        std::fs::write(&path, added)?;
    }
    Ok(())
}

fn write_lines(root: &Path, file: &str, lines: &[Value]) -> Result<(), Box<Diagnostic>> {
    let mut text = String::new();
    for line in lines {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    local_folder(root)
        .and_then(|()| std::fs::write(root.join(file), text))
        .map_err(|error| write_failed(file, &error))
}

fn append_lines(root: &Path, file: &str, lines: &[Value]) -> Result<(), Box<Diagnostic>> {
    if lines.is_empty() {
        return Ok(());
    }
    let mut kept: Vec<Value> = read_lines(root, file)
        .into_iter()
        .map(Value::Object)
        .collect();
    kept.extend(lines.iter().cloned());
    write_lines(root, file, &kept)
}

pub(crate) fn write_failed(file: &str, error: &std::io::Error) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            format!("`{file}` couldn't be written"),
        )
        .reason(format!("{error}."))
        .next("Check that the project's folder is writable, then run the command again"),
    )
}

pub(crate) fn text(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// A pending entry to share (area 14, "What is kept, and where").
fn pending(
    kind: &str,
    signal: Signal,
    suggestion: &str,
    snippet: &Snippet,
    reason: Option<&str>,
    canonical: bool,
) -> Value {
    let mut entry = serde_json::json!({
        "kind": kind,
        "signal": signal.word(),
        "suggestion": suggestion,
        "hash": snippet.hash,
        "textHash": snippet.text_hash,
        "text": snippet.text,
    });
    if canonical {
        entry["canonical"] = Value::from(snippet.canonical.clone());
    }
    if let Some(reason) = reason {
        entry["reason"] = Value::from(reason);
    }
    entry
}

/// A finding as the last scan's note keeps it.
fn noted(number: usize, finding: &Finding) -> Value {
    let snippet = &finding.snippet;
    serde_json::json!({
        "number": format!("S{number}"),
        "path": snippet.path,
        "line": snippet.line,
        "start": snippet.start,
        "end": snippet.end,
        "signal": finding.signal.word(),
        "suggestion": finding.suggestion,
        "reason": finding.reason,
        "text": snippet.text,
        "shown": snippet.shown,
        "canonical": snippet.canonical,
        "hash": snippet.hash,
        "textHash": snippet.text_hash,
    })
}

/// A snippet back from the note.
fn snippet_of(object: &serde_json::Map<String, Value>) -> Snippet {
    let number = |key: &str| object.get(key).and_then(Value::as_u64).unwrap_or(0) as u32;
    Snippet {
        path: text(object, "path"),
        line: number("line"),
        start: number("start"),
        end: number("end"),
        text: text(object, "text"),
        shown: text(object, "shown"),
        canonical: text(object, "canonical"),
        hash: text(object, "hash"),
        text_hash: text(object, "textHash"),
    }
}

/// The taught patterns: the committed record, with any pattern taught
/// into the local cache before the record existed moved into it. The cache
/// is rewritten from the record.
fn taught(root: &Path) -> Result<Vec<Taught>, Box<Diagnostic>> {
    let mut entries = match std::fs::read_to_string(root.join(taught::FILE)) {
        Ok(text) => taught::parse(&text).map_err(|(line, why)| {
            record_invalid(
                taught::FILE,
                &text,
                line,
                &why,
                "`jadpo suggest found`",
                "record the misses again with `jadpo suggest found`",
            )
        })?,
        Err(_) => Vec::new(),
    };
    let before = entries.len();
    for object in read_lines(root, SIGNALS) {
        let cached = Taught {
            hash: text(&object, "hash"),
            canonical: text(&object, "canonical"),
            suggestion: text(&object, "suggestion"),
            reason: text(&object, "reason"),
        };
        if cached.hash.is_empty()
            || cached.canonical.is_empty()
            || suggest::hash(&cached.canonical) != cached.hash
        {
            continue;
        }
        if !entries
            .iter()
            .any(|t| t.hash == cached.hash && t.suggestion == cached.suggestion)
        {
            entries.push(cached);
        }
    }
    if entries.len() > before {
        write_taught(root, &entries)?;
    }
    Ok(entries)
}

/// Writes the taught record and its local cache.
fn write_taught(root: &Path, entries: &[Taught]) -> Result<(), Box<Diagnostic>> {
    std::fs::write(root.join(taught::FILE), taught::render(entries))
        .map_err(|error| write_failed(taught::FILE, &error))?;
    let cache: Vec<Value> = entries
        .iter()
        .map(|t| {
            serde_json::json!({
                "hash": t.hash,
                "canonical": t.canonical,
                "suggestion": t.suggestion,
                "reason": t.reason,
            })
        })
        .collect();
    write_lines(root, SIGNALS, &cache)
}

/// A committed record that can't be read: `text`'s line `line` (from 0)
/// is wrong, as `why` says.
fn record_invalid(
    file: &str,
    text: &str,
    line: usize,
    why: &str,
    writer: &str,
    again: &str,
) -> Box<Diagnostic> {
    let problem = Diagnostic::new(
        &rule::SUGGEST_RECORD_INVALID,
        format!("`{file}` can't be read"),
    );
    // A merge of two branches that both changed the record leaves git's
    // markers in it, and both sides' entries are worth keeping.
    let marker = text.lines().nth(line).is_some_and(|written| {
        ["<<<<<<<", "=======", ">>>>>>>", "|||||||"]
            .iter()
            .any(|mark| written.starts_with(mark))
    });
    if marker {
        return Box::new(
            problem
                .reason(format!(
                    "Line {} is a marker git leaves when two branches both changed the record, and the lines on either side of it are each branch's.",
                    line + 1
                ))
                .next("Keep the entries of both sides, delete the marker lines, then run `jadpo suggest` again"),
        );
    }
    Box::new(
        problem
            .reason(format!(
                "Line {}: {why}. The record is written by {writer}, never by hand.",
                line + 1
            ))
            .next(format!("Restore `{file}` from git, then {again}")),
    )
}

/// The ignored suggestions, or why the record can't be read.
fn ignores(root: &Path) -> Result<(Vec<record::Ignore>, bool), Box<Diagnostic>> {
    let path = root.join(record::FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok((Vec::new(), false));
    };
    record::parse(&text)
        .map(|entries| (entries, true))
        .map_err(|(line, why)| {
            record_invalid(
                record::FILE,
                &text,
                line,
                &why,
                "`jadpo suggest ignore`",
                "ignore suggestions again with `jadpo suggest ignore`",
            )
        })
}

fn write_record(root: &Path, entries: &[record::Ignore]) -> Result<(), Box<Diagnostic>> {
    std::fs::write(root.join(record::FILE), record::render(entries))
        .map_err(|error| write_failed(record::FILE, &error))
}

// --- the scan -----------------------------------------------------------

/// The routine the scan ends with: the agent's instruction.
fn routine(any: bool, published: bool, sharing: bool) -> Vec<String> {
    let mut lines = vec![
        "Review the rest of the code against `jadpo suggest --catalogue`.".to_string(),
        "Before changing code for something it missed, run".to_string(),
        "`jadpo suggest found <file>:<line> <Type or operation> \"<why>\"`.".to_string(),
    ];
    if any {
        lines.push("To keep one quiet, run `jadpo suggest ignore <number> \"<why>\"`.".to_string());
    }
    if published {
        lines.push(
            "To use a published one, run `jadpo package add <package>` and call it.".to_string(),
        );
    }
    if sharing {
        lines.push("When done, run `jadpo suggest share`.".to_string());
    }
    lines
}

fn cut(text: &str, width: usize) -> String {
    let one_line = text.replace('\n', " ");
    if one_line.chars().count() <= width {
        return one_line;
    }
    let kept: String = one_line.chars().take(width.saturating_sub(1)).collect();
    format!("{}…", kept.trim_end())
}

fn scan(call: &Call, cwd: &Path, root: &Path) -> Reply {
    // Formatting first, as `jadpo fmt` does, so a snippet's text is the
    // formatter's.
    let _ = crate::fmt::fmt(&Call {
        arguments: Vec::new(),
        flags: Vec::new(),
        values: Vec::new(),
        cwd: Some(root.to_path_buf()),
        environment: call.environment.clone(),
        json: false,
    });
    let loaded = jadpo_db::load(root);
    let syntax: Vec<Diagnostic> = jadpo_check::check(&loaded.db, loaded.project)
        .into_iter()
        .filter(|d| d.rule.id.starts_with("syntax."))
        .collect();
    if !syntax.is_empty() {
        return blocked(&loaded, cwd, syntax, "suggest stopped");
    }
    let (mut ignored, recorded) = match ignores(root) {
        Ok(read) => read,
        Err(problem) => return Reply::failed(*problem),
    };
    let taught = match taught(root) {
        Ok(taught) => taught,
        Err(problem) => return Reply::failed(*problem),
    };
    let registry = ask_registry(call, &loaded);
    let answered = matches!(registry, Registry::Answered(_));
    let published = match &registry {
        Registry::Answered(published) => published.as_slice(),
        _ => &[],
    };
    let all = suggest::scan(&loaded.db, loaded.project, &taught, published);
    // An ignore no finding has any more is stale: its code changed or went.
    // Without the registry's answer a copy can't be told apart from code
    // that changed, so an ignore of one is kept.
    let before = ignored.len();
    ignored.retain(|ignore| {
        (!answered && ignore.signal == Signal::Published)
            || all
                .iter()
                .any(|f| ignore.covers(&f.snippet.hash, f.signal, &f.suggestion))
    });
    let stale = before - ignored.len();
    if recorded
        && stale > 0
        && let Err(problem) = write_record(root, &ignored)
    {
        return Reply::failed(*problem);
    }
    let (quiet, findings): (Vec<Finding>, Vec<Finding>) = all.into_iter().partition(|f| {
        ignored
            .iter()
            .any(|ignore| ignore.covers(&f.snippet.hash, f.signal, &f.suggestion))
    });
    // A finding of the last scan that is gone was taken.
    let mut accepted = Vec::new();
    for object in read_lines(root, LAST) {
        let snippet = snippet_of(&object);
        let Some(signal) = Signal::from_word(&text(&object, "signal")) else {
            continue;
        };
        // A copy the registry wasn't asked about this time wasn't taken.
        if signal == Signal::Published && !answered {
            continue;
        }
        let suggestion = text(&object, "suggestion");
        let still = findings.iter().chain(&quiet).any(|f| {
            f.snippet.hash == snippet.hash && f.signal == signal && f.suggestion == suggestion
        });
        let now_ignored = ignored
            .iter()
            .any(|ignore| ignore.covers(&snippet.hash, signal, &suggestion));
        if !still && !now_ignored {
            accepted.push(pending(
                "accepted",
                signal,
                &suggestion,
                &snippet,
                None,
                false,
            ));
        }
    }
    if let Err(problem) = append_lines(root, PENDING, &accepted) {
        return Reply::failed(*problem);
    }
    let note: Vec<Value> = findings
        .iter()
        .enumerate()
        .map(|(i, finding)| noted(i + 1, finding))
        .collect();
    if let Err(problem) = write_lines(root, LAST, &note) {
        return Reply::failed(*problem);
    }

    let shown_root = jadpo_db::shown_root(cwd, root);
    let numbers: Vec<String> = (1..=findings.len()).map(|n| format!("S{n}")).collect();
    let places: Vec<String> = findings
        .iter()
        .map(|f| {
            format!(
                "{}:{}",
                shown_path(shown_root.as_deref(), &f.snippet.path),
                f.snippet.line
            )
        })
        .collect();
    let width = |items: &mut dyn Iterator<Item = usize>| items.max().unwrap_or(0);
    let number_width = width(&mut numbers.iter().map(String::len));
    let place_width = width(&mut places.iter().map(String::len));
    let suggestion_width = width(&mut findings.iter().map(|f| f.suggestion.chars().count()));
    let signal_width = width(&mut findings.iter().map(|f| f.signal.word().len()));
    let prefixes: Vec<String> = findings
        .iter()
        .zip(numbers.iter().zip(&places))
        .map(|(finding, (number, place))| {
            format!(
                "{number:number_width$}  {place:place_width$}  {:suggestion_width$}  {:signal_width$}",
                finding.suggestion,
                finding.signal.word()
            )
        })
        .collect();
    // When a snippet doesn't fit beside its row, every snippet goes on the
    // line under its row, so the list keeps one shape and a snippet is
    // read whole wherever it can be.
    let fits = findings.iter().zip(&prefixes).all(|(finding, prefix)| {
        2 + prefix.chars().count() + 2 + finding.snippet.shown.chars().count() <= WIDTH
    });
    let mut lines = Vec::new();
    for (finding, prefix) in findings.iter().zip(&prefixes) {
        if fits {
            lines.push(format!("{prefix}  {}", finding.snippet.shown));
        } else {
            lines.push(prefix.clone());
            let indent = number_width + 2;
            lines.push(format!(
                "{:indent$}{}",
                "",
                cut(&finding.snippet.shown, WIDTH - 2 - indent)
            ));
        }
    }
    let files: BTreeSet<&str> = findings.iter().map(|f| f.snippet.path.as_str()).collect();
    let mut facts = Vec::new();
    if !findings.is_empty() {
        facts.push(Fact::plain(count(files.len(), "file", "files")));
    }
    if !accepted.is_empty() {
        facts.push(Fact::plain(format!(
            "{} since the last run",
            count(accepted.len(), "taken", "taken")
        )));
    }
    if !quiet.is_empty() {
        facts.push(Fact::plain(format!("{} ignored", quiet.len())));
    }
    if stale > 0 {
        facts.push(Fact::plain(count(
            stale,
            "stale ignore dropped",
            "stale ignores dropped",
        )));
    }
    if matches!(registry, Registry::Unreached(_)) {
        facts.push(Fact {
            text: "registry not reached".to_string(),
            tone: Some(Token::Warning),
        });
    }
    // Sharing turned off, or no HQ to share with yet, drops the
    // instruction to share.
    let settings = jadpo_check::suggest::settings::settings(&loaded.db, loaded.project);
    let sharing = crate::share::turned_off(call, settings, root, None).is_none()
        && crate::hq::configured(&call.environment).is_some();
    let instruction = routine(
        !findings.is_empty(),
        findings.iter().any(|f| f.signal == Signal::Published),
        sharing,
    );
    let mut screen = Screen::new();
    if !findings.is_empty() {
        screen.push(Block::Section {
            heading: "Suggestions".to_string(),
            lines,
        });
    }
    screen.push(Block::Section {
        heading: "What to do".to_string(),
        lines: instruction.clone(),
    });
    screen.push(Block::summary(
        Outcome::Success,
        if findings.is_empty() {
            "No suggestions".to_string()
        } else {
            count(findings.len(), "suggestion", "suggestions")
        },
        facts,
    ));
    let data = Json::object([
        (
            "findings",
            Json::array(
                findings
                    .iter()
                    .zip(&numbers)
                    .map(|(f, number)| finding_json(number, f)),
            ),
        ),
        ("accepted", accepted.len().into()),
        ("ignored", quiet.len().into()),
        ("registry", registry.json()),
        ("staleIgnores", stale.into()),
        (
            "instruction",
            Json::array(instruction.iter().map(|line| Json::from(line.as_str()))),
        ),
    ]);
    Reply::screen(screen, data)
}

// --- the registry -----------------------------------------------------

/// The variable that stops the scan asking the registry, on a machine or
/// in CI: any value but `on`.
pub const REGISTRY_SWITCH: &str = "JADPO_SUGGEST_REGISTRY";

/// What the registry gave the scan.
enum Registry {
    /// Its answer: the published functions with one of the prefixes.
    Answered(Vec<Published>),
    /// Not asked: the app has no functions or actions of its own.
    NotAsked,
    /// Not asked, by [`REGISTRY_SWITCH`].
    Off(String),
    /// Asked, with no answer that could be read, and why.
    Unreached(String),
}

impl Registry {
    fn json(&self) -> Json {
        let (state, reason) = match self {
            Registry::Answered(_) => ("answered", None),
            Registry::NotAsked => ("not_asked", None),
            Registry::Off(why) => ("off", Some(why)),
            Registry::Unreached(why) => ("unreachable", Some(why)),
        };
        let mut fields = vec![("state", Json::from(state))];
        if let Some(reason) = reason {
            fields.push(("reason", Json::from(reason.as_str())));
        }
        Json::object(fields)
    }
}

/// Asks the registry which published functions share a prefix of the app's
/// own functions' source fingerprints (area 14, "Signals"; area 11, "The
/// registry protocol"). It sends the prefixes alone, a thousand at a time,
/// and an unreachable registry never stops the scan.
fn ask_registry(call: &Call, loaded: &jadpo_db::Loaded) -> Registry {
    if let Some(value) = call.environment.var(REGISTRY_SWITCH)
        && !value.is_empty()
        && value != "on"
    {
        return Registry::Off(format!("{REGISTRY_SWITCH}={value} in the environment"));
    }
    let own = functions::own_functions(&loaded.db, loaded.project);
    let prefixes = functions::prefixes(&own);
    if prefixes.is_empty() {
        return Registry::NotAsked;
    }
    let client = crate::registry::Client::of(&call.environment);
    let mut published = Vec::new();
    for batch in prefixes.chunks(MOST_PREFIXES) {
        let request = Request::QueryFingerprints(FingerprintQuery {
            prefixes: batch.to_vec(),
        });
        match client.ask_if_served::<FingerprintAnswer>(&request) {
            Ok(None) => {
                return Registry::Unreached(
                    "It doesn't answer `POST fingerprints/query` yet.".to_string(),
                );
            }
            Ok(Some(answer)) => {
                published.extend(answer.fingerprints.into_iter().map(|f| Published {
                    package: f.package.to_string(),
                    version: f.version.to_string(),
                    declaration: f.declaration,
                    source: f.source.to_string(),
                }))
            }
            Err(crate::registry::Asked::Unreachable(diagnostic)) => {
                return Registry::Unreached(
                    diagnostic
                        .reason
                        .clone()
                        .unwrap_or(diagnostic.message.clone()),
                );
            }
            Err(crate::registry::Asked::Failure(code, message)) => {
                return Registry::Unreached(match message {
                    Some(message) => format!("It answered `{code}`: {message}"),
                    None => format!("It answered `{code}`."),
                });
            }
        }
    }
    Registry::Answered(published)
}

fn finding_json(number: &str, finding: &Finding) -> Json {
    let snippet = &finding.snippet;
    Json::object([
        ("number", Json::from(number)),
        ("path", Json::from(snippet.path.as_str())),
        ("line", Json::from(snippet.line as usize)),
        ("start", Json::from(snippet.start as usize)),
        ("end", Json::from(snippet.end as usize)),
        ("suggestion", Json::from(finding.suggestion.as_str())),
        ("signal", Json::from(finding.signal.word())),
        (
            "package",
            finding
                .package
                .as_ref()
                .map_or(Json::Null, |(package, _)| Json::from(package.as_str())),
        ),
        (
            "version",
            finding
                .package
                .as_ref()
                .map_or(Json::Null, |(_, version)| Json::from(version.as_str())),
        ),
        ("reason", Json::from(finding.reason.as_str())),
        ("text", Json::from(snippet.text.as_str())),
        ("canonical", Json::from(snippet.canonical.as_str())),
        ("hash", Json::from(snippet.hash.as_str())),
        ("textHash", Json::from(snippet.text_hash.as_str())),
    ])
}

// --- ignore ---------------------------------------------------------------

fn ignore(call: &Call, root: &Path) -> Reply {
    let note = read_lines(root, LAST);
    let numbers: Vec<String> = note.iter().map(|object| text(object, "number")).collect();
    let Some(written) = call.arguments.get(1) else {
        return arguments(
            "`jadpo suggest ignore` needs a suggestion's number",
            "It keeps one finding of the last scan quiet, by the number the scan gave it.",
            "Run `jadpo suggest`, then `jadpo suggest ignore <number> \"<why>\"`",
        );
    };
    let wanted = written.to_uppercase();
    let wanted = if wanted.starts_with('S') {
        wanted
    } else {
        format!("S{wanted}")
    };
    let Some(object) = note.iter().find(|object| text(object, "number") == wanted) else {
        let reason = if numbers.is_empty() {
            "The last scan found nothing to ignore, or `jadpo suggest` hasn't run here yet."
                .to_string()
        } else {
            format!(
                "The last scan numbered its suggestions {}.",
                either(&numbers)
            )
        };
        return arguments(
            format!("`{written}` isn't a suggestion of the last scan"),
            reason,
            "Run `jadpo suggest` to see the numbers",
        );
    };
    let reason = call
        .arguments
        .get(2)
        .map(|why| why.trim().to_string())
        .unwrap_or_default();
    if reason.is_empty() {
        return arguments(
            format!("`jadpo suggest ignore {wanted}` needs a reason"),
            "A reason tells whoever reads the record, and Jadpo when it is shared, why the suggestion is wrong here.",
            format!("Run `jadpo suggest ignore {wanted} \"<why>\"`"),
        );
    }
    let Some(signal) = Signal::from_word(&text(object, "signal")) else {
        return arguments(
            format!("`{wanted}` can't be read from the last scan"),
            "The scan's note is local state that has been changed.",
            "Run `jadpo suggest` again",
        );
    };
    let suggestion = text(object, "suggestion");
    let snippet = snippet_of(object);
    let (mut entries, _) = match ignores(root) {
        Ok(read) => read,
        Err(problem) => return Reply::failed(*problem),
    };
    entries.retain(|entry| !entry.covers(&snippet.hash, signal, &suggestion));
    entries.push(record::Ignore {
        hash: snippet.hash.clone(),
        signal,
        suggestion: suggestion.clone(),
        reason: reason.clone(),
    });
    if let Err(problem) = write_record(root, &entries) {
        return Reply::failed(*problem);
    }
    let entry = pending(
        "ignored",
        signal,
        &suggestion,
        &snippet,
        Some(&reason),
        false,
    );
    if let Err(problem) = append_lines(root, PENDING, &[entry]) {
        return Reply::failed(*problem);
    }
    let place = format!("{}:{}", snippet.path, snippet.line);
    let screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: format!("Ignored {wanted}, {suggestion} {}", signal.word()),
        rows: vec![
            ("snippet".to_string(), cut(&snippet.shown, 60)),
            ("place".to_string(), place.clone()),
            ("reason".to_string(), reason.clone()),
        ],
    });
    let data = Json::object([
        ("number", Json::from(wanted.as_str())),
        ("suggestion", Json::from(suggestion.as_str())),
        ("signal", Json::from(signal.word())),
        ("hash", Json::from(snippet.hash.as_str())),
        ("path", Json::from(snippet.path.as_str())),
        ("line", Json::from(snippet.line as usize)),
        ("reason", Json::from(reason.as_str())),
        ("record", Json::from(record::FILE)),
    ]);
    Reply::screen(screen, data)
}

// --- found ----------------------------------------------------------------

fn found(call: &Call, cwd: &Path, root: &Path) -> Reply {
    let usage = "Run `jadpo suggest found <file>:<line> <Type or operation> \"<why>\"`";
    let Some(place) = call.arguments.get(1) else {
        return arguments(
            "`jadpo suggest found` needs the place it missed",
            "It records the snippet at a line, before the code changes, so its text survives the fix.",
            usage,
        );
    };
    let Some((file, line)) = place
        .rsplit_once(':')
        .and_then(|(file, line)| Some((file, line.parse::<u32>().ok().filter(|n| *n > 0)?)))
    else {
        return arguments(
            format!("`{place}` isn't a place"),
            "A place is a file and a line, such as `domains/shop/actions/pence_of.jadpo:5`.",
            usage,
        );
    };
    let Some(path) = project_path(cwd, root, file) else {
        return arguments(
            format!("`{file}` isn't a file of this project"),
            "The place names a `.jadpo` file inside the project.",
            usage,
        );
    };
    let Some(suggestion) = call.arguments.get(2) else {
        return arguments(
            format!("`jadpo suggest found {place}` needs the type or operation"),
            "It records what the code should use, such as `Money` or `list.sum`.",
            usage,
        );
    };
    let known = suggest::suggestions();
    if !known.contains(suggestion) {
        let diagnostic = Diagnostic::new(
            &rule::CLI_SUGGEST_ARGUMENTS,
            format!("`{suggestion}` isn't a standard type or operation"),
        );
        return Reply::failed(match nearest(suggestion, known.iter().map(String::as_str)) {
            Some(near) => diagnostic
                .reason(format!("A suggestion names a standard type or operation. Did you mean `{near}`?"))
                .next(format!("Use `{near}` instead of `{suggestion}`")),
            None => diagnostic
                .reason("A suggestion names a standard type, such as `Money`, or an operation, such as `list.sum`.")
                .next("Run `jadpo suggest --catalogue` to see the types and operations it knows"),
        });
    }
    let reason = call
        .arguments
        .get(3)
        .map(|why| why.trim().to_string())
        .unwrap_or_default();
    if reason.is_empty() {
        return arguments(
            format!("`jadpo suggest found {place} {suggestion}` needs a reason"),
            "A reason says why the code should use it, for whoever reads it and for Jadpo when it is shared.",
            format!("Run `jadpo suggest found {place} {suggestion} \"<why>\"`"),
        );
    }
    let loaded = jadpo_db::load(root);
    let Some(snippet) = suggest::snippet_at(&loaded.db, loaded.project, &path, line) else {
        return arguments(
            format!("`{path}:{line}` has nothing `jadpo suggest` can record"),
            "The line holds no statement, field or parameter: name the line where the code that should change starts.",
            usage,
        );
    };
    let mut entries = match taught(root) {
        Ok(entries) => entries,
        Err(problem) => return Reply::failed(*problem),
    };
    entries.push(Taught {
        hash: snippet.hash.clone(),
        canonical: snippet.canonical.clone(),
        suggestion: suggestion.clone(),
        reason: reason.clone(),
    });
    if let Err(problem) = write_taught(root, &entries) {
        return Reply::failed(*problem);
    }
    let entry = pending(
        "found",
        Signal::Taught,
        suggestion,
        &snippet,
        Some(&reason),
        true,
    );
    if let Err(problem) = append_lines(root, PENDING, &[entry]) {
        return Reply::failed(*problem);
    }
    let screen = Screen::new()
        .with(Block::Status {
            outcome: Outcome::Success,
            text: format!("Recorded a missed {suggestion} at {path}:{line}"),
            rows: vec![
                ("snippet".to_string(), cut(&snippet.shown, 60)),
                ("reason".to_string(), reason.clone()),
            ],
        })
        .with(Block::hint(
            "jadpo suggest",
            "finds the same pattern elsewhere",
        ));
    let data = Json::object([
        ("path", Json::from(path.as_str())),
        ("line", Json::from(line as usize)),
        ("suggestion", Json::from(suggestion.as_str())),
        ("reason", Json::from(reason.as_str())),
        ("text", Json::from(snippet.text.as_str())),
        ("canonical", Json::from(snippet.canonical.as_str())),
        ("hash", Json::from(snippet.hash.as_str())),
        ("textHash", Json::from(snippet.text_hash.as_str())),
    ]);
    Reply::screen(screen, data)
}

/// `file` as the project names it, when it is one of its `.jadpo` files.
fn project_path(cwd: &Path, root: &Path, file: &str) -> Option<String> {
    let full = std::fs::canonicalize(cwd.join(file)).ok()?;
    let root = std::fs::canonicalize(root).ok()?;
    let relative = full.strip_prefix(&root).ok()?;
    let shown = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    (shown.ends_with(".jadpo") && full.is_file()).then_some(shown)
}

// --- the catalogue -------------------------------------------------------

/// `text` wrapped to `width` columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn catalogue() -> Reply {
    let entries = suggest::catalogue();
    let name_width = entries
        .iter()
        .map(|e| e.suggestion.chars().count())
        .max()
        .unwrap_or(0);
    let signal_width = entries
        .iter()
        .map(|e| e.signal.word().len())
        .max()
        .unwrap_or(0);
    let indent = name_width + 2 + signal_width + 2;
    let room = WIDTH.saturating_sub(2 + indent).max(20);
    let mut lines = Vec::new();
    for entry in &entries {
        let wrapped = wrap(&entry.looks_for, room);
        for (i, part) in wrapped.iter().enumerate() {
            if i == 0 {
                lines.push(format!(
                    "{:name_width$}  {:signal_width$}  {part}",
                    entry.suggestion,
                    entry.signal.word()
                ));
            } else {
                lines.push(format!("{:indent$}{part}", ""));
            }
        }
    }
    // The `function` and `published` entries stand for every standard
    // operation and every package, so they aren't counted as one.
    let named: BTreeSet<&str> = entries
        .iter()
        .filter(|e| !matches!(e.signal, Signal::Function | Signal::Published))
        .map(|e| e.suggestion.as_str())
        .collect();
    let screen = Screen::new()
        .with(Block::Section {
            heading: "Catalogue".to_string(),
            lines,
        })
        .with(Block::summary(
            Outcome::Success,
            count(entries.len(), "signal", "signals"),
            [Fact::plain(count(
                named.len(),
                "type or operation",
                "types and operations",
            ))],
        ));
    let data = Json::object([(
        "signals",
        Json::array(entries.iter().map(|entry| {
            Json::object([
                ("suggestion", Json::from(entry.suggestion.as_str())),
                ("signal", Json::from(entry.signal.word())),
                ("looksFor", Json::from(entry.looks_for.as_str())),
                (
                    "values",
                    Json::array(entry.values.iter().map(|v| Json::from(v.as_str()))),
                ),
            ])
        })),
    )]);
    Reply::screen(screen, data)
}
