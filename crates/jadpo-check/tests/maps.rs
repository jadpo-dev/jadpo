//! `application { maps: }` (area 22, "Your own map service"; chunk PG15). What
//! it names goes into a policy and into HTML, so anything but a plain address
//! is refused.

use jadpo_db::Layout;

use crate::support;

const GOOD: &str = "light: \"https://maps.example.com/styles/light\"\n        credit: {\n            maker: \"https://maps.example.com\"\n        }";
const WORDS: &str = "translations {\n    maps: {\n        credit: {\n            maker: \"Example Maps\"\n        }\n    }\n}\n";

/// The problems of an app whose `maps:` holds `items`, with `words`.
fn told(items: &str, words: &str) -> Vec<String> {
    let app = format!(
        "application {{\n    maps: {{\n        {items}\n    }}\n}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    );
    support::problems(
        Layout::Project,
        &[
            ("app.jadpo", &app),
            ("shared/translations/en_gb.jadpo", words),
        ],
    )
}

/// The titles of what is wrong with `maps:` itself.
fn wrong(items: &str) -> Vec<String> {
    let found = told(items, WORDS).into_iter();
    found
        .filter_map(|line| {
            Some(
                line.split_once("app.jadpo page.maps_invalid: ")?
                    .1
                    .to_string(),
            )
        })
        .collect()
}

#[test]
fn a_service_with_its_words_has_no_problems() {
    let none = Vec::<String>::new();
    assert_eq!(told(GOOD, WORDS), none);
    let all = format!(
        "{GOOD}\n        dark: \"https://maps.example.com:8443/dark.json?key=a-B_1\"\n        sites: [\"https://tiles.example.com\", \"https://fonts.example.com\"]"
    );
    assert_eq!(told(&all, WORDS), none);
}

#[test]
fn who_made_the_maps_is_in_the_shared_words() {
    let found = told(GOOD, "translations {}\n");
    assert!(
        found
            .iter()
            .any(|line| line.contains("translation.wording_missing")
                && line.contains("`maps.credit.maker`")),
        "{found:#?}"
    );
}

#[test]
fn a_service_says_its_style_and_who_made_it() {
    for (items, title) in [
        (
            "credit: {\n            maker: \"https://maps.example.com\"\n        }",
            "`maps:` has no `light:`",
        ),
        (
            "light: \"https://maps.example.com/light\"",
            "`maps:` has no `credit:`",
        ),
        (
            "light: \"https://maps.example.com/light\"\n        credit: {}",
            "`credit:` names nobody",
        ),
    ] {
        assert_eq!(wrong(items), [title]);
    }
    for (more, title) in [
        ("sites: []", "`sites:` names no site"),
        (
            "sites: \"https://tiles.example.com\"",
            "`sites:` names no site",
        ),
        ("tiles: 3", "`tiles` isn't something `maps:` has"),
        (
            "light: \"https://other.example.com\"",
            "`light:` is given twice",
        ),
    ] {
        assert_eq!(wrong(&format!("{GOOD}\n        {more}")), [title]);
    }
}

/// Each would add to the policy, or be another site than it looks.
#[test]
fn nothing_but_a_plain_address_is_taken() {
    for address in [
        "",
        "maps.example.com",
        "http://maps.example.com/a",
        "https://*.example.com",
        "https://maps.example.com; script-src *",
        "https://maps.example.com/a;script-src",
        "https://maps.example.com https://other.example",
        "https://maps.example.com/'unsafe-inline'",
        "https://maps.example.com/<script>",
        "https://someone:secret@maps.example.com",
        "https://maps.example.com/a, default-src",
    ] {
        let light = GOOD.replace("https://maps.example.com/styles/light", address);
        assert_eq!(
            wrong(&light),
            ["`light:` isn't an address a map can come from"],
            "{address}"
        );
        for (more, title) in [
            (
                format!("dark: \"{address}\""),
                "`dark:` isn't an address a map can come from",
            ),
            (
                format!("sites: [\"{address}\"]"),
                "`sites:` holds something that isn't a site",
            ),
        ] {
            assert_eq!(
                wrong(&format!("{GOOD}\n        {more}")),
                [title],
                "{address}"
            );
        }
        let credit = GOOD.replace(
            "maker: \"https://maps.example.com\"",
            &format!("maker: \"{address}\""),
        );
        assert_eq!(
            wrong(&credit),
            ["`maker:` isn't the address of whoever made the maps"],
            "{address}"
        );
    }
    // A site is its host alone.
    assert_eq!(
        wrong(&format!(
            "{GOOD}\n        sites: [\"https://tiles.example.com/\"]"
        )),
        ["`sites:` holds something that isn't a site"]
    );
    // It is in the source, since every visitor is sent it.
    assert_eq!(
        wrong(&GOOD.replace(
            "\"https://maps.example.com/styles/light\"",
            "config.map_style"
        )),
        ["`light:` isn't an address a map can come from"]
    );
}
