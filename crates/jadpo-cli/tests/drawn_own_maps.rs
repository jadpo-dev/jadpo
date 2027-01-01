//! Maps beyond a list's and a record's (area 22, "A map on a page" and "Your
//! own map service"): on a journey and at one of its stages, on a board, in a
//! section of a front page, and from a service the app names, which is then
//! the only one its pages may ask. The routes here run actions that read no
//! store, so nothing is live, and nothing here asks a map's site for anything.

use crate::drawn_pages::{header, text};
use crate::page_quality::AS_DATA;
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r##"application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"##,
    ),
    (
        "policy.jadpo",
        r##"use bakery

policy {
    actions: {
        bakery.list_vans: [Access.public]
        bakery.show_van: [Access.public]
    }
}
"##,
    ),
    (
        "domains/bakery/types/van_stage.jadpo",
        r##"/// Where a van is in its day.
type VanStage = Enum {
    loading
    out
    home
}
"##,
    ),
    (
        "domains/bakery/types/stop_view.jadpo",
        r##"/// Somewhere a van calls.
type StopView = Output {
    name: Text
    place: Point
}
"##,
    ),
    (
        "domains/bakery/types/van_view.jadpo",
        r##"use bakery/entities { Van }
use bakery/types { StopView, VanStage }

/// A van on its round.
type VanView = Output {
    id: Van.id
    stage: VanStage
    driver: Text
    depot: Point
    place: Point?
    stops: List<StopView>
}
"##,
    ),
    (
        "domains/bakery/entities/van.jadpo",
        r##"use bakery/types { VanStage }

/// A van that takes bread round.
entity Van {
    id: Uuid
    stage: VanStage

    lifecycle: {
        initial: {
            stage: VanStage.loading
        }
        transitions: {
            set_off: {
                when: stage == VanStage.loading
                set: {
                    stage: VanStage.out
                }
            }
            come_home: {
                when: stage == VanStage.out
                set: {
                    stage: VanStage.home
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
"##,
    ),
    (
        "domains/bakery/actions/show_van.jadpo",
        r##"use bakery/entities { Van }
use bakery/types { StopView, VanStage, VanView }

/// One van: the first is still loading, the third is home and isn't
/// anywhere to see.
action show_van(van_id: Van.id) -> VanView {
    if (van_id == Van.id(Uuid("00000000-0000-4000-8000-000000000001"))) {
        return VanView {
            id: van_id
            stage: VanStage.loading
            driver: "Ada"
            depot: Point {
                latitude: 55.9
                longitude: -3.5
                altitude: none
            }
            place: Point {
                latitude: 55.91
                longitude: -3.51
                altitude: none
            }
            stops: []
        }
    }
    if (van_id == Van.id(Uuid("00000000-0000-4000-8000-000000000002"))) {
        return VanView {
            id: van_id
            stage: VanStage.out
            driver: "Bo & <Co>"
            depot: Point {
                latitude: 55.9
                longitude: -3.5
                altitude: none
            }
            place: Point {
                latitude: 55.92
                longitude: -3.52
                altitude: none
            }
            stops: [
                StopView {
                    name: "High Street"
                    place: Point {
                        latitude: 55.93
                        longitude: -3.53
                        altitude: none
                    }
                },
            ]
        }
    }
    return VanView {
        id: van_id
        stage: VanStage.home
        driver: "Cy"
        depot: Point {
            latitude: 55.9
            longitude: -3.5
            altitude: none
        }
        place: none
        stops: []
    }
}
"##,
    ),
    (
        "domains/bakery/actions/list_vans.jadpo",
        r##"use bakery/actions { show_van }
use bakery/entities { Van }
use bakery/types { VanView }

/// Every van.
action list_vans() -> List<VanView> {
    return [
        show_van(Van.id(Uuid("00000000-0000-4000-8000-000000000001"))),
        show_van(Van.id(Uuid("00000000-0000-4000-8000-000000000002"))),
        show_van(Van.id(Uuid("00000000-0000-4000-8000-000000000003"))),
    ]
}
"##,
    ),
    (
        "domains/bakery/routes/api_vans.jadpo",
        r##"use bakery/actions { list_vans, show_van }
use bakery/entities { Van }
use bakery/types { VanView }

/// Vans.
routes ApiVans {
    prefix: /api/vans

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        output: List<VanView>
        run: list_vans()
    }

    /// One.
    GET /{van_id: Van.id} {
        authentication: RouteAuthentication.none
        output: VanView
        run: show_van(van_id)
    }
}
"##,
    ),
    (
        "domains/bakery/journeys/follow_van.jadpo",
        r##"use bakery/entities { Van }
use bakery/types { StopView, VanView }

/// A customer watches the van come.
journey FollowVan {
    path: /vans/{van_id}
    load: GET /api/vans/{van_id}
    map: VanView.place
    rows: VanView.stops
    each: {
        map: StopView.place
    }

    stages: Van.stage {
        loading: {
            waits_for: {
                bakery: 1h
            }
            map: VanView.depot
        }
        out: {
            waits_for: {
                driver: 4h
            }
        }
        home: {
            ends: Ending.goal
        }
    }
}
"##,
    ),
    (
        "domains/bakery/pages/van_board.jadpo",
        r##"use bakery/types { VanView }

/// Where every van is.
board VanBoard {
    path: /vans
    load: GET /api/vans
    count: VanView.stage
    goes_to: /vans/{van_id}
    map: VanView.place
}
"##,
    ),
    (
        "domains/bakery/pages/welcome.jadpo",
        r##"use bakery/types { VanView }

/// The front page.
page Welcome {
    path: /
    sections: {
        near: {
            load: GET /api/vans
            each: {
                goes_to: /vans/{van_id}
                map: VanView.place
            }
        }
    }
}
"##,
    ),
    (
        "domains/bakery/translations/en_gb.jadpo",
        r##"translations {
    van_stage: {
        loading: "Loading"
        out: "On its way"
        home: "Home"
    }
    follow_van: {
        each: "{name}"
        none: "No stops yet."
        stages: {
            loading: "{driver} is loading"
            out: "{driver} is on the way"
            home: "{driver} is home"
        }
    }
    van_board: "Vans" {
        all: "All"
        card: "{driver}"
        none: "No vans."
    }
    welcome: "Fresh bread" {
        sections: {
            near: "Vans near you" {
                each: "{driver}"
                none: "No vans."
            }
        }
    }
}
"##,
    ),
];

/// The van that is `n`th.
fn van(n: u32) -> String {
    format!("/vans/00000000-0000-4000-8000-00000000000{n}")
}

/// What `path` is drawn as in the app of `files`, and its policy.
fn page(files: &[(&str, &str)], path: &str) -> (String, String) {
    let (_dir, root) = project(files);
    let page = get_with(&root, path, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    let policy = header(&page, "content-security-policy").concat();
    (html, policy)
}

/// What each map of `html` says of its places: where each is, the page it
/// opens, and its name.
fn places(html: &str) -> Vec<Vec<String>> {
    let maps = html.split("<div class=\"map\"").skip(1);
    maps.map(|map| {
        let (map, _) = map.split_once("<small").expect("who made it");
        map.split("data-at=\"")
            .skip(1)
            .map(|link| link.split_once("</a>").expect("a link").0.to_string())
            .collect()
    })
    .collect()
}

#[test]
fn a_journey_has_a_map_and_a_stage_one_of_its_own() {
    let (_dir, root) = project(FILES);
    let html = |n| {
        let page = get_with(&root, &van(n), &[]);
        assert_eq!(page.status, 200, "{}", text(&page));
        text(&page)
    };
    // On its way, the van's own place, and then each stop of its round.
    let out = html(2);
    assert_eq!(
        places(&out),
        [["-3.52,55.92\">Open a map"], ["-3.53,55.93\">High Street"]]
    );
    assert!(out.contains("<script src=\"/_jadpo/map-"), "{out}");
    // While it loads, its stage says to show the depot instead.
    assert_eq!(places(&html(1)), [["-3.5,55.9\">Open a map"]]);
    // One that isn't anywhere has none.
    assert_eq!(places(&html(3)), Vec::<Vec<String>>::new());
    crate::page_quality::hold();
}

/// One stage's map is enough for the page to be let ask for it.
#[test]
fn a_map_at_one_stage_alone_is_let_in() {
    const JOURNEY: &str = "domains/bakery/journeys/follow_van.jadpo";
    let only = |text: &str| {
        let text = text.replace("    map: VanView.place\n    rows:", "    rows:");
        text.replace("    each: {\n        map: StopView.place\n    }\n", "")
            .replace("{ StopView, VanView }", "{ VanView }")
    };
    let files: Vec<(&str, String)> = FILES
        .iter()
        .filter(|(path, _)| !path.contains("/pages/"))
        .map(|&(path, text)| {
            let text = match path {
                JOURNEY => only(text),
                "domains/bakery/translations/en_gb.jadpo" => {
                    format!("{}}}\n", text.split_once("    van_board").expect("it").0)
                }
                _ => text.to_string(),
            };
            (path, text)
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (html, policy) = page(&files, &van(1));
    assert_eq!(places(&html), [["-3.5,55.9\">Open a map"]]);
    assert!(html.contains("<script src=\"/_jadpo/map-"), "{html}");
    assert!(
        policy.contains("connect-src 'self' https://tiles.openfreemap.org; worker-src 'self'"),
        "{policy}"
    );
    crate::page_quality::hold();
}

#[test]
fn a_board_has_one_map_with_a_pin_for_each_card() {
    let (_dir, root) = project(FILES);
    let open = |path: &str| {
        let page = get_with(&root, path, &[]);
        assert_eq!(page.status, 200, "{}", text(&page));
        text(&page)
    };
    let html = open("/vans");
    assert_eq!(
        places(&html),
        [[
            format!("-3.51,55.91\" data-to=\"{}\">Ada", van(1)),
            format!("-3.52,55.92\" data-to=\"{}\">Bo &amp; &lt;Co&gt;", van(2)),
        ]]
    );
    let at = |what: &str| html.find(what).unwrap_or_else(|| panic!("{what}: {html}"));
    assert!(
        at("class=\"counts\"") < at("class=\"map\"") && at("class=\"map\"") < at("class=\"board\"")
    );
    // Only those of the stage that is picked.
    assert_eq!(
        places(&open("/vans?_only=out")),
        [[format!(
            "-3.52,55.92\" data-to=\"{}\">Bo &amp; &lt;Co&gt;",
            van(2)
        )]]
    );
    assert!(!open("/vans?_only=home").contains("class=\"map\""));
    crate::page_quality::hold();
}

#[test]
fn a_section_has_a_map_of_what_it_lists() {
    let (html, policy) = page(FILES, "/");
    let (_, section) = html.split_once("<h2>Vans near you</h2>").expect("it");
    assert_eq!(places(section).len(), 1);
    assert_eq!(places(section)[0].len(), 2);
    assert!(section.contains(">Cy</a>"), "{section}");
    assert!(!html.contains("as_it_is"), "{html}");
    assert!(
        policy.contains("connect-src 'self' https://tiles.openfreemap.org;"),
        "{policy}"
    );
    crate::page_quality::hold();
}

/// An app that asks for a page as data is told the same places.
#[test]
fn each_is_told_as_data() {
    let (_dir, root) = project(FILES);
    let told = |path: &str| {
        let data = get_with(&root, path, &[AS_DATA]);
        assert_eq!(data.status, 200, "{}", text(&data));
        serde_json::from_str::<serde_json::Value>(&text(&data)).expect("JSON")
    };
    let pin = |title: &str, at: [&str; 2], to: Option<String>| {
        let [latitude, longitude] = at;
        let mut pin = serde_json::json!({
            "title": title,
            "latitude": latitude,
            "longitude": longitude,
            "elsewhere": format!("https://www.openstreetmap.org/?mlat={latitude}&mlon={longitude}#map=16/{latitude}/{longitude}"),
        });
        if let Some(to) = to {
            pin["to"] = to.into();
        }
        pin
    };
    let vans = [
        pin("Ada", ["55.91", "-3.51"], Some(van(1))),
        pin("Bo & <Co>", ["55.92", "-3.52"], Some(van(2))),
    ];
    for path in ["/vans", "/"] {
        let all = serde_json::json!({ "title": "Open a map", "places": vans }).to_string();
        let inside = &all[1..all.len() - 1];
        let data = told(path).to_string();
        assert!(data.contains(inside), "{path}: {data}");
    }
    let data = told(&van(2)).to_string();
    for one in [
        pin("Open a map", ["55.92", "-3.52"], None),
        pin("High Street", ["55.93", "-3.53"], None),
    ] {
        assert!(data.contains(&one.to_string()), "{one}: {data}");
    }
}

/// The app with `maps:` and its words.
fn naming<'f>(app: &'f str, words: &'f str) -> Vec<(&'f str, &'f str)> {
    let mut files: Vec<(&str, &str)> = FILES
        .iter()
        .map(|&(path, text)| (path, if path == "app.jadpo" { app } else { text }))
        .collect();
    files.push(("shared/translations/en_gb.jadpo", words));
    files
}

const NAMED: &str = r##"application {
    apis: {
        main: {
            prefix: /api
        }
    }
    maps: {
        light: "https://maps.example.com/styles/light?key=a1&size=2"
        dark: "https://maps.example.com/styles/dark?key=a1"
        sites: ["https://tiles.example.com", "https://maps.example.com"]
        credit: {
            maker: "https://www.example.com/about?a=1&b=2"
            data: "https://data.example.com"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"##;

const CREDITS: &str = r##"translations {
    maps: {
        credit: {
            maker: "© Example <Maps> & \"Co\""
            data: "Example Data"
        }
    }
}
"##;

#[test]
fn an_app_that_names_a_service_has_its_pages_ask_only_that_one() {
    let (_dir, root) = project(&naming(NAMED, CREDITS));
    for path in ["/", "/vans", &van(2)] {
        let page = get_with(&root, path, &[]);
        let html = text(&page);
        assert_eq!(page.status, 200, "{html}");
        let policy = header(&page, "content-security-policy").concat();
        // Each of its sites once, and no other.
        assert!(
            policy.contains("; connect-src 'self' https://maps.example.com https://tiles.example.com; worker-src 'self'"),
            "{policy}"
        );
        assert!(!policy.contains("openfreemap"), "{policy}");
        assert!(!html.contains("openfreemap"), "{html}");
        for given in [
            "&quot;as_it_is&quot;:true",
            "&quot;light&quot;:&quot;https://maps.example.com/styles/light?key=a1&amp;size=2&quot;",
            "&quot;dark&quot;:&quot;https://maps.example.com/styles/dark?key=a1&quot;",
            "<small hidden><a href=\"https://www.example.com/about?a=1&amp;b=2\" rel=\"noreferrer\">© Example &lt;Maps&gt; &amp; &quot;Co&quot;</a> <a href=\"https://data.example.com\" rel=\"noreferrer\">Example Data</a></small>",
        ] {
            assert!(html.contains(given), "{given}: {html}");
        }
        // What reads the map's data has a policy of its own.
        let worker = html
            .split_once("&quot;worker&quot;:&quot;")
            .and_then(|(_, rest)| rest.split_once("&quot;"))
            .map(|(worker, _)| worker)
            .expect("a worker");
        let worker = get_with(&root, worker, &[]);
        assert_eq!(worker.status, 200);
        assert_eq!(
            header(&worker, "content-security-policy"),
            ["default-src 'none'; connect-src https://maps.example.com https://tiles.example.com"]
        );
    }
    crate::page_quality::hold();
}

/// Naming a service changes nothing of a page with no map.
#[test]
fn a_page_with_no_map_asks_no_service() {
    let mut files = naming(NAMED, CREDITS);
    files.retain(|(path, _)| !path.contains("/journeys/") && !path.contains("/pages/"));
    files.push((
        "domains/bakery/pages/welcome.jadpo",
        "/// The front page.\npage Welcome {\n    path: /\n}\n",
    ));
    let words = "translations {\n    van_stage: {\n        loading: \"Loading\"\n        out: \"On its way\"\n        home: \"Home\"\n    }\n    welcome: \"Fresh bread\"\n}\n";
    for (path, text) in &mut files {
        if *path == "domains/bakery/translations/en_gb.jadpo" {
            *text = words;
        }
    }
    let (html, policy) = page(&files, "/");
    assert!(!html.contains("example.com"), "{html}");
    assert!(!policy.contains("example.com"), "{policy}");
    crate::page_quality::hold();
}
