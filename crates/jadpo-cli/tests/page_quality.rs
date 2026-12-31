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

/// Remembers `body`, what `path` answered, if it is a page.
pub(crate) fn drawn(path: &str, body: &str) {
    if !body.starts_with("<!doctype html>") {
        return;
    }
    DRAWN.with_borrow_mut(|held| {
        if held.values().any(|other| other == body) {
            return;
        }
        let path: String = path
            .split('?')
            .next()
            .unwrap_or_default()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        held.insert(format!("{:03}{path}.html", held.len()), body.to_string());
    });
}

/// Holds every page this test has drawn to what is asked of them all.
pub(crate) fn hold() {
    let pages = DRAWN.take();
    assert!(!pages.is_empty(), "this test has drawn no page");
    let (good, said) = checked(&pages);
    assert!(good, "{said}");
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
            text.contains("page_quality::hold()"),
            "{name} never calls `page_quality::hold()`"
        );
    }
}
