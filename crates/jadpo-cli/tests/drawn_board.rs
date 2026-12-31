//! Boards (area 22, "Boards"; chunk PG9), used as a browser with no script
//! does. The routes here read no store.

use crate::drawn_forms::{at, filled, has, posted};
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r"application {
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
",
    ),
    (
        "domains/workshop/types/repair_stage.jadpo",
        r"/// Where a repair is.
type RepairStage = Enum {
    waiting
    fixing
    done
}
",
    ),
    (
        "domains/workshop/entities/part.jadpo",
        r"/// Something a repair needs.
entity Part {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/workshop/types/part_row.jadpo",
        r"use workshop/entities { Part }

/// A part on a card.
type PartRow = Output {
    id: Part.id
    name: Text
    fitted: Bool
}
",
    ),
    (
        "domains/workshop/types/repair_row.jadpo",
        r"use workshop/entities { Repair }
use workshop/types { PartRow, RepairStage }

/// A repair on the board.
type RepairRow = Output {
    id: Repair.id
    owner: Text
    stage: RepairStage
    due: CalendarDate?
    tested: Bool
    parts: List<PartRow>
}
",
    ),
    (
        "domains/workshop/entities/repair.jadpo",
        r"/// A bicycle to mend.
entity Repair {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/workshop/actions/start.jadpo",
        r"use workshop/entities { Repair }

/// Starts one.
action start(repair_id: Repair.id) -> Unit {}
",
    ),
    (
        "domains/workshop/actions/finish.jadpo",
        r"use workshop/entities { Repair }

/// Finishes one.
action finish(repair_id: Repair.id) -> Unit {}
",
    ),
    (
        "domains/workshop/routes/api_repairs.jadpo",
        r"use workshop/actions { finish, fit_part, list_repairs, start }
use workshop/entities { Part, Repair }
use workshop/types { RepairRow }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// Every repair.
    GET / {
        authentication: RouteAuthentication.none
        output: List<RepairRow>
        run: list_repairs()
    }

    /// Starts one.
    POST /{repair_id: Repair.id}/start {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: start(repair_id)
    }

    /// Finishes one.
    POST /{repair_id: Repair.id}/finish {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: finish(repair_id)
    }

    /// Fits a part.
    POST /{repair_id: Repair.id}/parts/{part_id: Part.id}/fit {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: fit_part(repair_id, part_id)
    }
}
",
    ),
    (
        "domains/workshop/actions/list_repairs.jadpo",
        r#"use workshop/entities { Part, Repair }
use workshop/types { PartRow, RepairRow, RepairStage }

/// Every repair.
action list_repairs() -> List<RepairRow> {
    return [
        RepairRow {
            id: Repair.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
            owner: "Ada <A>"
            stage: RepairStage.waiting
            due: CalendarDate("2027-03-02")
            tested: false
            parts: [
                PartRow {
                    id: Part.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
                    name: "Chain"
                    fitted: false
                },
                PartRow {
                    id: Part.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
                    name: "Bell"
                    fitted: true
                }
            ]
        },
        RepairRow {
            id: Repair.id(Uuid("00000000-0000-4000-8000-0000000000b2"))
            owner: "Bo"
            stage: RepairStage.fixing
            due: none
            tested: false
            parts: [
                PartRow {
                    id: Part.id(Uuid("00000000-0000-4000-8000-0000000000a3"))
                    name: "Tyre"
                    fitted: false
                }
            ]
        },
        RepairRow {
            id: Repair.id(Uuid("00000000-0000-4000-8000-0000000000b3"))
            owner: "Cy"
            stage: RepairStage.waiting
            due: CalendarDate("2027-03-01")
            tested: false
            parts: []
        },
        RepairRow {
            id: Repair.id(Uuid("00000000-0000-4000-8000-0000000000b4"))
            owner: "Di"
            stage: RepairStage.fixing
            due: CalendarDate("2027-03-04")
            tested: true
            parts: [
                PartRow {
                    id: Part.id(Uuid("00000000-0000-4000-8000-0000000000a4"))
                    name: "Tube"
                    fitted: true
                }
            ]
        }
    ]
}
"#,
    ),
    (
        "domains/workshop/actions/fit_part.jadpo",
        r"use workshop/entities { Part, Repair }

/// Fits a part.
action fit_part(repair_id: Repair.id, part_id: Part.id) -> Unit {}
",
    ),
    (
        "policy.jadpo",
        r"use workshop

policy {
    actions: {
        workshop.finish: [Access.public]
        workshop.fit_part: [Access.public]
        workshop.list_repairs: [Access.public]
        workshop.start: [Access.public]
    }
    channels: {
        workshop.WorkshopChanged: [Access.public]
    }
}
",
    ),
    (
        "domains/workshop/channels/workshop_changed.jadpo",
        r"use workshop/types { RepairMark }

/// Something on the board has changed.
type WorkshopChanged = Channel {
    message: RepairMark
}
",
    ),
    (
        "domains/workshop/types/repair_mark.jadpo",
        r"use workshop/entities { Repair }

/// The repair that changed.
type RepairMark = Output {
    id: Repair.id
}
",
    ),
    (
        "domains/workshop/routes/api_live.jadpo",
        r"use workshop/channels { WorkshopChanged }

/// What is happening in the workshop.
routes ApiLive {
    prefix: /api/live

    /// Hears each change.
    WEBSOCKET /workshop {
        authentication: RouteAuthentication.none
        subscribe: WorkshopChanged
    }
}
",
    ),
    (
        "domains/workshop/pages/repair_board.jadpo",
        r"use workshop/types { RepairRow, RepairStage }

/// What the workshop has to mend.
board RepairBoard {
    path: /workshop
    load: GET /api/repairs
    refresh_on: WEBSOCKET /api/live/workshop
    count: RepairRow.stage
    sort: {
        due: [RepairRow.due asc]
        owner: [RepairRow.owner desc]
    }
    show: [stage, due]
    rows: RepairRow.parts
    each: {
        show: [fitted]
        actions: {
            fit: {
                on_press: POST /api/repairs/{repair_id}/parts/{part_id}/fit
                at: RepairStage.fixing
                button: Button.secondary
            }
        }
    }
    actions: {
        start: {
            on_press: POST /api/repairs/{repair_id}/start
            at: RepairStage.waiting
            keep_offline: true
        }
        finish: {
            on_press: POST /api/repairs/{repair_id}/finish
            at: RepairStage.fixing
            needs: RepairRow.tested
        }
    }
}
",
    ),
    (
        "domains/workshop/translations/en_gb.jadpo",
        r#"translations {
    repair_board: "Repairs" {
        all: "All"
        sort: "Sort by" {
            due: "Due first"
            owner: "Owner, Z to A"
        }
        card: "{owner}'s bicycle"
        show: {
            stage: "Stage"
            due: "Due"
        }
        each: "{name}" {
            show: {
                fitted: "Fitted"
            }
            actions: {
                fit: "Fit the {name}"
            }
        }
        actions: {
            start: "Start"
            finish: "Finish" {
                needs: "Test it first."
            }
        }
        none: "Nothing to mend."
    }
    repair_stage: {
        waiting: "Waiting"
        fixing: "Being fixed"
        done: "Done"
    }
}
"#,
    ),
];

