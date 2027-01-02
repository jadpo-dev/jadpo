//! Which platforms a page is on, `supported_platforms:`, and what differs
//! there, `platform_overrides:` (area 22, "On phones and the web"): each of a
//! page's checks runs on what a platform ends up with, and says which one it
//! is about when it isn't about them all.

use crate::pages::{LIST, RECORD, WORDS, with};

const NONE: Vec<String> = Vec::new();

/// What is said once `RECORD` also holds `items`.
fn record(items: &str) -> Vec<String> {
    with(&[(RECORD, "    show: ", &format!("{items}\n    show: "))])
}

#[track_caller]
fn refused(items: &str, message: &str) {
    assert_eq!(
        record(items),
        [format!("{RECORD} page.platform_invalid: {message}")],
        "{items}"
    );
}

#[test]
fn a_page_says_which_platforms_it_is_on() {
    assert_eq!(
        record("    supported_platforms: [Platform.web, Platform.ios, Platform.android]"),
        NONE
    );
    refused(
        "    supported_platforms: Platform.web",
        "`supported_platforms:` is a list",
    );
    refused(
        "    supported_platforms: []",
        "`ShowRecipe` isn't on any platform",
    );
    refused(
        "    supported_platforms: [Platform.windows]",
        "`Platform.windows` isn't a platform",
    );
    refused("    supported_platforms: [web]", "`web` isn't a platform");
    refused(
        "    supported_platforms: [Platform.web, Platform.web]",
        "`Platform.web` is given twice",
    );
}

/// Whoever is on a platform is never led to a page that isn't there.
#[test]
fn a_page_left_off_a_platform_is_led_to_from_none_of_its_pages() {
    let off = (
        RECORD,
        "    show: ",
        "    supported_platforms: [Platform.web, Platform.ios]\n    show: ",
    );
    assert_eq!(
        with(&[off]),
        [format!(
            "{LIST} page.link_invalid: On Android, `ShowRecipe` isn't there to open"
        )]
    );
    // The list leads nowhere there.
    let nowhere = (
        LIST,
        "    each: ",
        "    platform_overrides: { android: { each: { goes_to: none } } }\n    each: ",
    );
    assert_eq!(with(&[off, nowhere]), NONE);
    // Nor is the list.
    let neither = (
        LIST,
        "    each: ",
        "    supported_platforms: [Platform.web]\n    each: ",
    );
    assert_eq!(
        with(&[off, neither]),
        [format!(
            "{RECORD} page.link_invalid: On iOS, `SeeRecipes` isn't there to open"
        )]
    );
}

#[test]
fn a_part_is_replaced_whole_added_or_taken_away() {
    // The words of what only one platform has are still read, and those of
    // what one of them lacks are still used.
    assert_eq!(
        record("    platform_overrides: { ios: { show: [course] } }"),
        NONE
    );
    assert_eq!(
        record("    platform_overrides: { android: { links: { all: none } } }"),
        NONE
    );
    assert_eq!(
        with(&[
            (
                RECORD,
                "    show: ",
                "    platform_overrides: { android: { links: { again: /recipes } } }\n    show: ",
            ),
            (
                WORDS,
                "            all: \"All recipes\"\n",
                "            all: \"All recipes\"\n            again: \"Back\"\n"
            ),
        ]),
        NONE
    );
}

#[test]
fn a_mistake_says_which_platforms_have_it() {
    let show = |platforms: &str| record(&format!("    platform_overrides: {{ {platforms} }}"));
    let wrong = "{ show: [corse] }";
    let said = |on: &str| {
        let found = show(on);
        assert_eq!(found.len(), 1, "{found:#?}");
        found[0].clone()
    };
    assert!(said(&format!("android: {wrong}")).contains(": On Android, "));
    // Two mistakes, each written once.
    assert_eq!(show(&format!("android: {wrong} ios: {wrong}")).len(), 2);
    assert!(said(&format!("web: {wrong}")).contains(": On the web, "));
    // One the shared page has is said once, for every platform.
    let found = with(&[
        (
            RECORD,
            "show: [course, vegetarian]",
            "show: [corse, vegetarian]",
        ),
        (
            RECORD,
            "    links: ",
            "    platform_overrides: { ios: { links: { all: none } } }\n    links: ",
        ),
    ]);
    let about: Vec<&String> = found.iter().filter(|p| p.contains("corse")).collect();
    assert_eq!(about.len(), 1, "{found:#?}");
    assert!(!about[0].contains("On "), "{found:#?}");
    // One on every platform a page has is, too.
    let found = with(&[(
        RECORD,
        "    show: [course, vegetarian]",
        "    supported_platforms: [Platform.web]\n    show: [corse, vegetarian]",
    )]);
    let about: Vec<&String> = found.iter().filter(|p| p.contains("corse")).collect();
    assert_eq!(about.len(), 1, "{found:#?}");
    assert!(!about[0].contains("On the web"), "{found:#?}");
}

