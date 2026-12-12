//! `jadpo client ts <folder | address> [--api <name>] --out <folder>`
//! (area 7, "A TypeScript client"; area 14, "`jadpo client`"): a
//! TypeScript client for one API of a Jadpo app, read from its OpenAPI
//! document as `jadpo package add` reads it, written into a folder the
//! frontend commits.
//!
//! The screen, designed from the CLI design language: one status line
//! saying what was written where, with where it came from, its contract
//! and what it holds on the grid, then the footer. `--json` gives the
//! files, the contract and the counts.
//!
//! `jadpo check` in the API's app finds every client in the same
//! repository made from its folder ([`in_repository`]): one whose files
//! aren't the ones written is `client.edited`, and one the API has moved
//! on from is an alert naming the command that writes it again.

mod emit;

use std::path::{Path, PathBuf};

use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};
use serde_json::Value;

use crate::package_app::{self, Asked};
use crate::run::{Call, Reply};

pub(crate) use emit::MANIFEST;

fn arguments(message: String, reason: &str, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_CLIENT_ARGUMENTS, message)
        .reason(reason)
        .next(next)
}

/// `jadpo client`.
pub fn client(call: &Call) -> Reply {
    let Some(language) = call.arguments.first() else {
        return Reply::failed(arguments(
            "`jadpo client` needs a language and an app".to_string(),
            "It writes a client of one app's API in a language: `jadpo client ts <folder | address> --out <folder>`.",
            "Run `jadpo client ts <folder | address> --out <folder>`".to_string(),
        ));
    };
    if language != "ts" {
        return Reply::failed(arguments(
            format!("`{language}` isn't a language `jadpo client` writes"),
            "It writes `ts`: TypeScript, as plain JavaScript with its declarations, which every JavaScript runtime and bundler reads.",
            "Run `jadpo client ts <folder | address> --out <folder>`".to_string(),
        ));
    }
    let Some(written) = call.arguments.get(1) else {
        return Reply::failed(arguments(
            "`jadpo client ts` needs the app to read".to_string(),
            "A client is made from one Jadpo app's API: the app's folder, or the address its API is served at.",
            "Run `jadpo client ts <folder | address> --out <folder>`".to_string(),
        ));
    };
    if let Some(extra) = call.arguments.get(2) {
        return Reply::failed(arguments(
            format!("`jadpo client ts` reads one app's API, not `{extra}` as well"),
            "Each client is one API's, in a folder of its own.",
            "Run `jadpo client ts` once for each API".to_string(),
        ));
    }
    let Some(out) = call.value("--out") else {
        return Reply::failed(arguments(
            "`jadpo client ts` needs `--out`".to_string(),
            "The client is written into the folder `--out` names, inside the frontend that commits it.",
            format!("Run `jadpo client ts {written} --out <folder>`"),
        ));
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let folder = cwd.join(out);
    if let Err(reply) = writable(&folder, out) {
        return reply;
    }
    let asked = Asked::Client(out);
    // The document, and the wording beside it from a folder.
    let read = if package_app::is_address(written) {
        package_app::served_document(call, written, &asked)
            .and_then(|bytes| package_app::read_document(&bytes, written, &asked))
            .map(|document| (document, Vec::new(), None))
    } else {
        let app = cwd.join(written);
        if !app.join(jadpo_db::PROJECT_FILE).is_file() {
            return Reply::failed(arguments(
                format!("`{written}` isn't a Jadpo app's folder"),
                "A client is made from the API of the app in a folder holding `app.jadpo`, or from the address its API is served at.",
                "Give the app's folder, or its API's address".to_string(),
            ));
        }
        package_app::folder_api(&app, written, call.value("--api"), &asked).and_then(|found| {
            serde_json::from_str(&found.document.to_document())
                .map(|document| (document, found.wording, Some((app, found.api))))
                .map_err(|_| Reply::failed(arguments(
                    format!("`{written}`'s document can't be read"),
                    "Its OpenAPI document isn't JSON, which is Jadpo's own fault.",
                    "Report it, with the app".to_string(),
                )))
        })
    };
    let (document, wording, app) = match read {
        Ok(read) => read,
        Err(reply) => return reply,
    };
    if let Err(error) = std::fs::create_dir_all(&folder) {
        return write_failed(out, &error);
    }
    let here = std::fs::canonicalize(&folder).unwrap_or(folder.clone());
    let (from, api) = match &app {
        Some((app, api)) => {
            let app = std::fs::canonicalize(app).unwrap_or(app.clone());
            (crate::app_changes::relative_to(&here, &app), Some(api.as_str()))
        }
        None => (written.to_string(), None),
    };
    let files = emit::files(
        &document,
        &wording,
        &emit::Source {
            from: &from,
            api,
        },
    );
    let before = manifest_files(&folder);
    for (path, text) in &files {
        let target = folder.join(path);
        if let Some(parent) = target.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            return write_failed(out, &error);
        }
        if let Err(error) = std::fs::write(&target, text) {
            return write_failed(out, &error);
        }
    }
    // What an earlier run wrote and this one doesn't: a locale dropped.
    for old in before {
        if !files.iter().any(|(path, _)| *path == old) {
            let _ = std::fs::remove_file(folder.join(&old));
        }
    }
    screen(out, &from, api, &document, &files)
}