/// The card of `html` about `owner`.
fn card<'h>(html: &'h str, owner: &str) -> &'h str {
    let (_, cards) = html.split_once("<ul class=\"board\">").expect("cards");
    cards
        .split("<li><h2")
        .filter_map(|card| Some(card.split_once('>')?.1))
        .find(|card| {
            card.starts_with(&format!("{owner}'s bicycle"))
                || card.starts_with(&format!("{owner}&#39;s bicycle"))
        })
        .unwrap_or_else(|| panic!("no card {owner}: {html}"))
}

/// The owners of the cards `html` shows, in its order.
fn owners(html: &str) -> Vec<String> {
    html.split("<li><h2")
        .skip(1)
        .filter_map(|card| Some(card.split_once('>')?.1))
        .map(|card| {
            card.chars()
                .take_while(|c| *c != '\'' && *c != '&')
                .collect()
        })
        .map(|owner: String| owner.trim().to_string())
        .collect()
}

#[test]
fn a_board_counts_sorts_and_acts_on_its_cards() {
    let (_dir, root) = project(FILES);
    let open = |to: &str| {
        at(
            &get_with(&root, to, &[("host", "spokes.test")]),
            200,
            "Repairs",
        )
    };
    let html = open("/workshop");
    // Soonest first, with the one that has no date last.
    assert_eq!(owners(&html), ["Cy", "Ada", "Di", "Bo"]);
    has(
        &html,
        &[
            "<a href=\"?\" aria-current=\"true\">All <span>4</span></a>",
            "<a href=\"?_only=waiting\">Waiting <span>2</span></a>",
            "<a href=\"?_only=done\">Done <span>0</span></a>",
            "<a href=\"?_sort=due\" aria-current=\"true\">Due first</a>",
        ],
    );

    // It listens for changes, and its buttons are sent without leaving it.
    has(
        &html,
        &[
            "<main data-press data-start=\"live\" data-live=\"/api/live/workshop\">",
            "<script src=\"/_jadpo/page-",
        ],
    );

    // Only what can be done at its stage is offered.
    let ada = card(&html, "Ada &lt;A&gt;");
    has(
        ada,
        &[
            "<form method=\"post\" data-keep>",
            ">Start</button>",
            "<dt>Fitted</dt>",
        ],
    );
    assert!(
        !ada.contains(">Finish<") && !ada.contains("Fit the"),
        "{ada}"
    );
    let bo = card(&html, "Bo");
    has(bo, &["Test it first.", ">Fit the Tyre</button>"]);
    assert!(!bo.contains(">Start<"), "{bo}");
    assert!(!card(&html, "Di").contains("Test it first."));
    // A card with no parts says nothing of them.
    assert!(!card(&html, "Cy").contains("class=\"rows\""));
    for start in [" id=\"", "name=\"_key\" value=\""] {
        let every = html.split(start).skip(1);
        let mut found: Vec<&str> = every.filter_map(|rest| rest.split('"').next()).collect();
        let count = found.len();
        found.sort_unstable();
        found.dedup();
        assert_eq!(count, found.len(), "{start}: {html}");
    }

    // What was picked is in the address, and each link keeps the other.
    let picked = open("/workshop?_only=fixing&_sort=owner");
    assert_eq!(owners(&picked), ["Di", "Bo"]);
    has(
        &picked,
        &[
            "Waiting <span>2</span>",
            "<a href=\"?_only=fixing&amp;_sort=owner\" aria-current=\"true\">Being fixed",
            "<a href=\"?_only=fixing&amp;_sort=due\">Due first</a>",
        ],
    );
    assert!(open("/workshop?_only=done").contains("Nothing to mend."));
    // What the board doesn't have is ignored.
    assert_eq!(owners(&open("/workshop?_only=lost&_sort=lost")).len(), 4);

    // A part's button says which part, and its card says which repair.
    let to = "/workshop?_only=fixing&_sort=owner";
    let tyre = card(&picked, "Bo");
    let (before, _) = tyre.split_once(">Fit the Tyre<").expect("the button");
    has(
        before,
        &[
            "name=\"_row.repair_id\" value=\"00000000-0000-4000-8000-0000000000b2\"",
            "name=\"_row.part_id\" value=\"00000000-0000-4000-8000-0000000000a3\"",
        ],
    );
    for (html, press) in [
        (before, "each.fit"),
        (tyre.rsplit_once("<form").expect("a form").1, "card.finish"),
    ] {
        let mut fields = filled(html);
        fields.push(("_press".to_string(), press.to_string()));
        let sent = posted(&root, to, &fields);
        assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
        // Back to the board as it was.
        let back = sent.headers.iter().find(|(name, _)| name == "location");
        assert_eq!(back.map(|(_, to)| to.as_str()), Some(to));
    }
    let nameless = [("_press".to_string(), "card.start".to_string())];
    assert_eq!(posted(&root, to, &nameless).status, 400);
    crate::page_quality::hold();
}

