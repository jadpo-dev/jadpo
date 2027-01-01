//! Area 22's boards, in the checker: a `board` in a domain's `pages/` folder
//! shows a card for each record a route returns, and offers on each only
//! what its stage allows.

use jadpo_db::Layout;

use crate::support;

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
        "domains/workshop/failures/repair_moved.jadpo",
        r#"/// It has moved on.
type RepairMoved = Failure {
    kind: FailureKind.conflict
    message: "This repair has moved on."
}
"#,
    ),
    (
        "domains/workshop/entities/repair.jadpo",
        r"use workshop/types { RepairStage }

/// A bicycle to mend.
entity Repair {
    id: Uuid
    stage: RepairStage

    lifecycle: {
        initial: {
            stage: RepairStage.waiting
        }
        transitions: {
            start: {
                when: stage == RepairStage.waiting
                set: {
                    stage: RepairStage.fixing
                }
            }
            finish: {
                when: stage == RepairStage.fixing
                set: {
                    stage: RepairStage.done
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
",
    ),
    (
        "domains/workshop/actions/start.jadpo",
        r"use workshop/entities { Repair, RepairNotFound }
use workshop/failures { RepairMoved }

/// Starts one.
action start(repair_id: Repair.id) fails RepairNotFound, RepairMoved -> Unit {
    attempt Repair.start(repair_id) {
        conflict: {
            Repair.start: RepairMoved
        }
    }
}
",
    ),
    (
        "domains/workshop/actions/finish.jadpo",
        r"use workshop/entities { Repair, RepairNotFound }
use workshop/failures { RepairMoved }

/// Finishes one.
action finish(repair_id: Repair.id) fails RepairNotFound, RepairMoved -> Unit {
    attempt Repair.finish(repair_id) {
        conflict: {
            Repair.finish: RepairMoved
        }
    }
}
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
    repair_moved: "This repair has moved on."
    repair_not_found: "We don't have that repair."
}
"#,
    ),
];

const BOARD: &str = "domains/workshop/pages/repair_board.jadpo";

/// The project's problems, once each `(file, from, to)` is changed.
fn with(changes: &[(&str, &str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (path, from, to) in changes {
        let held = files.iter_mut().find(|(held, _)| held == path);
        let (_, text) = held.expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

/// What changing the board is told, but for the words that then lack or
/// aren't needed.
#[track_caller]
fn one(from: &str, to: &str, rule: &str, message: &str) {
    let found: Vec<String> = with(&[(BOARD, from, to)])
        .into_iter()
        .filter(|problem| {
            !["translation.", "import."]
                .iter()
                .any(|part| problem.contains(part))
        })
        .collect();
    assert_eq!(found, [format!("{BOARD} {rule}: {message}")]);
}

#[test]
fn a_whole_board_has_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

#[test]
fn a_button_is_offered_only_where_it_can_work() {
    let start = "start\n            at: RepairStage.waiting\n";
    // At a stage its lifecycle can't leave that way, or at every stage.
    one(
        start,
        "start\n            at: [RepairStage.waiting, RepairStage.done]\n",
        "journey.button_stage",
        "`start` can never work at `done`",
    );
    one(
        start,
        "start\n",
        "journey.button_stage",
        "`start` can never work at `fixing` and `done`",
    );
    one(
        start,
        "start\n            at: RepairStage.wating\n",
        "journey.button_invalid",
        "`RepairStage` has no `wating`",
    );
    one(
        start,
        "start\n            at: RepairRow.stage\n",
        "journey.button_invalid",
        "`at:` isn't a stage",
    );
    one(
        "needs: RepairRow.tested",
        "needs: RepairRow.owner",
        "journey.button_invalid",
        "`needs:` isn't something the page can check",
    );
}

#[test]
fn cards_are_counted_and_ordered_by_what_the_route_returns() {
    one(
        "count: RepairRow.stage",
        "count: RepairRow.owner",
        "page.part_invalid",
        "`count:` isn't something cards can be counted by",
    );
    for by in [
        "RepairRow.parts asc",
        "PartRow.name asc",
        "RepairRow.due",
        "RepairRow.stage asc",
    ] {
        one(
            "due: [RepairRow.due asc]",
            &format!("due: [{by}]"),
            "page.part_invalid",
            "`due` isn't an order cards can be put in",
        );
    }
}

#[test]
fn a_board_says_where_each_card_is() {
    const ROW: &str = "domains/workshop/types/repair_row.jadpo";
    let placed = (
        ROW,
        "    tested: Bool\n",
        "    tested: Bool\n    bench: Point?\n",
    );
    let map = |of: &str| format!("    map: {of}\n    rows: RepairRow.parts\n");
    let mapped = map("RepairRow.bench");
    let mut found = with(&[placed, (BOARD, "    rows: RepairRow.parts\n", &mapped)]);
    // Its action doesn't say where yet, which isn't what this is about.
    found.retain(|problem| problem.starts_with(BOARD));
    assert_eq!(found, Vec::<String>::new());
    one(
        "    rows: RepairRow.parts\n",
        &map("RepairRow.tested"),
        "page.part_invalid",
        "`map:` isn't a place the page is given",
    );
    // A card's own rows have no room for one.
    one(
        "    each: {\n",
        "    each: {\n        map: PartRow.name\n",
        "journey.item_invalid",
        "A list's `each:` doesn't take `map`",
    );
}

#[test]
fn a_board_needs_a_list_and_says_what_it_does_not_take() {
    one(
        "    show: [stage, due]\n",
        "    show: [stage, due]\n    only: [Admin]\n",
        "journey.item_invalid",
        "A board doesn't take `only`",
    );
    one(
        "    rows: RepairRow.parts\n",
        "",
        "page.part_invalid",
        "`each:` is about a card's own rows, and there are none",
    );
}

#[test]
fn every_word_a_board_shows_is_asked_for() {
    let words = "domains/workshop/translations/en_gb.jadpo";
    for (from, key) in [
        ("        all: \"All\"\n", "repair_board.all"),
        ("        none: \"Nothing to mend.\"\n", "repair_board.none"),
        (
            "            owner: \"Owner, Z to A\"\n",
            "repair_board.sort.owner",
        ),
    ] {
        let found = with(&[(words, from, "")]);
        assert!(found.len() == 1 && found[0].contains(key), "{found:?}");
    }
}

/// `refresh_on:` names a `WEBSOCKET` route that sends something, whose path
/// the page's address can fill.
#[test]
fn a_page_listens_only_where_something_is_sent() {
    const RULE: &str = "journey.route_invalid";
    let from = "refresh_on: WEBSOCKET /api/live/workshop";
    for (to, message) in [
        (
            "refresh_on: GET /api/repairs",
            "`refresh_on:` listens for messages, and `GET` sends none",
        ),
        (
            "refresh_on: WEBSOCKET /api/live/worksop",
            "The app has no route `WEBSOCKET /api/live/worksop`",
        ),
        ("refresh_on: true", "`refresh_on:` doesn't name a route"),
    ] {
        one(from, to, RULE, message);
    }
    one(
        "load: GET /api/repairs",
        "load: WEBSOCKET /api/live/workshop",
        RULE,
        "`load:` reads once, and `WEBSOCKET` stays open",
    );
    one(
        "on_press: POST /api/repairs/{repair_id}/start",
        "on_press: WEBSOCKET /api/live/workshop",
        RULE,
        "`on_press:` sends one request, and `WEBSOCKET` stays open",
    );

    let live = "domains/workshop/routes/api_live.jadpo";
    let told = with(&[
        (
            live,
            "use workshop/channels { WorkshopChanged }",
            "use workshop/entities { Repair }\nuse workshop/channels { WorkshopChanged }",
        ),
        (
            live,
            "WEBSOCKET /workshop",
            "WEBSOCKET /workshop/{repair_id: Repair.id}",
        ),
        (
            BOARD,
            from,
            "refresh_on: WEBSOCKET /api/live/workshop/{repair_id}",
        ),
    ]);
    assert_eq!(
        told,
        [format!(
            "{BOARD} {RULE}: Nothing gives `refresh_on:` its `{repair}`",
            repair = "{repair_id}"
        )]
    );
}

/// `keep_offline:` is a yes or no, and never with a page to go to.
#[test]
fn a_press_is_kept_only_where_it_stays_on_its_page() {
    const RULE: &str = "journey.button_invalid";
    let from = "start\n            at: RepairStage.waiting\n";
    let held = |more: &str| format!("{from}            {more}\n");
    assert_eq!(
        with(&[(BOARD, from, &held("keep_offline: true"))]),
        Vec::<String>::new()
    );
    one(
        from,
        &held("keep_offline: soon"),
        RULE,
        "`keep_offline:` is `true` or `false`",
    );
    one(
        from,
        &held("keep_offline: true\n            goes_to: /workshop"),
        RULE,
        "`start` is kept for later, and `goes_to:` leaves the page",
    );
}

/// `show_at_once:` says which fields change and what each becomes, or that the
/// row goes.
#[test]
fn what_is_shown_at_once_is_what_the_route_returns() {
    const RULE: &str = "journey.button_invalid";
    let start = "start\n            at: RepairStage.waiting\n";
    let card = |more: &str| format!("{start}            show_at_once: {more}\n");
    let fit = "button: Button.secondary\n";
    let row = |more: &str| format!("{fit}                show_at_once: {more}\n");
    for good in [
        "{ stage: RepairStage.fixing }",
        "{ stage: RepairStage.fixing\ndue: none\ntested: true }",
        "{ tested: false }\n            keep_offline: true",
        "Row.gone",
    ] {
        assert_eq!(with(&[(BOARD, start, &card(good))]), Vec::<String>::new());
    }
    for good in ["{ fitted: true }", "Row.gone"] {
        assert_eq!(with(&[(BOARD, fit, &row(good))]), Vec::<String>::new());
    }
    for (bad, message) in [
        ("{ stag: RepairStage.fixing }", "`RepairRow` has no `stag`"),
        (
            "{ stage: RepairStage.fixing\nstage: RepairStage.fixing }",
            "`stage` is given twice",
        ),
        (
            "{ stage: RepairStage.lost }",
            "`stage` can't become this at once",
        ),
        ("{ stage: none }", "`stage` can't become this at once"),
        ("{ tested: none }", "`tested` can't become this at once"),
        ("{ owner: \"Bo\" }", "`owner` can't become this at once"),
        ("{ due: true }", "`due` can't become this at once"),
        // Starting one never finishes it.
        (
            "{ stage: RepairStage.done }",
            "`start` never makes it `done`",
        ),
        ("true", "`show_at_once:` doesn't say what changes"),
        ("{}", "`show_at_once:` doesn't say what changes"),
        (
            "{ tested: true }\n            goes_to: /workshop",
            "`start` shows its result at once, and has `goes_to:`",
        ),
    ] {
        one(start, &card(bad), RULE, message);
    }
    // A part's own fields, not its card's.
    one(
        fit,
        &row("{ stage: RepairStage.done }"),
        RULE,
        "`PartRow` has no `stage`",
    );
}
