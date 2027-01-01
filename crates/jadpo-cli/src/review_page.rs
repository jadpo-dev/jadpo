//! The review web view (area 17, "The web view"; chunk U1): the page
//! `jadpo approval` writes beside its report, `build/review/approval.html`.
//!
//! One file a browser opens from disk, with nothing to fetch. Its style and
//! script are inline, each pinned by its SHA-256 in the page's content
//! security policy, so nothing else runs in it, and Trusted Types are
//! required, so its script can't turn text into markup. The report's JSON
//! is carried in a data block with every `<`, `>` and `&` in it escaped,
//! so nothing written in the change can end the block, and beside it the
//! source of every file the report names, as it is now and at the base,
//! and the report's other parts in order with the terminal's counts and
//! its words for production's traffic and the queries added. The
//! script (`review_page/page.js`) draws the page from that data with the
//! DOM's text nodes alone; what its copy button may copy is
//! `review_page/request.js`, and how its flow chart lays its lines, in the
//! gutters between its columns so none passes over a declaration, is
//! `review_page/route.js`; their own tests run both.
//!
//! A source with errors writes no report (area 17), so the page then says
//! so and lists the errors, and the Markdown and JSON an earlier run wrote
//! are removed: no report outlives the source it was worked out from.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use jadpo_check::approval::{self, Report, Section};
use jadpo_diag::Diagnostic;
use jadpo_graph::json::Value;
use sha2::{Digest, Sha256};

/// Where the page is written, from the project's root.
pub(crate) const PAGE: &str = "build/review/approval.html";

const STYLE: &str = include_str!("review_page/page.css");
const REQUEST: &str = include_str!("review_page/request.js");
const ROUTE: &str = include_str!("review_page/route.js");
const SCRIPT: &str = include_str!("review_page/page.js");

/// The data block's opening tag; its type keeps a browser from running it.
const DATA_OPEN: &str = r#"<script type="application/json" id="review-data">"#;

/// The most bytes of source the page carries for one file and in all; a
/// file past either is listed in `omitted`, and the page says to open it
/// in an editor.
const MOST_FILE: usize = 512 * 1024;
const MOST_SOURCE: usize = 8 * 1024 * 1024;

/// The page for `data`: the report's, from [`report_data`], or a source
/// with errors', from [`blocked_data`].
pub(crate) fn page(data: &Value) -> String {
    let script = format!("{REQUEST}\n{ROUTE}\n{SCRIPT}");
    let policy = format!(
        "default-src 'none'; script-src {}; style-src {}; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'; trusted-types 'none'",
        pin(&script),
        pin(STYLE)
    );
    format!(
        "<!doctype html>\n<html lang=\"en-GB\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{policy}\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<meta name=\"color-scheme\" content=\"light dark\">\n<title>{title}</title>\n<style>{STYLE}</style>\n</head>\n<body>\n<a class=\"skip\" href=\"#walk\">Skip to the change</a>\n<noscript><p class=\"noscript\">This page draws the report with JavaScript, which is off here. The same report is <code>approval.md</code>, beside this file.</p></noscript>\n<div id=\"app\"></div>\n{DATA_OPEN}{data}</script>\n<script>{script}</script>\n</body>\n</html>\n",
        title = title(data),
        data = data_text(data),
    )
}

/// A page a release wrote, drawn again by this `jadpo` with what
/// `jadpo review` says `about` the pull request, and the data it carries
/// (area 17, "Reviewing a pull request"; chunk U2): the report is the
/// release's own, and only a page that knows `pull_request` can show what
/// the pull request changes of that release. `None` for a page whose data
/// isn't in the form this one reads.
pub(crate) fn reviewing(written: &str, about: &Value) -> Option<(String, Value)> {
    // Everything before the data is the page's own, so nothing the change
    // wrote can stand in front of it, and the data holds no `<`.
    let (_, rest) = written.split_once(DATA_OPEN)?;
    let (text, _) = rest.split_once("</script>")?;
    let mut data = jadpo_graph::json::parse(text).ok()?;
    if data.get("schema") != Some(&Value::Int(1)) {
        return None;
    }
    data.set("pull_request", about.clone());
    Some((page(&data), data))
}