/// Refuses an `--out` that is a file, or a folder holding files no client
/// wrote.
fn writable(folder: &Path, out: &str) -> Result<(), Reply> {
    if folder.is_file() {
        return Err(Reply::failed(arguments(
            format!("`{out}` is a file"),
            "`--out` names the folder the client's files are written into.",
            "Give a folder, new or holding a client written before".to_string(),
        )));
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let holds = entries
        .filter_map(Result::ok)
        .any(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
    if holds && !folder.join(MANIFEST).is_file() {
        return Err(Reply::failed(arguments(
            format!("`{out}` holds files no client wrote"),
            "Writing a client replaces what its folder holds, so it goes only in a new folder or in one a client was written into before, which has `jadpo-client.json`.",
            format!("Give `--out` a folder of its own, such as `{}`", Path::new(out).join("api").display()),
        )));
    }
    Ok(())
}

fn write_failed(out: &str, error: &std::io::Error) -> Reply {
    Reply::failed(
        Diagnostic::new(
            &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
            format!("The client couldn't be written to `{out}`"),
        )
        .reason(format!("Writing it failed: {error}."))
        .next("Check the folder can be written, then run the command again"),
    )
}

/// The files the manifest in `folder` lists, when it has one.
fn manifest_files(folder: &Path) -> Vec<String> {
    let Some(manifest) = manifest(folder) else {
        return Vec::new();
    };
    manifest
        .get("files")
        .and_then(Value::as_object)
        .map(|files| files.keys().cloned().collect())
        .unwrap_or_default()
}

fn manifest(folder: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join(MANIFEST)).ok()?;
    serde_json::from_str(&text).ok()
}

fn screen(
    out: &str,
    from: &str,
    api: Option<&str>,
    document: &Value,
    files: &[(String, String)],
) -> Reply {
    let contract = document
        .pointer("/info/version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let routes = count_routes(files);
    let mut rows = vec![("from".to_string(), from.to_string())];
    if let Some(api) = api {
        rows.push(("api".to_string(), api.to_string()));
    }
    rows.push(("contract".to_string(), contract.clone()));
    let locales: Vec<String> = files
        .iter()
        .filter_map(|(path, _)| path.strip_prefix("failures/")?.strip_suffix(".json"))
        .map(str::to_string)
        .collect();
    if !locales.is_empty() {
        rows.push(("wording".to_string(), locales.join(", ")));
    }
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: format!("Wrote the TypeScript client to {out}"),
        rows,
    });
    screen.push(Block::summary(
        Outcome::Success,
        "client written",
        vec![
            Fact::plain(plural(routes, "route", "routes")),
            Fact::plain(plural(files.len(), "file", "files")),
        ],
    ));
    let data = Json::object([
        ("language", Json::from("ts")),
        ("out", Json::from(out)),
        ("source", Json::from(from)),
        ("api", api.map_or(Json::Null, Json::from)),
        ("contract", Json::from(contract.as_str())),
        ("routes", Json::from(routes as i64)),
        (
            "files",
            Json::array(files.iter().map(|(path, _)| Json::from(path.as_str()))),
        ),
        ("wording", Json::array(locales.iter().map(|l| Json::from(l.as_str())))),
    ]);
    Reply::screen(screen, data)
}

