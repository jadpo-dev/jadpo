//! What an app of its own is told of a page (area 22, "A page as data";
//! chunk PG22): the page's values and words, as the platform that asks has
//! them. That every page says the same to an app as to a browser is
//! [`crate::page_quality`]'s to hold, with every page the tests draw.

use std::path::Path;

use crate::drawn_forms::at;
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    site: {\n        header: {\n            hours: /hours\n            press: /press\n        }\n        platform_overrides: {\n            android: {\n                header: {\n                    press: none\n                }\n            }\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "shared/translations/en_gb.jadpo",
        "translations {\n    site: \"Shop\" {\n        header: {\n            hours: \"Hours\"\n            press: \"Press\"\n        }\n    }\n}\n",
    ),
    (
        "domains/shop/translations/en_gb.jadpo",
        "translations {\n    welcome: \"Welcome\" {\n        links: {\n            hours: \"When we're open\"\n            press: \"For journalists\"\n        }\n    }\n    hours: \"When we're open\"\n    press_office: \"For journalists\"\n    press_line: \"Call the press office\"\n}\n",
    ),
    (
        "domains/shop/pages/hours.jadpo",
        "/// When the shop is open.\npage Hours {\n    path: /hours\n}\n",
    ),
    (
        "domains/shop/pages/press_office.jadpo",
        "/// For journalists, who come from a search.\npage PressOffice {\n    path: /press\n    supported_platforms: [Platform.web]\n}\n",
    ),
    (
        "domains/shop/pages/press_line.jadpo",
        "/// The same on a phone.\npage PressLine {\n    path: /press\n    supported_platforms: [Platform.ios]\n}\n",
    ),
    (
        "domains/shop/pages/welcome.jadpo",
        "/// Where everyone starts.\npage Welcome {\n    path: /\n    links: {\n        hours: /hours\n        press: /press\n    }\n    platform_overrides: {\n        ios: {\n            links: {\n                hours: none\n            }\n        }\n        android: {\n            links: {\n                press: none\n            }\n        }\n    }\n}\n",
    ),
];

/// The status and what is told of the page at `path` to who accepts `accept`.
fn told(root: &Path, path: &str, accept: &str) -> (u16, serde_json::Value) {
    let answered = get_with(root, path, &[("accept", accept)]);
    let body = serde_json::from_slice(&answered.body).expect("JSON");
    (answered.status, body)
}

fn on(platform: &str) -> String {
    format!("application/vnd.jadpo.page+json; version=1; platform={platform}")
}

#[test]
fn an_app_is_told_a_page_as_its_platform_has_it() {
    let (_dir, root) = project(FILES);
    let web = at(&get_with(&root, "/", &[]), 200, "Welcome");
    assert!(
        web.contains("href=\"/hours\">When we&#39;re open</a>"),
        "{web}"
    );
    assert!(web.contains("href=\"/press\">For journalists</a>"), "{web}");

    // Only the links differ, on the page and around it.
    let leads = |platform: &str| {
        let (status, page) = told(&root, "/", &on(platform));
        assert_eq!((status, &page["title"]), (200, &"Welcome".into()), "{page}");
        let parts = page["parts"].to_string();
        let around = page["site"]["header"].to_string();
        ["/hours", "/press"].map(|to| {
            let to = format!("\"{to}\"");
            (parts.contains(&to), around.contains(&to))
        })
    };
    assert_eq!(leads("ios"), [(false, true), (true, true)]);
    assert_eq!(leads("android"), [(true, true), (false, false)]);

    // Two pages at one address, and a platform with neither.
    at(&get_with(&root, "/press", &[]), 200, "For journalists");
    let (status, page) = told(&root, "/press", &on("ios"));
    assert_eq!(
        (status, &page["title"]),
        (200, &"Call the press office".into())
    );
    let (status, refused) = told(&root, "/press", &on("android"));
    assert_eq!(
        (status, &refused["error"]["code"]),
        (404, &"route_not_found".into())
    );
    crate::page_quality::hold_the_web();
}