#[test]
fn only_what_a_page_shows_and_asks_differs() {
    for item in ["path", "load", "find_by"] {
        refused(
            &format!("    platform_overrides: {{ ios: {{ {item}: none }} }}"),
            &format!("`{item}` can't differ between platforms"),
        );
    }
    refused(
        "    platform_overrides: { ios: { links: { gone: none } } }",
        "`ShowRecipe` has no `links.gone` to take away",
    );
    refused(
        "    platform_overrides: { ios: { chart: none } }",
        "`ShowRecipe` has no `chart` to take away",
    );
    refused(
        "    platform_overrides: { windows: { show: none } }",
        "`windows` isn't a platform",
    );
    refused(
        "    platform_overrides: { ios: { links: { all: none } } ios: { show: none } }",
        "`ios` is given twice",
    );
    refused(
        "    platform_overrides: { ios: { links: { all: none all: /recipes } } }",
        "`links.all` is given twice",
    );
    refused(
        "    platform_overrides: { ios: none }",
        "`platform_overrides:` doesn't say what differs on iOS",
    );
    refused(
        "    platform_overrides: none",
        "`platform_overrides:` names no platform",
    );
    let found = record(
        "    supported_platforms: [Platform.web]\n    platform_overrides: { ios: { show: none } }",
    );
    assert!(
        found.contains(&format!(
            "{RECORD} page.platform_invalid: `ShowRecipe` isn't on iOS, so nothing differs there"
        )),
        "{found:#?}"
    );
}

/// Two pages may be at one address when nobody ever has both.
#[test]
fn two_pages_share_an_address_on_different_platforms() {
    let at = |a: &str, b: &str| {
        with(&[
            (
                LIST,
                "    path: /recipes\n",
                &format!("    path: /recipes\n    supported_platforms: [{a}]\n"),
            ),
            (LIST, "    each: {\n        goes_to: /recipes/{recipe_id}\n    }\n", ""),
            (LIST, "}\n", &format!("}}\n\n/// On a phone.\npage SeeRecipesSmall {{\n    path: /recipes\n    supported_platforms: [{b}]\n}}\n")),
        ])
        .into_iter()
        .filter(|problem| !problem.contains("translation.") && !problem.contains("layout."))
        .collect::<Vec<_>>()
    };
    assert_eq!(at("Platform.web", "Platform.ios, Platform.android"), NONE);
    let found = at(
        "Platform.web, Platform.ios",
        "Platform.ios, Platform.android",
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("journey.path_taken: On iOS, "),
        "{found:#?}"
    );
}

/// What the record's page says with `items` after its own words.
fn words(items: &str) -> Vec<String> {
    let own = "            all: \"All recipes\"\n        }\n";
    with(&[(WORDS, own, &format!("{own}{items}\n"))])
}

/// A page says something else on a platform (area 22, "Words that differ on a
/// platform"; chunk PG26).
#[test]
fn a_page_says_something_else_on_a_platform() {
    for said in [
        "android: { links: { all: \"Tap for all\" } }",
        "android: \"{name}, on a phone\" { show: { course: \"Type\" } } ios: { links: { all: \"Tap\" } }",
        // Text the page has nowhere else.
        "web: { say: \"On a big screen.\" }",
    ] {
        assert_eq!(
            words(&format!("platform_overrides: {{ {said} }}")),
            NONE,
            "{said}"
        );
    }
    let refused = |items: &str, message: &str| {
        let found = words(items);
        assert_eq!(found.len(), 1, "{items}: {found:#?}");
        assert!(found[0].contains(message), "{items}: {found:#?}");
    };
    refused(
        "platform_overrides: { windows: { links: { all: \"Click\" } } }",
        "translation.member_unknown: `windows` isn't a platform",
    );
    refused(
        "platform_overrides: { android: { links: { al: \"Tap\" } } }",
        "translation.member_unknown: On Android, `show_recipe.links.al` isn't said",
    );
    refused(
        "platform_overrides: { android: { links: { all: \"Tap {nam}\" } } }",
        "translation.placeholder_unknown: ",
    );
    refused(
        "find: { platform_overrides: { android: \"Tap\" } }",
        "translation.member_unknown: `show_recipe.find.platform_overrides.android` words nothing",
    );
    // Nobody there has the link.
    let taken = with(&[
        (
            RECORD,
            "    show: ",
            "    platform_overrides: { android: { links: { all: none } } }\n    show: ",
        ),
        (
            WORDS,
            "            all: \"All recipes\"\n        }\n",
            "            all: \"All recipes\"\n        }\n        platform_overrides: { android: { links: { all: \"Tap\" } } }\n",
        ),
    ]);
    assert_eq!(taken.len(), 1, "{taken:#?}");
    assert!(
        taken[0].contains("On Android, `show_recipe.links.all` isn't said"),
        "{taken:#?}"
    );
}