/// How many routes the client's `index.js` calls.
fn count_routes(files: &[(String, String)]) -> usize {
    files
        .iter()
        .find(|(path, _)| path == "index.js")
        .map_or(0, |(_, text)| text.matches(": runtime.call(").count())
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// A client in the repository that its API has moved on from.
pub(crate) struct Stale {
    /// Its folder, from the app's root.
    pub(crate) folder: String,
    pub(crate) api: String,
    /// The command that writes it again, run in the app's root.
    pub(crate) command: String,
}

/// What `jadpo check` says of every client in the repository made from
/// the app `loaded` holds: each file of one changed by hand or missing, as
/// `client.edited`, and, when the app checks cleanly, each one whose API
/// has changed since it was written.
pub(crate) fn in_repository(
    loaded: &jadpo_db::Loaded,
    clean: bool,
) -> (Vec<Diagnostic>, Vec<Stale>) {
    let mut edited = Vec::new();
    let mut stale = Vec::new();
    let Some(top) = crate::app_changes::repository(&loaded.root) else {
        return (edited, stale);
    };
    let here = std::fs::canonicalize(&loaded.root).unwrap_or(loaded.root.clone());
    let mut documents: Option<Vec<(String, jadpo_graph::json::Value)>> = None;
    for path in crate::app_changes::files_named(&top, MANIFEST) {
        let Some(folder) = path.parent() else {
            continue;
        };
        let folder = std::fs::canonicalize(folder).unwrap_or(folder.to_path_buf());
        let Some(said) = manifest(&folder) else {
            continue;
        };
        let (Some(from), Some(api)) = (
            said.get("source").and_then(Value::as_str),
            said.get("api").and_then(Value::as_str),
        ) else {
            continue;
        };
        if package_app::is_address(from)
            || std::fs::canonicalize(folder.join(from)).ok().as_ref() != Some(&here)
        {
            continue;
        }
        let shown = crate::app_changes::relative_to(&here, &folder);
        let recorded: Vec<(String, String)> = said
            .get("files")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(path, digest)| Some((path.clone(), digest.as_str()?.to_string())))
            .collect();
        let mut intact = true;
        for (file, digest) in &recorded {
            let now = std::fs::read_to_string(folder.join(file)).ok();
            if now.as_deref().map(emit::digest).as_deref() != Some(digest.as_str()) {
                intact = false;
                edited.push(edited_file(&shown, file, api, now.is_none()));
            }
        }
        if !intact || !clean {
            continue;
        }
        let documents = documents.get_or_insert_with(|| {
            package_app::documents(&loaded.db, loaded.project)
        });
        let Some((_, document)) = documents.iter().find(|(name, _)| name == api) else {
            continue;
        };
        let Ok(document) = serde_json::from_str::<Value>(&document.to_document()) else {
            continue;
        };
        let wording: Vec<(String, Value)> = crate::failure_text::documents(&loaded.db, loaded.project)
            .into_iter()
            .filter_map(|(name, words)| {
                let locale = name.strip_prefix(&format!("{api}.failures."))?.to_string();
                Some((locale, serde_json::from_str(&words.to_document()).ok()?))
            })
            .collect();
        let now = emit::files(&document, &wording, &emit::Source { from, api: Some(api) });
        let same = now.len() == recorded.len() + 1
            && now.iter().filter(|(path, _)| path != MANIFEST).all(|(path, text)| {
                recorded
                    .iter()
                    .any(|(file, digest)| file == path && *digest == emit::digest(text))
            });
        if !same {
            stale.push(Stale {
                folder: shown.clone(),
                api: api.to_string(),
                command: format!("jadpo client ts . --api {api} --out {shown}"),
            });
        }
    }
    (edited, stale)
}

fn edited_file(folder: &str, file: &str, api: &str, missing: bool) -> Diagnostic {
    let path = format!("{folder}/{file}");
    let message = if missing {
        format!("`{path}` is missing")
    } else {
        format!("`{path}` was edited by hand")
    };
    Diagnostic::new(&rule::CLIENT_EDITED, message)
        .at(
            Span::new(path.as_str(), 0, 0),
            if missing { "missing" } else { "not what Jadpo wrote" },
        )
        .reason(format!(
            "`jadpo client ts` writes this client from the API, and `{folder}/{MANIFEST}` records each file's digest, so a change to it always means the API changed; an edit would be lost the next time it is written."
        ))
        .next(format!(
            "Run `jadpo client ts . --api {api} --out {folder}`, which writes it again; make the change in the API or in code beside the client"
        ))
}