#[test]
fn an_app_says_what_it_reads_and_where_it_is() {
    let (_dir, root) = project(FILES);
    for wrong in [
        "application/vnd.jadpo.page+json".to_string(),
        "application/vnd.jadpo.page+json; version=2; platform=ios".to_string(),
        "application/vnd.jadpo.page+json; platform=ios".to_string(),
        on("web"),
    ] {
        let (status, refused) = told(&root, "/hours", &wrong);
        assert_eq!(
            (status, &refused["error"]["code"]),
            (406, &"invalid_request".into()),
            "{wrong}: {refused}"
        );
    }
    let answered = get_with(&root, "/hours", &[("accept", &on("ios"))]);
    let headers = |wanted: &str| {
        let all = answered.headers.iter();
        all.filter(|(name, _)| name == wanted)
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(headers("content-type"), ["application/vnd.jadpo.page+json"]);
    assert_eq!(headers("cache-control"), ["no-store"]);
    // A browser never is answered so, whatever else it takes.
    for browser in ["text/html,application/xhtml+xml,*/*;q=0.8", "*/*"] {
        at(
            &get_with(&root, "/hours", &[("accept", browser)]),
            200,
            "When we&#39;re open",
        );
    }
}

/// Each language says what it says on a platform, and a language that says
/// nothing else there says what it does everywhere (area 22, "Words that
/// differ on a platform"; chunk PG26).
#[test]
fn a_page_says_something_else_in_an_app() {
    let app = "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n    site: {\n        header: {\n            hours: /hours\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb, Locale.de_de]\n}\n";
    let page = "/// When the shop is open.\npage Hours {\n    path: /hours\n    links: {\n        again: /hours\n    }\n}\n";
    let site = |name: &str, hours: &str, android: &str| {
        format!(
            "translations {{\n    site: \"{name}\" {{\n        header: {{\n            hours: \"{hours}\"\n        }}\n{android}    }}\n}}\n"
        )
    };
    let words = |title: &str, again: &str, more: &str| {
        format!(
            "translations {{\n    hours: \"{title}\" {{\n        links: {{\n            again: \"{again}\"\n        }}\n        platform_overrides: {{\n{more}        }}\n    }}\n}}\n"
        )
    };
    let files = [
        ("app.jadpo", app.to_string()),
        ("domains/shop/pages/hours.jadpo", page.to_string()),
        (
            "shared/translations/en_gb.jadpo",
            site(
                "Shop",
                "Hours",
                "        platform_overrides: {\n            android: {\n                header: {\n                    hours: \"Open\"\n                }\n            }\n        }\n",
            ),
        ),
        ("translations/de_de.jadpo", "translations {\n    jadpo: {\n        page_skip: \"Zum Inhalt\"\n        page_language: \"Sprache\"\n    }\n}\n".to_string()),
(
            "shared/translations/de_de.jadpo",
            site("Laden", "Zeiten", ""),
        ),
        (
            "domains/shop/translations/en_gb.jadpo",
            words(
                "Opening hours",
                "Click to look again",
                "            android: \"Hours\" {\n                links: {\n                    again: \"Tap to look again\"\n                }\n            }\n",
            ),
        ),
        (
            "domains/shop/translations/de_de.jadpo",
            words(
                "Ge\u{f6}ffnet",
                "Zum Neuladen klicken",
                "            android: {\n                links: {\n                    again: \"Zum Neuladen tippen\"\n                }\n            }\n",
            ),
        ),
    ];
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(at, text)| (*at, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let said = |platform: &str, language: &str| {
        let accept = on(platform);
        let asked = [("accept", accept.as_str()), ("accept-language", language)];
        let answered = get_with(&root, "/hours", &asked);
        serde_json::from_slice::<serde_json::Value>(&answered.body)
            .expect("JSON")
            .to_string()
    };
    let holds = |page: &str, all: [&str; 3]| {
        for words in all {
            assert!(page.contains(&format!("\"{words}\"")), "{words}: {page}");
        }
    };
    holds(
        &said("android", "en-GB"),
        ["Hours", "Tap to look again", "Open"],
    );
    holds(
        &said("ios", "en-GB"),
        ["Opening hours", "Click to look again", "Hours"],
    );
    holds(
        &said("android", "de-DE"),
        ["Ge\u{f6}ffnet", "Zum Neuladen tippen", "Zeiten"],
    );
    holds(
        &said("ios", "de-DE"),
        ["Ge\u{f6}ffnet", "Zum Neuladen klicken", "Zeiten"],
    );
    let web = at(&get_with(&root, "/hours", &[]), 200, "Opening hours");
    assert!(
        web.contains("Click to look again") && !web.contains("Tap to"),
        "{web}"
    );
    crate::page_quality::hold_the_web();
}
