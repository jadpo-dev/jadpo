//! `jadpo pages android` (area 22, "An app for Android"; chunk PG24): what it
//! writes, and that it is the application's own. Android's tools aren't
//! needed, so nothing is built here: `.github/workflows/android.yml` does
//! that.

use std::path::{Path, PathBuf};

use jadpo_cli::Output;

use crate::http::tempdir;
use crate::support::cli::Jadpo;

const APP: &str = "application {\n    display_name: \"Tom & Jo's \\\"Leaf\\\"\"\n    theme: {\n        brand: \"#7a1f5c\"\n    }\n    phone_apps: {\n        android: {\n            application_id: \"com.leaf.shop\"\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb, Locale.fr_fr]\n}\n";

const FILES: &[(&str, &str)] = &[
    (
        "translations/fr_fr.jadpo",
        "translations {\n    jadpo: {\n        app_back: \"Retour\"\n        app_waiting: \"En attente de connexion.\"\n        app_not_sent: \"Rien n\u{2019}a \u{e9}t\u{e9} envoy\u{e9}.\"\n        app_choose_file: \"Choisir un fichier\"\n        app_close: \"Fermer\"\n        app_fewer: \"Un de moins\"\n        app_loading: \"Chargement\"\n        app_menu: \"Menu\"\n        app_more: \"Un de plus\"\n        app_offline: \"Vous \u{ea}tes hors ligne.\"\n        app_on_map: \"Voir sur la carte\"\n        app_open_browser: \"Ouvrir dans le navigateur\"\n        app_too_old: \"Mettez l\u{2019}application \u{e0} jour.\"\n        app_try_again: \"R\u{e9}essayer\"\n        app_unavailable: \"Indisponible pour le moment.\"\n        page_open_app: \"Ouvrir dans l\u{2019}application\"\n    }\n}\n",
    ),
    (
        "domains/shop/pages/when_we_open.jadpo",
        "/// When the shop is open.\npage WhenWeOpen {\n    path: /hours\n    sections: [weekdays]\n}\n",
    ),
    (
        "domains/shop/translations/en_gb.jadpo",
        "translations {\n    when_we_open: \"Opening hours\" {\n        sections: {\n            weekdays: \"Monday to Friday\" {\n                say: \"9am to 5pm.\"\n            }\n        }\n    }\n}\n",
    ),
    (
        "domains/shop/translations/fr_fr.jadpo",
        "translations {\n    when_we_open: \"Horaires\" {\n        sections: {\n            weekdays: \"Du lundi au vendredi\" {\n                say: \"De 9 h \u{e0} 17 h.\"\n            }\n        }\n    }\n}\n",
    ),
];

fn said(output: &Output) -> String {
    format!("{}{}", output.stdout, output.stderr)
}

fn jadpo(root: &Path, args: &[&str]) -> Output {
    Jadpo::default().dated().run(root, args)
}

fn project(app: &str) -> (tempdir::Dir, PathBuf) {
    let dir = tempdir::Dir::new("pages-android");
    let root = dir.path().join("app");
    for (path, text) in FILES.iter().copied().chain([("app.jadpo", app)]) {
        crate::http::write(&root, path, text);
    }
    (dir, root)
}

