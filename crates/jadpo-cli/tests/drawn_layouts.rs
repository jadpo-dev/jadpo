//! How a page lays out what it says (area 22, "Side by side"), as a server
//! draws it: sections and texts in columns, a list as a grid of cards, and
//! where a place is, as a link to a map. The routes here run actions that
//! read no store, so nothing is live.

use crate::drawn_pages::text;
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "policy.jadpo",
        "use trails\n\npolicy {\n    actions: {\n        trails.list_huts: [Access.public]\n        trails.show_hut: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/trails/types/hut_view.jadpo",
        "/// A hut to sleep in.\ntype HutView = Output {\n    title: Text\n    beds: Int\n    getting_there: Text\n    what_to_bring: Text\n    spot: Point?\n}\n",
    ),
    (
        "domains/trails/actions/list_huts.jadpo",
        "use trails/actions { show_hut }\nuse trails/types { HutView }\n\n/// Every hut.\naction list_huts() -> List<HutView> {\n    return [show_hut()]\n}\n",
    ),
    (
        "domains/trails/actions/show_hut.jadpo",
        r#"use trails/types { HutView }

/// The nearest.
action show_hut() -> HutView {
    return HutView {
        title: "Corrie"
        beds: 8
        getting_there: "Follow the burn."
        what_to_bring: "A stove."
        spot: Point {
            latitude: 56.8198
            longitude: -5.1052
            altitude: none
        }
    }
}
"#,
    ),
    (
        "domains/trails/routes/api_huts.jadpo",
        "use trails/actions { list_huts, show_hut }\nuse trails/types { HutView }\n\n/// Huts.\nroutes ApiHuts {\n    prefix: /api/huts\n\n    /// Every one.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<HutView>\n        run: list_huts()\n    }\n\n    /// The nearest.\n    GET /nearest {\n        authentication: RouteAuthentication.none\n        output: HutView\n        run: show_hut()\n    }\n}\n",
    ),
    (
        "domains/trails/pages/see_huts.jadpo",
        "/// Every hut.\npage SeeHuts {\n    path: /huts\n    load: GET /api/huts\n    layout: Layout.grid\n    each: {\n        show: [beds, spot]\n    }\n}\n",
    ),
    (
        "domains/trails/pages/see_nearest.jadpo",
        "/// The nearest hut.\npage SeeNearest {\n    path: /nearest\n    load: GET /api/huts/nearest\n    show: [getting_there, what_to_bring, spot]\n    layout: Layout.columns\n}\n",
    ),
    (
        "domains/trails/pages/about.jadpo",
        "/// About the huts.\npage About {\n    path: /about\n    sections: [open, warm, free]\n    layout: Layout.columns\n}\n",
    ),
    (
        "domains/trails/translations/en_gb.jadpo",
        r#"translations {
    see_huts: "Huts" {
        each: "{title}" {
            show: {
                beds: "Beds"
                spot: "Where"
            }
        }
        none: "No huts."
    }
    see_nearest: "{title}" {
        show: {
            getting_there: "Getting there"
            what_to_bring: "What to bring"
            spot: "Where"
        }
    }
    about: "About" {
        sections: {
            open: "Always open" {
                say: "No door is locked."
            }
            warm: "Warm"
            free: "Free"
        }
    }
}
"#,
    ),
];

fn page(path: &str) -> String {
    let (_dir, root) = project(FILES);
    let page = get_with(&root, path, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    html
}

const MAP: &str = "<dt>Where</dt><dd><a href=\"https://www.openstreetmap.org/?mlat=56.8198&amp;mlon=-5.1052#map=16/56.8198/-5.1052\" rel=\"noreferrer\">Open a map</a></dd>";

#[test]
fn sections_and_texts_are_side_by_side() {
    let html = page("/about");
    assert!(
        html.contains("<div class=\"columns\"><section><h2>Always open</h2><p>No door is locked.</p></section><section><h2>Warm</h2></section><section><h2>Free</h2></section></div>"),
        "{html}"
    );
    let html = page("/nearest");
    assert!(html.contains(MAP), "{html}");
    assert!(
        html.contains("<div class=\"columns\"><section><h2>Getting there</h2><p>Follow the burn.</p></section><section><h2>What to bring</h2>"),
        "{html}"
    );
    crate::page_quality::hold();
}

/// Several facts would make a table of any other list.
#[test]
fn a_list_is_a_grid_of_cards() {
    let html = page("/huts");
    assert!(
        html.contains("<ul class=\"rows grid\"><li><span>Corrie</span>"),
        "{html}"
    );
    assert!(html.contains("<dt>Beds</dt><dd>8</dd>"), "{html}");
    assert!(html.contains(MAP), "{html}");
    crate::page_quality::hold();
}

#[test]
fn a_row_that_slides_needs_nothing_else_of_jadpos_on_the_page() {
    let files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, held)| {
            let held = held
                .replace("Layout.grid", "Layout.row")
                .replace(", spot]", "]")
                .replace("                spot: \"Where\"\n", "")
                .replace("            spot: \"Where\"\n", "");
            (*path, held)
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, held)| (*path, held.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let page = get_with(&root, "/huts", &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    assert!(html.contains("aria-label=\"Next\""), "{html}");
    crate::page_quality::hold();
}