/// `text` pinned for the policy: `'sha256-<base64>'`.
fn pin(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    format!("'sha256-{}'", jadpo_value::encoding::to_base64(&digest))
}

/// The data as one line of JSON that no text in it can end: `<`, `>` and
/// `&` are written as escapes, and so are the line and paragraph
/// separators, which only appear inside strings.
fn data_text(data: &Value) -> String {
    let mut out = String::new();
    for c in data.to_text().chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out
}

/// The browser tab's title, said from counts alone.
fn title(data: &Value) -> String {
    let Some(report) = data.get("report") else {
        return "Approval not written".to_string();
    };
    let count = |key: &str| {
        report
            .get(key)
            .and_then(Value::as_array)
            .map_or(0, <[Value]>::len)
    };
    if report
        .get("before")
        .and_then(|before| before.get("not_judged_because"))
        .is_some()
    {
        return match count("notice_list") {
            0 => "Approval: nothing to compare with".to_string(),
            1 => "Approval: 1 decision about the app as it stands".to_string(),
            n => format!("Approval: {n} decisions about the app as it stands"),
        };
    }
    match count("decisions") {
        0 => "Approval: no decision needs a person".to_string(),
        1 => "Approval: 1 decision needs a person".to_string(),
        n => format!("Approval: {n} decisions need a person"),
    }
}

/// The page's data for `report`, whose JSON is `json`: the report itself,
/// its other parts in order, and the source of each file it names, read
/// from the project at `root` and from its base commit.
pub(crate) fn report_data(root: &Path, report: &Report, json: &Value) -> Value {
    let mut data = Value::object();
    data.set("schema", 1i64);
    data.set("report", json.clone());
    data.set(
        "sections",
        report.other.iter().map(section).collect::<Vec<_>>(),
    );
    // What production uses and the queries the change adds, in the
    // terminal's own words.
    let mut said = Value::object();
    if let Some(traffic) = &report.traffic {
        said.set("traffic", traffic.said().as_str());
    }
    said.set_some(
        "queries",
        approval::evidence::queries_said(&report.queries).as_deref(),
    );
    data.set("said", said);
    let files = files_named(json);
    let before = if report.base.commit.is_empty() {
        BTreeMap::new()
    } else {
        crate::before::texts_at(root, &report.base.commit, &files)
    };
    let mut sources = Value::object();
    let mut omitted = Vec::new();
    let mut total = 0;
    for file in &files {
        // A picture has no lines to show a change on.
        if jadpo_db::is_picture(file) {
            omitted.push(Value::from(file.as_str()));
            continue;
        }
        let now = std::fs::read_to_string(root.join(file)).ok();
        let was = before
            .get(file)
            .filter(|was| now.as_deref() != Some(was.as_str()));
        if now.is_none() && was.is_none() {
            continue;
        }
        let size = now.as_ref().map_or(0, String::len) + was.map_or(0, String::len);
        if size > MOST_FILE || total + size > MOST_SOURCE {
            omitted.push(Value::from(file.as_str()));
            continue;
        }
        total += size;
        let mut entry = Value::object();
        entry.set_some("now", now.as_deref());
        entry.set_some("before", was.map(String::as_str));
        sources.set(file, entry);
    }
    data.set("sources", sources);
    data.set_some("omitted", omitted);
    data
}

/// One of the report's other parts, as the page lists it.
fn section(section: &Section) -> Value {
    let mut entry = Value::object();
    entry.set("key", section.key);
    entry.set("label", section.label());
    entry.set("title", section.title);
    entry.set_some("note", section.note.as_deref());
    entry.set_some("counts", section.counts());
    entry
}

