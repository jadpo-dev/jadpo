//! Ways a page shows records (area 22, "Showing records"), as a server
//! draws them: a list with several facts as a table whose headings sort it,
//! a stage as a tag, someone's initials where there is no picture of them,
//! the stages a record has been through, and a chart. The routes here run
//! actions that read no store, so nothing is live.

use crate::drawn_pages::{header, text};
use crate::served_openapi::{get, get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r"use diving/entities { Diver }

application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

principal {
    user: {
        subject: Diver.handle
    }
}

authentication {
    api_token: {}
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
",
    ),
    (
        "policy.jadpo",
        r"use diving

policy {
    actions: {
        diving.list_dives: [Access.public]
        diving.list_divers: [Access.public]
        diving.show_dive: [Access.public]
        diving.surface: [Access.public]
    }
}
",
    ),
    (
        "domains/diving/types/dive_stage.jadpo",
        "/// Where a dive is.\ntype DiveStage = Enum {\n    under_way\n    surfaced\n    called_off\n}\n",
    ),
    (
        "domains/diving/types/water.jadpo",
        "/// What it was in.\ntype Water = Enum {\n    salt\n    fresh\n}\n",
    ),
    (
        "domains/diving/entities/diver.jadpo",
        r"/// Someone who dives.
entity Diver {
    id: Uuid
    handle: Text {
        unique: true
    }

    policy: {
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/diving/entities/dive.jadpo",
        r"use diving/types { DiveStage }

/// One dive.
entity Dive {
    id: Uuid
    stage: DiveStage

    lifecycle: {
        initial: {
            stage: DiveStage.under_way
        }
        transitions: {
            surface: {
                when: stage == DiveStage.under_way
                set: {
                    stage: DiveStage.surfaced
                }
            }
            call_off: {
                when: stage == DiveStage.under_way
                set: {
                    stage: DiveStage.called_off
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/diving/types/dive_row.jadpo",
        r"use diving/entities { Dive }
use diving/types { DiveStage, Water }

/// A dive in the list.
type DiveRow = Output {
    id: Dive.id
    site: Text
    stage: DiveStage
    water: Water
    dived_on: CalendarDate
    metres: Int
    note: Text?
}
",
    ),
    (
        "domains/diving/types/stage_change.jadpo",
        r"use diving/types { DiveStage }

/// When a dive reached a stage.
type StageChange = Output {
    stage: DiveStage
    reached_at: Instant
}
",
    ),
    (
        "domains/diving/types/dive_view.jadpo",
        r"use diving/entities { Dive }
use diving/types { DiveStage, StageChange }

/// One dive.
type DiveView = Output {
    id: Dive.id
    site: Text
    stage: DiveStage
    changes: List<StageChange>
}
",
    ),
    (
        "domains/diving/types/diver_row.jadpo",
        r"use diving/entities { Diver }

/// Someone in the list.
type DiverRow = Output {
    id: Diver.id
    name: Text
    portrait: File?
}
",
    ),
    (
        "domains/diving/actions/list_dives.jadpo",
        r#"use diving/entities { Dive }
use diving/types { DiveRow, DiveStage, Water }

/// Every dive.
action list_dives() -> List<DiveRow> {
    return [
        DiveRow {
            id: Dive.id(Uuid("00000000-0000-4000-8000-000000000001"))
            site: "Kelp <wall>"
            stage: DiveStage.surfaced
            water: Water.salt
            dived_on: CalendarDate("2026-05-20")
            metres: 30
            note: "Two seals."
        },
        DiveRow {
            id: Dive.id(Uuid("00000000-0000-4000-8000-000000000002"))
            site: "Quarry"
            stage: DiveStage.called_off
            water: Water.fresh
            dived_on: CalendarDate("2026-05-10")
            metres: 0
            note: none
        },
        DiveRow {
            id: Dive.id(Uuid("00000000-0000-4000-8000-000000000003"))
            site: "Wreck"
            stage: DiveStage.under_way
            water: Water.salt
            dived_on: CalendarDate("2026-05-12")
            metres: 15
            note: none
        },
    ]
}
"#,
    ),
    (
        "domains/diving/actions/list_divers.jadpo",
        r#"use diving/entities { Diver }
use diving/types { DiverRow }

/// Everyone who dives.
action list_divers() -> List<DiverRow> {
    return [
        DiverRow {
            id: Diver.id(Uuid("00000000-0000-4000-8000-000000000001"))
            name: "Ann Mary Lee"
            portrait: none
        },
    ]
}
"#,
    ),
    (
        "domains/diving/actions/show_dive.jadpo",
        r#"use diving/entities { Dive }
use diving/types { DiveStage, DiveView, StageChange }

/// One dive.
action show_dive(dive_id: Dive.id) -> DiveView {
    return DiveView {
        id: dive_id
        site: "Wreck"
        stage: DiveStage.surfaced
        changes: [
            StageChange {
                stage: DiveStage.surfaced
                reached_at: Instant("2026-05-12T10:40:00Z")
            },
            StageChange {
                stage: DiveStage.under_way
                reached_at: Instant("2026-05-12T10:05:00Z")
            },
        ]
    }
}
"#,
    ),
    (
        "domains/diving/actions/surface.jadpo",
        "use diving/entities { Dive }\n\n/// Everyone is up.\naction surface(dive_id: Dive.id) {\n}\n",
    ),
    (
        "domains/diving/routes/api_dives.jadpo",
        r"use diving/actions { list_divers, list_dives, show_dive, surface }
use diving/entities { Dive }
use diving/types { DiveRow, DiveView, DiverRow }

/// Dives.
routes ApiDives {
    prefix: /api/dives

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        output: List<DiveRow>
        run: list_dives()
    }

    /// Who dives.
    GET /people {
        authentication: RouteAuthentication.none
        output: List<DiverRow>
        run: list_divers()
    }

    /// One.
    GET /one/{dive_id: Dive.id} {
        authentication: RouteAuthentication.none
        output: DiveView
        run: show_dive(dive_id)
    }

    /// Everyone is up.
    POST /one/{dive_id: Dive.id}/surface {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: surface(dive_id)
    }
}
",
    ),
    (
        "domains/diving/pages/see_dives.jadpo",
        r"use diving/types { DiveRow }

/// Every dive.
page SeeDives {
    path: /dives
    load: GET /api/dives
    sort: {
        newest: [DiveRow.dived_on desc]
        deepest: [DiveRow.metres desc]
        shallowest: [DiveRow.metres asc]
        by_name: [DiveRow.site asc]
    }
    chart: {
        across: DiveRow.dived_on
        up: DiveRow.metres
    }
    each: {
        show: [stage, water, dived_on, metres, note]
        goes_to: /dives/{dive_id}
    }
}
",
    ),
    (
        "domains/diving/pages/see_divers.jadpo",
        r"use diving/types { DiverRow }

/// Everyone who dives.
page SeeDivers {
    path: /divers
    load: GET /api/dives/people
    each: {
        photo: DiverRow.portrait
    }
}
",
    ),
    (
        "domains/diving/journeys/go_diving.jadpo",
        r"use diving/entities { Dive }
use diving/types { DiveView }

/// Someone dives and comes back.
journey GoDiving {
    path: /dives/{dive_id}
    load: GET /api/dives/one/{dive_id}
    show: [stage]
    timeline: DiveView.changes
    links: {
        same: /dives/{dive_id}
        all: /dives
    }

    stages: Dive.stage {
        under_way: {
            waits_for: {
                divers: 1h
            }
            actions: {
                surface: {
                    on_press: POST /api/dives/one/{dive_id}/surface
                }
            }
        }
        surfaced: {
            ends: Ending.goal
        }
        called_off: {
            ends: Ending.stopped
        }
    }
}
",
    ),
    (
        "domains/diving/translations/en_gb.jadpo",
        r#"translations {
    dive_stage: {
        under_way: "Under water"
        surfaced: "Back up"
        called_off: "Called off"
    }
    water: {
        salt: "Salt"
        fresh: "Fresh"
    }
    see_dives: "Dives" {
        sort: "Sort by" {
            newest: "Newest"
            deepest: "Deepest"
            shallowest: "Shallowest"
            by_name: "Name"
        }
        chart: "How deep they went" {
            across: "Day"
            up: "Depth in metres"
        }
        each: "{site}" {
            show: {
                stage: "Stage"
                water: "Water"
                dived_on: "Day"
                metres: "Depth"
                note: "Note"
            }
        }
        none: "No dives yet."
    }
    see_divers: "Divers" {
        each: "{name}" {
            photo: "{name}"
        }
        none: "Nobody dives."
    }
    go_diving: {
        show: {
            stage: "Stage"
        }
        timeline: "What has happened"
        links: {
            same: "More on {site}"
            all: "Every dive"
        }
        stages: {
            under_way: "Under water" {
                actions: {
                    surface: "Everyone is up"
                }
            }
            surfaced: "Back from {site}"
            called_off: "Called off"
        }
    }
}
"#,
    ),
];

const DIVE: &str = "/dives/00000000-0000-4000-8000-000000000003";

fn page(path: &str) -> String {
    let (_dir, root) = project(FILES);
    let page = get_with(&root, path, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    assert_eq!(header(&page, "cache-control"), ["no-store"]);
    html
}

fn has(html: &str, parts: &[&str]) {
    for part in parts {
        assert!(html.contains(part), "no {part}\n{html}");
    }
}

#[test]
fn a_list_with_several_facts_is_a_table_its_headings_sort() {
    let html = page("/dives");
    has(
        &html,
        &[
            "<div class=\"records\"><table role=\"table\">",
            // No page orders by these.
            "<th role=\"columnheader\" scope=\"col\">Stage</th>",
            // What it is in already is said, and its heading turns the
            // other way where the page has both.
            "<th role=\"columnheader\" scope=\"col\" aria-sort=\"descending\"><a href=\"?_sort=newest\">Day</a></th>",
            "<th role=\"columnheader\" scope=\"col\" data-number><a href=\"?_sort=deepest\">Depth</a></th>",
            // A row is its first cell's.
            "<th role=\"rowheader\" scope=\"row\"><a href=\"/dives/00000000-0000-4000-8000-000000000001\">Kelp &lt;wall&gt;</a></th>",
            "<td role=\"cell\" data-name=\"Depth\" data-number>30</td>",
            // Nothing there is still a cell.
            "<td role=\"cell\" data-name=\"Note\"></td>",
            // An order no heading has stays where all of them are.
            "<a href=\"?_sort=by_name\">Name</a>",
            "<a data-headed href=\"?_sort=deepest\">Deepest</a>",
        ],
    );
    let (_dir, root) = project(FILES);
    let deepest = text(&get(&root, "/dives", Some("_sort=deepest")));
    has(
        &deepest,
        &["aria-sort=\"descending\"><a href=\"?_sort=shallowest\">Depth</a>"],
    );
    assert_eq!(deepest.matches("aria-sort=\"").count(), 1, "{deepest}");
    crate::page_quality::hold();
}

#[test]
fn a_stage_is_a_tag_coloured_by_how_it_ends() {
    has(
        &page("/dives"),
        &[
            "<span class=\"tag\" data-tone=\"goal\">Back up</span>",
            "<span class=\"tag\" data-tone=\"stopped\">Called off</span>",
            "<span class=\"tag\" data-tone=\"waits\">Under water</span>",
            // What isn't a stage has no colour to mean anything by.
            "<span class=\"tag\">Salt</span>",
        ],
    );
    has(
        &page(DIVE),
        &["<span class=\"tag\" data-tone=\"goal\">Back up</span>"],
    );
    crate::page_quality::hold();
}

#[test]
fn someone_with_no_picture_has_their_initials() {
    has(
        &page("/divers"),
        &["<span class=\"photo person\" aria-hidden=\"true\">AL</span>"],
    );
    crate::page_quality::hold();
}

#[test]
fn a_record_says_what_it_has_been_through_in_order() {
    let html = page(DIVE);
    has(
        &html,
        &[
            "<section class=\"timeline\"><h2>What has happened</h2><ol>",
            "<li data-tone=\"waits\"><span>Under water</span><time data-local datetime=\"2026-05-12T10:05:00Z\">",
            "<li data-tone=\"goal\" aria-current=\"step\"><span>Back up</span><time data-local datetime=\"2026-05-12T10:40:00Z\">",
            // Its times are written where its reader is.
            "<script src=\"/_jadpo/page-",
        ],
    );
    assert!(
        html.find("10:05:00Z") < html.find("10:40:00Z"),
        "the oldest first: {html}"
    );
    crate::page_quality::hold();
}

#[test]
fn a_journey_links_to_what_its_record_names() {
    let same = format!("<li><a href=\"{DIVE}\">More on ");
    has(
        &page(DIVE),
        &[&same, "<li><a href=\"/dives\">Every dive</a></li>"],
    );
    crate::page_quality::hold();
}

#[test]
fn a_list_s_numbers_are_a_chart_with_a_table_to_read() {
    has(
        &page("/dives"),
        &[
            "<figcaption>How deep they went</figcaption>",
            // By day, whatever order the list is in, and as far apart.
            "points=\"0.00,100.00 20.00,50.00 100.00,0.00\"",
            "<th scope=\"col\">Day</th><th scope=\"col\">Depth in metres</th>",
            "<th scope=\"row\">10 May 2026</th><td>0</td>",
        ],
    );
    crate::page_quality::hold();
}

#[test]
fn a_chart_across_a_clocks_own_time_is_a_line() {
    let at = |hour: u32, minute: u32| {
        format!(
            "dived_on: LocalTime {{\n                hour: {hour}\n                minute: {minute}\n                second: 0\n            }}"
        )
    };
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (from, to) in [
        (
            "    dived_on: CalendarDate\n",
            "    dived_on: LocalTime\n".to_string(),
        ),
        ("dived_on: CalendarDate(\"2026-05-20\")", at(14, 0)),
        ("dived_on: CalendarDate(\"2026-05-10\")", at(9, 0)),
        ("dived_on: CalendarDate(\"2026-05-12\")", at(10, 0)),
    ] {
        let mut held = files.iter_mut().filter(|(_, text)| text.contains(from));
        let (_, text) = held.next().unwrap_or_else(|| panic!("nothing has {from}"));
        *text = text.replacen(from, &to, 1);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    has(
        &text(&get_with(&root, "/dives", &[])),
        &[
            "points=\"0.00,100.00 20.00,50.00 100.00,0.00\"",
            "<th scope=\"row\">09:00</th><td>0</td>",
        ],
    );
    crate::page_quality::hold();
}