/// Each button that shows its result straight away has it drawn ahead, for the
/// page's script to put there.
#[test]
fn what_a_press_will_do_is_drawn_ahead() {
    let mut files = FILES.to_vec();
    let board = files.iter_mut().find(|(path, _)| path.contains("/pages/"));
    let (_, text) = board.expect("the board");
    let changed = text
        .replace(
            "keep_offline: true",
            "show_at_once: { stage: RepairStage.fixing\ndue: none }",
        )
        .replace("button: Button.secondary", "show_at_once: { fitted: true }")
        .replace(
            "needs: RepairRow.tested",
            "needs: RepairRow.tested
            show_at_once: Row.gone",
        );
    *text = &changed;
    let (_dir, root) = project(&files);
    let sent = get_with(&root, "/workshop", &[("host", "spokes.test")]);
    let html = at(&sent, 200, "Repairs");
    let ahead = |card: &str, press: &str| -> Vec<String> {
        card.split(&format!("<template data-then=\"{press}\">"))
            .skip(1)
            .map(|rest| {
                rest.split_once("</template>")
                    .expect("its end")
                    .0
                    .to_string()
            })
            .collect()
    };

    // A card with what is drawn ahead for it, which holds a card too.
    let card = |owner: &str| -> String {
        html.split("</li><li><h2")
            .find(|card| card.contains(&format!("{owner}&#39;s bicycle")))
            .unwrap_or_else(|| panic!("no card {owner}: {html}"))
            .to_string()
    };

    // As it will be once started, with the buttons that has.
    let ada = &card("Ada &lt;A&gt;");
    has(ada, &["<form method=\"post\" data-now>", "<dt>Due</dt>"]);
    let [then] = &ahead(ada, "card.start")[..] else {
        panic!("{ada}")
    };
    assert!(
        then.starts_with("<li><h2") && then.ends_with("</li>"),
        "{then}"
    );
    has(
        then,
        &["Being fixed", ">Finish</button>", ">Fit the Chain</button>"],
    );
    assert!(
        !then.contains(">Start<") && !then.contains("<dt>Due</dt>") && !then.contains("<template"),
        "{then}"
    );
    // Only what is offered is drawn ahead.
    assert!(ahead(ada, "card.finish").is_empty() && ahead(ada, "each.fit").is_empty());

    let bo = &card("Bo");
    assert!(ahead(bo, "card.finish").is_empty(), "it isn't tested: {bo}");
    assert_eq!(ahead(&card("Di"), "card.finish"), [""]);
    let [then] = &ahead(bo, "each.fit")[..] else {
        panic!("{bo}")
    };
    has(then, &["Tyre", "<dd>Yes</dd>"]);
    assert!(!html.contains("data-keep"), "{html}");
    crate::page_quality::hold();
}