/// Every project file the report names, in order: each `file` and
/// `record`, and each record new since the base. Only paths inside the
/// project are kept, `build/` aside.
fn files_named(json: &Value) -> Vec<String> {
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(entries) => {
                for (key, value) in entries {
                    match (key.as_str(), value) {
                        ("file" | "record", Value::Str(file)) => out.push(file.clone()),
                        ("not_judged", Value::Array(files)) => {
                            out.extend(files.iter().filter_map(Value::as_str).map(str::to_string));
                        }
                        _ => walk(value, out),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(json, &mut out);
    out.retain(|file| {
        let path = Path::new(file);
        !file.starts_with("build/")
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    });
    out.sort();
    out.dedup();
    out
}

/// The page's data for a source with errors: each error's rule, message
/// and place, its line counted in `sources`.
pub(crate) fn blocked_data(problems: &[Diagnostic], sources: &BTreeMap<String, String>) -> Value {
    let errors: Vec<Value> = problems
        .iter()
        .map(|problem| {
            let mut entry = Value::object();
            entry.set("rule", problem.rule.id);
            entry.set("message", problem.message.as_str());
            if let Some(label) = &problem.primary {
                entry.set("file", label.span.path.as_str());
                if let Some(text) = sources.get(&label.span.path) {
                    let start = (label.span.start as usize).min(text.len());
                    let line = text.as_bytes()[..start]
                        .iter()
                        .filter(|b| **b == b'\n')
                        .count()
                        + 1;
                    entry.set("line", line);
                }
            }
            entry
        })
        .collect();
    let mut blocked = Value::object();
    blocked.set("errors", errors);
    let mut data = Value::object();
    data.set("schema", 1i64);
    data.set("blocked", blocked);
    data
}

/// Writes the page saying why there is no report, and removes the report
/// an earlier run wrote. The errors are the reply either way, so a page
/// that can't be written is left unsaid.
pub(crate) fn write_blocked(
    root: &Path,
    problems: &[Diagnostic],
    sources: &BTreeMap<String, String>,
) {
    for stale in [approval::MARKDOWN, approval::JSON] {
        let _ = std::fs::remove_file(root.join(stale));
    }
    let _ = crate::derived::put(root, PAGE, &page(&blocked_data(problems, sources)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_the_data_can_end_its_block() {
        let mut data = Value::object();
        data.set(
            "said",
            "</script><script>alert(1)</script> <!-- & \u{2028}\u{2029}",
        );
        let text = data_text(&data);
        assert!(
            !text.contains(['<', '>', '&', '\u{2028}', '\u{2029}']),
            "{text}"
        );
        let back = jadpo_graph::json::parse(&text).expect("JSON");
        assert_eq!(back, data);
    }

    #[test]
    fn only_files_inside_the_project_are_named() {
        let json = jadpo_graph::json::parse(
            r#"{"a": {"file": "domains/x.jadpo"}, "b": [{"record": "access.jadpo_record"}, {"file": "../etc/passwd"}, {"file": "/etc/passwd"}, {"file": "build/manifest.json"}], "before": {"not_judged": ["api/main.jadpo_record"]}}"#,
        )
        .expect("JSON");
        assert_eq!(
            files_named(&json),
            [
                "access.jadpo_record",
                "api/main.jadpo_record",
                "domains/x.jadpo"
            ]
        );
    }

    #[test]
    fn the_title_is_said_from_counts() {
        let report = |text: &str| {
            let mut data = Value::object();
            data.set("report", jadpo_graph::json::parse(text).expect("JSON"));
            title(&data)
        };
        assert_eq!(
            report(r#"{"before": {}, "decisions": [1, 2]}"#),
            "Approval: 2 decisions need a person"
        );
        assert_eq!(
            report(r#"{"before": {}, "decisions": []}"#),
            "Approval: no decision needs a person"
        );
        assert_eq!(
            report(r#"{"before": {"not_judged_because": "no commit yet"}, "notice_list": [1]}"#),
            "Approval: 1 decision about the app as it stands"
        );
        assert_eq!(title(&Value::object()), "Approval not written");
    }
}
