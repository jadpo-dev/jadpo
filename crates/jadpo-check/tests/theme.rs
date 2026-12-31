//! `application { theme: }` (area 22, "Your brand colour"; chunk PG6c).

use jadpo_db::Layout;

use crate::support;

fn problems(theme: &str) -> Vec<String> {
    support::problems(
        Layout::Loose,
        &[(
            "app.jadpo",
            &format!("application {{\n    theme: {theme}\n}}\n"),
        )],
    )
}

#[test]
fn a_colour_as_a_design_tool_shows_it_is_taken() {
    for colour in ["#c8324f", "#C8324F", "#000000"] {
        let found = problems(&format!("{{\n        brand: \"{colour}\"\n    }}"));
        assert!(found.is_empty(), "{colour}: {found:?}");
    }
}

#[test]
fn an_app_names_colours_and_sizes_of_its_own() {
    let found = problems(
        "{\n        colours: {\n            sale: {\n                light: \"#b3261e\"\n                dark: \"#ff9a9a\"\n            }\n        }\n        sizes: {\n            poster: 320\n        }\n    }",
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn an_app_keeps_the_look_it_names() {
    let found = problems("{\n        look: 1\n    }");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn anything_else_is_refused() {
    for (theme, title) in [
        (
            "{\n        brand: \"crimson\"\n    }",
            "`brand:` isn't a colour",
        ),
        (
            "{\n        brand: \"#c35\"\n    }",
            "`brand:` isn't a colour",
        ),
        (
            "{\n        brand: \"#c8324\u{e9}\"\n    }",
            "`brand:` isn't a colour",
        ),
        ("{\n        brand: 3\n    }", "`brand:` isn't a colour"),
        (
            "{\n        brandd: \"#c8324f\"\n    }",
            "`brandd` isn't something `theme:` has",
        ),
        ("{}", "`theme:` gives nothing"),
        ("{\n        look: 0\n    }", "Jadpo has no such look"),
        ("{\n        look: 2\n    }", "Jadpo has no such look"),
        ("{\n        look: newest\n    }", "Jadpo has no such look"),
        (
            "{\n        colours: {\n            sale: {\n                light: \"#b3261e\"\n            }\n        }\n    }",
            "`sale` has no `dark:` colour",
        ),
        (
            "{\n        colours: {\n            on_brand: {\n                light: \"#b3261e\"\n                dark: \"#ff9a9a\"\n            }\n        }\n    }",
            "The name `on-brand` is one of Jadpo's own",
        ),
        (
            "{\n        sizes: {\n            poster: \"320px\"\n        }\n    }",
            "`poster` isn't a size",
        ),
        (
            "{\n        sizes: {\n            size_8: 9\n        }\n    }",
            "The name `size-8` is one of Jadpo's own",
        ),
    ] {
        let found = problems(theme);
        assert_eq!(
            found,
            [format!("app.jadpo theme.settings_invalid: {title}")],
            "{theme}"
        );
    }
}
