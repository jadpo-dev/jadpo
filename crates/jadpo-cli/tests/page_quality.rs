//! Every page a test draws is held to being quick to load and usable by
//! everyone (area 22, "Made for everyone"; chunk PG19). The tests
//! that draw pages end with [`hold`], which opens what they drew in a
//! browser (`page_quality/check.mjs`): nothing it finds depends on how fast
//! the machine is.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use crate::http::tempdir;

thread_local! {
    /// What this test has drawn, each page once, by its address and order.
    static DRAWN: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// What an app sends to be told a page as data.
pub(crate) const AS_DATA: (&str, &str) = (
    "accept",
    "application/vnd.jadpo.page+json; version=1; platform=ios",
);

/// The same for what a `GET` of `path` answered, which `again` asks again:
/// the app that asks for the page as data is told what a browser is.
pub(crate) fn drawn_and_told(path: &str, body: &str, again: impl FnOnce() -> String) {
    let Some(name) = remembered(path, body) else {
        return;
    };
    // Signing in is a page of Jadpo's own, which an app opens as it is.
    if body.contains("<body class=\"page-sign-in\">") {
        return;
    }
    let data = again();
    assert!(data.starts_with('{'), "{path} isn't told as data: {data}");
    let name = name.replace(".html", ".json");
    DRAWN.with_borrow_mut(|held| held.insert(name, data));
}

/// Remembers what `request` was answered with, `body`, and what an app that
/// asks for it through `ask` is told.
pub(crate) fn answered(
    mut request: jadpo_runtime::http::Request,
    body: &[u8],
    ask: impl Fn(&jadpo_runtime::http::Request) -> jadpo_runtime::http::Response,
) {
    let body = String::from_utf8_lossy(body);
    let path = request.path.clone();
    if request.method != "GET" || request.header("accept").is_some() {
        return drawn(&path, &body);
    }
    drawn_and_told(&path, &body, || {
        let (name, value) = AS_DATA;
        request.headers.push((name.into(), value.into()));
        String::from_utf8_lossy(&ask(&request).body).into_owned()
    });
}

/// Remembers `body`, what `path` answered, if it is a page.
pub(crate) fn drawn(path: &str, body: &str) {
    remembered(path, body);
}

/// What it is remembered as, when it is a page that wasn't already.
fn remembered(path: &str, body: &str) -> Option<String> {
    if !body.starts_with("<!doctype html>") {
        return None;
    }
    DRAWN.with_borrow_mut(|held| {
        if held.values().any(|other| other == body) {
            return None;
        }
        let path: String = path
            .split('?')
            .next()
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let name = format!("{:03}{path}.html", held.len());
        held.insert(name.clone(), body.to_string());
        Some(name)
    })
}

/// Holds every page this test has drawn to what is asked of them all.
pub(crate) fn hold() {
    let pages = DRAWN.take();
    assert!(!pages.is_empty(), "this test has drawn no page");
    let (good, said) = checked(&pages);
    assert!(good, "{said}");
}

/// The same for a test whose pages differ on an app's platform, so that an
/// app isn't told what a browser is.
pub(crate) fn hold_the_web() {
    DRAWN.with_borrow_mut(|held| held.retain(|name, _| name.ends_with(".html")));
    hold();
}

/// Whether nothing is wrong with `pages`, and what is said of them.
fn checked(pages: &BTreeMap<String, String>) -> (bool, String) {
    let dir = tempdir::Dir::new("pages");
    for (name, html) in pages {
        std::fs::write(dir.path().join(name), html).expect("write a page");
    }
    let check = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/page_quality/check.mjs");
    let ran = Command::new("node")
        .arg(check)
        .arg(dir.path())
        .output()
        .expect("node runs");
    let said = [ran.stdout, ran.stderr].map(|said| String::from_utf8_lossy(&said).into_owned());
    (ran.status.success(), said.concat())
}

/// A page with one of each kind of thing wrong: were the check to look at
/// nothing, every other test here would pass.
#[test]
fn what_is_wrong_with_a_page_is_found() {
    let wrong = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Kiln</title>
<script src="https://elsewhere.example/a.js"></script>
<style>body{background:#fff;color:#000}.pale{color:#ccc}.broad{width:500px}</style></head>
<body><main><h1>Kiln</h1><p class="pale">Pale</p><p class="broad">Broad</p>
<img class="photo" src="/a.png"><input name="glaze"><details><summary>More</summary><p class="pale">Folded</p></details>
<dialog aria-label="Ask"><button></button></dialog></main></body></html>
"#;
    let (good, said) = checked(&BTreeMap::from([("kiln.html".into(), wrong.into())]));
    assert!(!good, "{said}");
    for told in [
        "a script the page waits for",
        "loaded from another site",
        "no room kept for it",
        "it is 508 wide on a screen of 390",
        "color-contrast:",
        "color-contrast, unfolded:",
        "image-alt:",
        "label:",
        "button-name, in its dialog:",
    ] {
        assert!(said.contains(told), "{told}: {said}");
    }
    // What an app is told of it says less in one place and more in another.
    let told =
        r#"{"title":"Kiln","parts":[{"kind":"say","says":"Pale"},{"kind":"say","says":"Hidden"}]}"#;
    let (_, said) = checked(&BTreeMap::from([
        (
            "kiln.html".into(),
            wrong.replace("Folded", "<a href=\"/a\">Folded</a>"),
        ),
        ("kiln.json".into(), told.into()),
    ]));
    for told in [
        "an app isn't told the words: Broad",
        "an app isn't told of the link: <a href=\"/a\"",
        "an app isn't told of the answer: <input name=\"glaze\"",
        "a browser isn't told the says: Hidden",
    ] {
        assert!(said.contains(told), "{told}: {said}");
    }
    assert!(!said.contains("told the words: Pale"), "{said}");
    let noise: String = (0..40_000_u32)
        .map(|n| format!("{:x}", n.wrapping_mul(2_654_435_761)))
        .collect();
    let heavy = wrong.replace("Broad", &noise);
    let (_, said) = checked(&BTreeMap::from([("kiln.html".into(), heavy)]));
    assert!(said.contains("bytes compressed, over"), "{said}");
}

/// Each file of tests that draw pages holds them to this.
#[test]
fn every_test_that_draws_pages_holds_them_to_this() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for file in std::fs::read_dir(tests).expect("the tests").flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        // Its app is drawn by the tests of the hosts that serve it.
        if !name.starts_with("drawn_") || name == "drawn_sign_in.rs" {
            continue;
        }
        let text = std::fs::read_to_string(file.path()).expect("a test");
        assert!(
            ["hold()", "hold_the_web()"]
                .iter()
                .any(|held| text.contains(&format!("page_quality::{held}"))),
            "{name} never calls `page_quality::hold()`"
        );
    }
}