fn held(root: &Path, path: &str) -> String {
    let path = root.join("build/android").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn the_project_is_the_apps_own() {
    let (_dir, root) = project(APP);
    let args = ["pages", "android", "--site", "https://leaf.example.com"];
    let done = jadpo(&root, &args);
    assert_eq!(done.code, 0, "{}", said(&done));

    let own = held(&root, "jadpo.properties");
    for line in [
        "application_id=com.leaf.shop\n",
        "site=https://leaf.example.com\n",
        // There is no page at `/`, so it opens on the only one there is.
        "start=/hours\n",
    ] {
        assert!(own.contains(line), "{line}: {own}");
    }
    let english = held(&root, "app/src/main/res/values/strings.xml");
    assert!(
        english.contains("\"Tom &amp; Jo's \\\"Leaf\\\"\""),
        "{english}"
    );
    assert_eq!(
        held(&root, "app/src/main/res/values-b+en+GB/strings.xml"),
        english
    );
    let french = held(&root, "app/src/main/res/values-b+fr+FR/strings.xml");
    assert!(french.contains("name=\"app_back\">\"Retour\""), "{french}");
    // Each word the Kotlin asks for is there in each language.
    for path in ["Parts.kt", "MainActivity.kt", "Questions.kt", "Buttons.kt"] {
        let kotlin = held(&root, &format!("app/src/main/kotlin/dev/jadpo/app/{path}"));
        for word in kotlin.split("(R.string.").skip(1) {
            let end = word.find(|letter: char| !letter.is_ascii_lowercase() && letter != '_');
            let named = format!("name=\"{}\"", &word[..end.unwrap_or(word.len())]);
            assert!(english.contains(&named), "{path}: {named}");
            assert!(french.contains(&named), "{path}: {named}");
        }
    }
    assert!(!held(&root, "app/src/main/res/values/colors.xml").contains("#0b7a63"));
    assert!(held(&root, "app/src/main/res/drawable/app_icon.xml").contains("no_picture"));
}

/// With what it is signed with, the links to its pages open in it (chunk
/// PG27). Without, the phone is told of none.
#[test]
fn its_own_links_open_in_it() {
    let (_dir, root) = project(APP);
    let args = ["pages", "android", "--site", "https://leaf.example.com"];
    let manifest = "app/src/main/AndroidManifest.xml";
    let done = jadpo(&root, &args);
    assert_eq!(done.code, 0, "{}", said(&done));
    assert!(held(&root, "jadpo.properties").contains("\nlinks=\n"));
    let without = held(&root, manifest);
    assert!(!without.contains("LinkActivity"), "{without}");
    assert!(!without.contains("links -->"), "{without}");

    let id = "application_id: \"com.leaf.shop\"\n";
    let signed = format!(
        "{id}            certificates: [\"{}\"]\n",
        ["a1"; 32].join(":")
    );
    crate::http::write(&root, "app.jadpo", &APP.replace(id, &signed));
    let done = jadpo(&root, &args);
    assert_eq!(done.code, 0, "{}", said(&done));
    assert!(held(&root, "jadpo.properties").contains("\nlinks=+/hours\n"));
    let with = held(&root, manifest);
    for line in [
        "android:name=\".LinkActivity\"",
        "<intent-filter android:autoVerify=\"true\">",
        "<data android:host=\"leaf.example.com\" />",
        "<data android:path=\"/hours\" />",
    ] {
        assert!(with.contains(line), "{line}: {with}");
    }
}

#[test]
fn a_second_run_changes_only_what_is_new() {
    let (_dir, root) = project(APP);
    let told = |done: &Output| -> serde_json::Value {
        assert_eq!(done.code, 0, "{}", said(done));
        serde_json::from_str(&done.stdout).expect("JSON")
    };
    let first = told(&jadpo(&root, &["pages", "android", "--json"]));
    assert_eq!(first["data"]["site"], "http://localhost:3000", "{first}");
    let second = told(&jadpo(&root, &["pages", "android", "--json"]));
    assert_eq!(second["data"]["changed"], 0, "{second}");
    crate::http::write(&root, "app.jadpo", &APP.replace("leaf.shop", "leaf.tea"));
    let third = told(&jadpo(&root, &["pages", "android", "--json"]));
    assert_eq!(third["data"]["changed"], 1, "{third}");
}

#[test]
fn what_cant_be_made_is_refused() {
    let (_dir, root) = project(APP);
    for (args, words) in [
        (&["--site", "http://leaf.example.com"][..], "isn't a site"),
        (&["--as", "someone"], "takes no `--as`"),
        (&["/hours"], "takes no `/hours`"),
    ] {
        let args: Vec<&str> = ["pages", "android"].iter().chain(args).copied().collect();
        let done = jadpo(&root, &args);
        let out = said(&done);
        assert_ne!(done.code, 0, "{out}");
        assert!(out.contains(words), "{out}");
        assert!(out.contains("cli.pages_arguments"), "{out}");
    }
    let start = APP.find("    phone_apps:").expect("it");
    let end = APP.find("}\n\nlocales").expect("its end");
    let without = format!("{}{}", &APP[..start], &APP[end..]);
    // Words for an app there isn't would be refused before that is.
    let without = without.replace(", Locale.fr_fr", "");
    crate::http::write(&root, "app.jadpo", &without);
    for path in ["translations", "domains/shop/translations"] {
        std::fs::remove_file(root.join(path).join("fr_fr.jadpo")).expect("the French words");
    }
    let done = jadpo(&root, &["pages", "android"]);
    assert!(
        said(&done).contains("has no app for Android"),
        "{}",
        said(&done)
    );
    assert!(!root.join("build/android").exists());
}
