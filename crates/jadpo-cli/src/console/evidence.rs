//! What else is kept (area 17, "The developer console"; chunk V1): the
//! app's log events and metrics, as `jadpo logs` and `jadpo metrics` read
//! them, and the traces `jadpo test --keep-failed` kept.

use std::path::Path;

use jadpo_std::email::escape_html as esc;
use serde_json::Value;

use super::{Kept, Page, SAYS, Shown, WARNS, WRONG, command, counted, row, time};

/// The most log events the page lists.
const LOGS: usize = 200;

pub(super) fn logs(root: &Path, kept: &Kept) -> Shown {
    let (logs, series) = crate::telemetry::everything(root);
    let lines: String = logs
        .iter()
        .rev()
        .take(LOGS)
        .map(|log| {
            let symbol = match log.level.as_str() {
                "error" | "fatal" => WRONG,
                "warn" => WARNS,
                _ => SAYS,
            };
            let at = jadpo_std::format_instant(i64::try_from(log.at_ms).unwrap_or_default());
            let request = log.request_id.as_deref().filter(|id| {
                kept.requests
                    .iter()
                    .any(|one| one["requestId"].as_str() == Some(id))
            });
            let mut more = vec![time(&at, true)];
            let fields = log.fields();
            if !fields.is_empty() {
                more.push(esc(&fields));
            }
            row(
                symbol,
                &esc(&log.event),
                &esc(&log.level),
                &more.join(" · "),
                request.map(|id| format!("/requests/{id}")).as_deref(),
            )
        })
        .collect();
    let logs_shown = if logs.is_empty() {
        "<p class=\"lead\">Your app hasn't logged anything yet.</p>".to_string()
    } else {
        format!("<ul class=\"rows\">{lines}</ul>")
    };
    let older = if logs.len() > LOGS {
        format!(
            "<p class=\"lead\">The newest {LOGS} of {} are here.</p>",
            logs.len()
        )
    } else {
        String::new()
    };
    let metrics = if series.is_empty() {
        "<p class=\"lead\">Nothing has been measured yet.</p>".to_string()
    } else {
        let lines: String = series
            .iter()
            .map(|one| {
                row(
                    SAYS,
                    &esc(&one.name),
                    &esc(&one.value()),
                    &format!(
                        "{} · {}",
                        esc(&one.by()),
                        counted(
                            usize::try_from(one.count).unwrap_or(usize::MAX),
                            "value",
                            "values"
                        )
                    ),
                    None,
                )
            })
            .collect();
        format!("<ul class=\"rows\">{lines}</ul>")
    };
    Shown::new(
        Page::Logs,
        format!(
            "<h1>Logs</h1>{logs_shown}{older}{}<h2>Metrics</h2>{metrics}{}",
            command("In a terminal:", "jadpo logs"),
            command("In a terminal:", "jadpo metrics"),
        ),
    )
}

/// A failed test whose trace is kept: the newest of each test's.
pub(super) struct Failed {
    id: String,
    name: String,
    location: String,
    at: std::time::SystemTime,
    /// How many of its traces are kept.
    kept: usize,
}

/// The failed tests whose traces are kept, the newest first.
pub(super) fn failed_tests(root: &Path) -> Vec<Failed> {
    let Ok(entries) = std::fs::read_dir(root.join(crate::trace::TESTS)) else {
        return Vec::new();
    };
    let mut all: Vec<Failed> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let id = entry
                .file_name()
                .to_str()?
                .strip_suffix(".json")?
                .to_string();
            let at = entry.metadata().ok()?.modified().ok()?;
            let text = std::fs::read_to_string(entry.path()).ok()?;
            let document: Value = serde_json::from_str(&text).ok()?;
            Some(Failed {
                id,
                name: document["test"]["name"].as_str()?.to_string(),
                location: document["test"]["location"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                at,
                kept: 1,
            })
        })
        .collect();
    all.sort_by_key(|one| std::cmp::Reverse(one.at));
    let mut out: Vec<Failed> = Vec::new();
    for one in all {
        let file = |location: &str| location.split(':').next().unwrap_or_default().to_string();
        match out
            .iter_mut()
            .find(|seen| seen.name == one.name && file(&seen.location) == file(&one.location))
        {
            Some(seen) => seen.kept += 1,
            None => out.push(one),
        }
    }
    out
}

pub(super) fn tests(kept: &Kept) -> Shown {
    let keep = "jadpo test --keep-failed";
    if kept.tests.is_empty() {
        return Shown::new(
            Page::Tests,
            format!(
                "<h1>No failed tests kept</h1><p class=\"lead\">Run your tests with <code>--keep-failed</code>, and what each failed one did is kept here.</p>{}",
                command("In a terminal:", keep)
            ),
        );
    }
    let lines: String = kept
        .tests
        .iter()
        .map(|one| {
            let at = one
                .at
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|since| i64::try_from(since.as_millis()).ok())
                .unwrap_or_default();
            let mut more = format!(
                "{} · {}",
                time(&jadpo_std::format_instant(at), true),
                esc(&one.location)
            );
            if one.kept > 1 {
                more.push_str(&format!(" · the newest of {}", one.kept));
            }
            row(
                WRONG,
                &esc(&one.name),
                "",
                &more,
                Some(&format!("/tests/{}", one.id)),
            )
        })
        .collect();
    Shown::new(
        Page::Tests,
        format!(
            "<h1>Failed tests</h1><p class=\"lead\">Each as it last failed, when you ran <code>{keep}</code>. One you have fixed since stays until newer ones replace it.</p><ul class=\"rows\">{lines}</ul>{}",
            command("Run them again:", keep)
        ),
    )
}
