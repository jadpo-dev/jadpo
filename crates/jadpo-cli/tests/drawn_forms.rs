//! A journey's form (area 22, "Forms"; chunk PG6b), filled in one step at a
//! time as a browser with no script fills it in: mistakes are said beside
//! the answers they are about, what was answered is kept, and nothing is
//! sent until every answer has been looked over. The routes here run
//! actions that read no store, so nothing is live; `drawn_people.rs` sends
//! one on every host.

use std::path::Path;

use jadpo_runtime::http::Response;

use crate::served_openapi::{get_with, posted_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    display_name: \"Spokes\"\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb, Locale.en_us]\n}\n",
    ),
    (
        "domains/repairs/types/repair_stage.jadpo",
        "/// Where a repair is.\ntype RepairStage = Enum {\n    booked\n    mended\n}\n",
    ),
    (
        "domains/repairs/types/bicycle_kind.jadpo",
        "/// What sort of bicycle it is.\ntype BicycleKind = Enum {\n    road\n    folding\n}\n",
    ),
    (
        "domains/repairs/entities/mechanic.jadpo",
        "/// Someone who mends bicycles.\nentity Mechanic {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/repairs/entities/repair.jadpo",
        "use repairs/types { RepairStage }\n\n/// A bicycle left to be mended.\nentity Repair {\n    id: Uuid\n    stage: RepairStage\n\n    lifecycle: {\n        initial: {\n            stage: RepairStage.booked\n        }\n        transitions: {\n            finish: {\n                when: stage == RepairStage.booked\n                set: {\n                    stage: RepairStage.mended\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/repairs/failures/mechanic_busy.jadpo",
        "/// The mechanic has no room this week.\ntype MechanicBusy = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/repairs/failures/price_refused.jadpo",
        "/// Nobody mends a bicycle for that.\ntype PriceRefused = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/repairs/failures/workshop_shut.jadpo",
        "/// Nobody is there to answer.\ntype WorkshopShut = Failure {\n    kind: FailureKind.unavailable\n}\n",
    ),
    (
        "domains/repairs/types/book_repair_input.jadpo",
        r"use repairs/entities { Mechanic }
use repairs/types { BicycleKind }

/// What the bicycle is called.
type BicycleName = Text {
    min_length: 2
    max_length: 40
}

/// What is wrong with it.
type FaultStory = Text {
    max_length: 2000
}

/// What someone sends to book a repair.
type BookRepairInput = Input {
    bicycle: BicycleName
    kind: BicycleKind
    story: FaultStory {
        optional: true
    }
    wheels: Int {
        min: 1
        max: 3
    }
    email: Email
    needed_on: CalendarDate {
        optional: true
    }
    collect: Bool
    mechanic_id: Mechanic.id
}
",
    ),
    (
        "domains/repairs/types/quote_input.jadpo",
        "/// What the workshop asks for the work.\ntype QuoteInput = Input {\n    hours: Int {\n        min: 1\n    }\n}\n",
    ),
    (
        "domains/repairs/types/repair_view.jadpo",
        "use repairs/entities { Repair }\nuse repairs/types { RepairStage }\n\n/// A repair as its owner sees it.\ntype RepairView = Output {\n    id: Repair.id\n    bicycle: Text\n    stage: RepairStage\n}\n",
    ),
    (
        "domains/repairs/types/mechanic_view.jadpo",
        "use repairs/entities { Mechanic }\n\n/// A mechanic to choose.\ntype MechanicView = Output {\n    id: Mechanic.id\n    name: Text\n    fee: Money\n    places: Int\n}\n",
    ),
    (
        "domains/repairs/actions/show_repair.jadpo",
        "use repairs/entities { Repair }\nuse repairs/types { RepairStage, RepairView }\n\n/// One repair.\naction show_repair(repair_id: Repair.id) -> RepairView {\n    return RepairView {\n        id: repair_id\n        bicycle: \"Red racer\"\n        stage: RepairStage.booked\n    }\n}\n",
    ),
    (
        "domains/repairs/actions/list_mechanics.jadpo",
        r#"use repairs/entities { Mechanic }
use repairs/types { MechanicView }

/// Every mechanic.
action list_mechanics() -> List<MechanicView> {
    return [
        MechanicView {
            id: Mechanic.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
            name: "Sam <Spanner>"
            fee: money.from_minor(1250, Currency.gbp)
            places: 2
        },
        MechanicView {
            id: Mechanic.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
            name: "Kit"
            fee: money.from_minor(900, Currency.gbp)
            places: 0
        },
        MechanicView {
            id: Mechanic.id(Uuid("00000000-0000-4000-8000-0000000000a3"))
            name: "Jo"
            fee: money.from_minor(1000, Currency.gbp)
            places: 1
        }
    ]
}
"#,
    ),
    (
        "domains/repairs/actions/book_repair.jadpo",
        r#"use repairs/entities { Repair }
use repairs/types { BookRepairInput, RepairStage, RepairView }
use repairs/failures { MechanicBusy, WorkshopShut }

/// Books a repair.
action book_repair(input: BookRepairInput) fails MechanicBusy, WorkshopShut -> RepairView {
    if (input.mechanic_id == Uuid("00000000-0000-4000-8000-0000000000a3")) {
        reject MechanicBusy
    }
    if (input.wheels == 3) {
        reject WorkshopShut
    }
    return RepairView {
        id: Repair.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
        bicycle: "Red racer"
        stage: RepairStage.booked
    }
}
"#,
    ),
    (
        "domains/repairs/actions/quote_repair.jadpo",
        "use repairs/entities { Repair }\nuse repairs/failures { PriceRefused }\nuse repairs/types { QuoteInput }\n\n/// Says how long it will take.\naction quote_repair(repair_id: Repair.id, input: QuoteInput) fails PriceRefused {\n    if (input.hours > 40) {\n        reject PriceRefused\n    }\n}\n",
    ),
    (
        "domains/repairs/routes/api_repairs.jadpo",
        r"use repairs/entities { Repair }
use repairs/types { BookRepairInput, MechanicView, QuoteInput, RepairView }
use repairs/actions { book_repair, list_mechanics, quote_repair, show_repair }

/// Repairs.
routes ApiRepairs {
    prefix: /api/repairs

    /// Who can mend it.
    GET /mechanics {
        authentication: RouteAuthentication.none
        output: List<MechanicView>
        run: list_mechanics()
    }

    /// Books one.
    POST / {
        authentication: RouteAuthentication.none
        input: BookRepairInput
        output: RepairView
        run: book_repair(input)
    }

    /// One repair.
    GET /{repair_id: Repair.id} {
        authentication: RouteAuthentication.none
        output: RepairView
        run: show_repair(repair_id)
    }

    /// Says how long it will take.
    POST /{repair_id: Repair.id}/quote {
        authentication: RouteAuthentication.none
        input: QuoteInput
        status: SuccessStatus.no_content
        run: quote_repair(repair_id, input)
    }
}
",
    ),
    (
        "domains/repairs/journeys/follow_repair.jadpo",
        r"use repairs/entities { Repair }
use repairs/types { MechanicView }

/// Someone books a repair and collects their bicycle.
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, kind, story, wheels]
            }
            who: {
                fields: {
                    mechanic_id: {
                        from: GET /api/repairs/mechanics
                        name: MechanicView.name
                        price: MechanicView.fee
                        left: MechanicView.places
                    }
                }
            }
            you: {
                fields: [email, needed_on, collect]
            }
        }
        if_refused: {
            MechanicBusy: {
                back_to: mechanic_id
            }
        }
    }

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
            actions: {
                quote: {
                    on_press: POST /api/repairs/{repair_id}/quote
                    fields: [hours]
                    if_refused: {
                        PriceRefused: {
                            back_to: hours
                        }
                    }
                }
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
",
    ),
    (
        "domains/repairs/translations/en_gb.jadpo",
        r#"translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs mending?" {
                    say: "Tell us about the bicycle."
                    fields: {
                        bicycle: "What do you call it?"
                        kind: "What sort is it?"
                        story: "What's wrong? (optional)" {
                            hint: "Such as where it rattles."
                        }
                        wheels: "How many wheels?"
                    }
                }
                who: "Who should mend it?" {
                    fields: {
                        mechanic_id: "Mechanic" {
                            none: "Nobody is free this week."
                            left: {
                                some: "{places} places left"
                                none: "Full"
                            }
                        }
                    }
                }
                you: "About you" {
                    fields: {
                        email: "Your email"
                        needed_on: "When do you need it? (optional)"
                        collect: "Shall we collect it?"
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending {bicycle}" {
                actions: {
                    quote: "Send the quote" {
                        fields: {
                            hours: "Hours of work"
                        }
                    }
                }
            }
            mended: "Ready to ride"
        }
    }
    bicycle_kind: {
        road: "Road"
        folding: "Folding"
    }
    mechanic_busy: "That mechanic has no room this week."
    price_refused: "That's more than a new bicycle."
    workshop_shut: "The workshop is shut."
}
"#,
    ),
    (
        "domains/repairs/translations/en_us.jadpo",
        r#"translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs fixing?" {
                    say: "Tell us about the bicycle."
                    fields: {
                        bicycle: "What do you call it?"
                        kind: "What sort is it?"
                        story: "What's wrong? (optional)" {
                            hint: "Such as where it rattles."
                        }
                        wheels: "How many wheels?"
                    }
                }
                who: "Who should mend it?" {
                    fields: {
                        mechanic_id: "Mechanic" {
                            none: "Nobody is free this week."
                            left: {
                                some: "{places} places left"
                                none: "Full"
                            }
                        }
                    }
                }
                you: "About you" {
                    fields: {
                        email: "Your email"
                        needed_on: "When do you need it? (optional)"
                        collect: "Shall we collect it?"
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending {bicycle}" {
                actions: {
                    quote: "Send the quote" {
                        fields: {
                            hours: "Hours of work"
                        }
                    }
                }
            }
            mended: "Ready to ride"
        }
    }
    bicycle_kind: {
        road: "Road"
        folding: "Folding"
    }
    mechanic_busy: "That mechanic has no room this week."
    price_refused: "That's more than a new bicycle."
    workshop_shut: "The workshop is shut."
}
"#,
    ),
    (
        "policy.jadpo",
        "use repairs\n\npolicy {\n    actions: {\n        repairs.book_repair: [Access.public]\n        repairs.list_mechanics: [Access.public]\n        repairs.quote_repair: [Access.public]\n        repairs.show_repair: [Access.public]\n    }\n}\n",
    ),
];

const SAM: &str = "00000000-0000-4000-8000-0000000000a1";
const KIT: &str = "00000000-0000-4000-8000-0000000000a2";
const JO: &str = "00000000-0000-4000-8000-0000000000a3";

fn text(response: &Response) -> String {
    String::from_utf8(response.body.clone()).expect("text")
}

/// What a browser reads `html` as.
fn read(html: &str) -> String {
    [
        ("&quot;", "\""),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ]
    .iter()
    .fold(html.to_string(), |text, (from, to)| text.replace(from, to))
}

/// Everything a browser would send of `html`'s form but its buttons: what
/// is hidden, typed and chosen.
pub(crate) fn filled(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for tag in html.split("<input ").skip(1) {
        let tag = tag.split_once('>').map_or(tag, |(tag, _)| tag);
        let value = |name: &str| {
            tag.split_once(&format!("{name}=\""))
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(value, _)| read(value))
        };
        let picks = ["type=\"radio\"", "type=\"checkbox\""];
        if picks.iter().any(|kind| tag.contains(kind)) && !tag.contains(" checked") {
            continue;
        }
        if let (Some(name), Some(held)) =
            (value(" name").or_else(|| value("name")), value(" value"))
        {
            out.push((name, held));
        }
    }
    for area in html.split("<textarea ").skip(1) {
        let name = area
            .split("name=\"")
            .nth(1)
            .and_then(|n| n.split('"').next());
        let held = area
            .split_once(">\n")
            .and_then(|(_, rest)| rest.split_once("</textarea>"));
        if let (Some(name), Some((held, _))) = (name, held) {
            out.push((name.to_string(), read(held).replace('\n', "\r\n")));
        }
    }
    out
}

/// Posts `html`'s form with each of `answers` filled in, by the button `go`.
fn sent(root: &Path, html: &str, answers: &[(&str, &str)], go: &str) -> Response {
    sent_to(root, "/repairs", html, answers, go)
}

pub(crate) fn sent_to(
    root: &Path,
    path: &str,
    html: &str,
    answers: &[(&str, &str)],
    go: &str,
) -> Response {
    let mut fields = filled(html);
    for (name, value) in answers {
        fields.retain(|(held, _)| held != name);
        fields.push(((*name).to_string(), (*value).to_string()));
    }
    fields.push(("_go".to_string(), go.to_string()));
    posted(root, path, &fields)
}

pub(crate) fn posted(root: &Path, path: &str, fields: &[(String, String)]) -> Response {
    let body: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{name}={}", escaped(value)))
        .collect();
    posted_with(
        root,
        path,
        &[
            ("host", "spokes.test"),
            ("origin", "http://spokes.test"),
            ("content-type", "application/x-www-form-urlencoded"),
        ],
        &body.join("&"),
    )
}

pub(crate) fn escaped(text: &str) -> String {
    text.bytes().map(|byte| format!("%{byte:02X}")).collect()
}

fn heading(html: &str) -> &str {
    html.split_once("<h1>")
        .and_then(|(_, rest)| rest.split_once("</h1>"))
        .map_or_else(|| panic!("no heading: {html}"), |(heading, _)| heading)
}

/// `response`'s page, which has this status and heading.
pub(crate) fn at(response: &Response, status: u16, title: &str) -> String {
    let html = text(response);
    assert_eq!((response.status, heading(&html)), (status, title), "{html}");
    html
}

pub(crate) fn has(html: &str, wanted: &[&str]) {
    for wanted in wanted {
        assert!(html.contains(wanted), "{wanted}\n{html}");
    }
}

const BICYCLE: [(&str, &str); 4] = [
    ("bicycle", " Red <racer> "),
    ("kind", "folding"),
    ("story", "It rattles.\r\nIt squeaks."),
    ("wheels", "2"),
];

const YOU: [(&str, &str); 3] = [
    ("email", "ann@example.com"),
    ("needed_on", "2026-12-03"),
    ("collect", "yes"),
];

#[test]
fn a_form_is_filled_in_one_step_at_a_time() {
    let (_dir, root) = project(FILES);

    let opened = get_with(&root, "/repairs", &[]);
    let first = at(&opened, 200, "What needs mending?");
    assert_eq!(opened.route.as_deref(), Some("GET /repairs"));
    let header = |name: &str| {
        let found = opened.headers.iter().find(|(held, _)| held == name);
        found.map(|(_, value)| value.as_str())
    };
    // The browser's own Back button works, and no other cache keeps it.
    assert_eq!(header("cache-control"), Some("private, no-cache"));
    assert!(header("content-security-policy").is_some());
    has(
        &first,
        &[
            "<main><p class=\"step\">Step 1 of 3</p><progress value=\"1\" max=\"3\" aria-hidden=\"true\"></progress><h1>",
            "</h1><p>Tell us about the bicycle.</p>",
            "<label for=\"bicycle\">What do you call it?</label>",
            "<legend>What sort is it?</legend>",
            "name=\"kind\" value=\"folding\"><label for=\"kind-1\">Folding</label>",
            "<p class=\"hint\" id=\"story-hint\">Such as where it rattles.</p><textarea id=\"story\"",
            "name=\"wheels\" type=\"text\" inputmode=\"numeric\"",
            ">Continue</button>",
        ],
    );
    assert!(!first.contains("value=\"back\""), "{first}");

    // Each mistake is beside its answer, and what was typed is kept.
    let wrong = [
        ("bicycle", "R"),
        ("wheels", "two"),
        ("story", "It <rattles>"),
    ];
    let html = at(
        &sent(&root, &first, &wrong, "next"),
        422,
        "What needs mending?",
    );
    has(
        &html,
        &[
            "role=\"alert\">Check your answers</p>",
            "<p class=\"wrong\" id=\"bicycle-wrong\">Use 2 characters or more.</p>",
            "value=\"R\" aria-describedby=\"bicycle-wrong\" aria-invalid=\"true\"",
            "<p class=\"wrong\" id=\"kind-wrong\">Choose one of these.</p>",
            "<p class=\"wrong\" id=\"wheels-wrong\">Enter a number, such as 12.</p>",
            ">\nIt &lt;rattles&gt;</textarea>",
        ],
    );
    let html = at(
        &sent(&root, &html, &[("bicycle", " "), ("wheels", "4")], "next"),
        422,
        "What needs mending?",
    );
    has(&html, &["Enter an answer.", "Enter 3 or less."]);

    let second = at(
        &sent(&root, &html, &BICYCLE, "next"),
        200,
        "Who should mend it?",
    );
    has(
        &second,
        &[
            "Step 2 of 3",
            "Sam &lt;Spanner&gt; <span class=\"price\">£12.50</span> <span class=\"left\">2 places left</span></label>",
            &format!("value=\"{KIT}\" disabled>"),
            "<span class=\"left\">Full</span>",
            // What the first step was told comes with it.
            "type=\"hidden\" name=\"wheels\" value=\"2\"",
        ],
    );

    // Going back asks for nothing to be put right, and forgets nothing.
    let back = at(
        &sent(&root, &second, &[], "back"),
        200,
        "What needs mending?",
    );
    has(
        &back,
        &[
            "value=\"Red &lt;racer&gt;\"",
            "value=\"folding\" checked",
            "It rattles.\nIt squeaks.",
        ],
    );
    let second = at(&sent(&root, &back, &[], "next"), 200, "Who should mend it?");
    let html = at(
        &sent(&root, &second, &[], "next"),
        422,
        "Who should mend it?",
    );
    has(&html, &["Choose one of these."]);
    let third = at(
        &sent(&root, &second, &[("mechanic_id", SAM)], "next"),
        200,
        "About you",
    );
    has(
        &third,
        &["type=\"date\"", "autocomplete=\"email\"", ">Yes</label>"],
    );
    let html = at(
        &sent(
            &root,
            &third,
            &[("email", "ann"), ("needed_on", "2026-02-30")],
            "next",
        ),
        422,
        "About you",
    );
    has(
        &html,
        &[
            "Enter an email address, such as name@example.com.",
            "Enter a real date.",
        ],
    );

    // Everything is read over before it is sent.
    let check = at(
        &sent(&root, &third, &YOU, "next"),
        200,
        "Check your booking",
    );
    has(
        &check,
        &[
            "<dt>What do you call it?</dt><dd>Red &lt;racer&gt;</dd>",
            "<dd>Folding</dd>",
            "<dd>It rattles.<br>It squeaks.</dd>",
            "<dd>Sam &lt;Spanner&gt;</dd>",
            "<dd>3 Dec 2026</dd>",
            "<dd>Yes</dd>",
            "aria-label=\"Change: Your email\">Change</button>",
            ">Book it</button>",
        ],
    );
    // A changed answer goes straight back to checking.
    let changed = at(
        &sent(&root, &check, &[], "change.kind"),
        200,
        "What needs mending?",
    );
    let check = at(
        &sent(&root, &changed, &[("kind", "road")], "next"),
        200,
        "Check your booking",
    );
    has(&check, &["<dd>Road</dd>"]);

    let done = sent(&root, &check, &[], "send");
    assert_eq!(done.status, 303, "{}", text(&done));
    let location = done.headers.iter().find(|(name, _)| name == "location");
    assert_eq!(
        location.map(|(_, value)| value.as_str()),
        Some("/repairs/00000000-0000-4000-8000-0000000000b1")
    );
    assert_eq!(done.route.as_deref(), Some("POST /repairs"));

    // In the reader's own language, Jadpo's words too.
    let american = get_with(&root, "/repairs", &[("accept-language", "en-US")]);
    has(
        &text(&american),
        &["<html lang=\"en-US\">", "What needs fixing?", "Continue"],
    );
    crate::page_quality::hold();
}

/// The check page of a booking with `mechanic` and `wheels`.
fn checked(root: &Path, mechanic: &str, wheels: &str) -> String {
    let mut html = text(&get_with(root, "/repairs", &[]));
    let mut bicycle = BICYCLE;
    bicycle[3].1 = wheels;
    for answers in [&bicycle[..], &[("mechanic_id", mechanic)], &YOU] {
        html = text(&sent(root, &html, answers, "next"));
    }
    html
}

fn hidden<'h>(html: &'h str, name: &str) -> Option<&'h str> {
    html.split(&format!("name=\"{name}\" value=\""))
        .nth(1)?
        .split('"')
        .next()
}

#[test]
fn what_the_route_refuses_goes_back_to_the_answer_it_is_about() {
    let (_dir, root) = project(FILES);
    let busy = checked(&root, JO, "2");
    let try_1 = [("_key", "try-1")];
    let html = at(
        &sent(&root, &busy, &try_1, "send"),
        409,
        "Who should mend it?",
    );
    has(
        &html,
        &[
            "id=\"mechanic_id-wrong\">That mechanic has no room this week.</p>",
            &format!("value=\"{JO}\" checked"),
        ],
    );
    // Putting it right is a new try, and goes straight back to checking.
    assert!(
        hidden(&html, "_key").is_some_and(|key| key != "try-1"),
        "{html}"
    );
    at(
        &sent(&root, &html, &[("mechanic_id", SAM)], "next"),
        200,
        "Check your booking",
    );

    // Nothing the person answered is at fault here, and sending it again is
    // the same try, in case it was done after all.
    let shut = checked(&root, SAM, "3");
    let html = at(
        &sent(&root, &shut, &try_1, "send"),
        503,
        "Check your booking",
    );
    has(&html, &["role=\"alert\">The workshop is shut.</p>"]);
    assert_eq!(hidden(&html, "_key"), Some("try-1"));

    // One that filled up while the rest was answered is chosen again.
    let check = checked(&root, SAM, "2");
    let changed = text(&sent(&root, &check, &[], "change.kind"));
    let html = at(
        &sent(&root, &changed, &[("mechanic_id", KIT)], "next"),
        422,
        "Who should mend it?",
    );
    has(&html, &["Choose one of these."]);
    crate::page_quality::hold();
}

#[test]
fn a_form_is_only_sent_from_itself() {
    let (_dir, root) = project(FILES);
    let html = checked(&root, SAM, "2");
    for origin in ["http://elsewhere.test", "null"] {
        let refused = posted_with(
            &root,
            "/repairs",
            &[
                ("host", "spokes.test"),
                ("origin", origin),
                ("content-type", "application/x-www-form-urlencoded"),
            ],
            "_step=_check&_go=send",
        );
        assert_eq!(refused.status, 403, "{}", text(&refused));
    }
    // Sending from nowhere, or a step there isn't, changes nothing.
    let nowhere = [("_go".to_string(), "send".to_string())];
    assert_eq!(posted(&root, "/repairs", &nowhere).status, 400);
    // Nor can the last page be sent with an answer left out or broken.
    let html = at(
        &sent(&root, &html, &[("wheels", "9")], "send"),
        422,
        "What needs mending?",
    );
    has(&html, &["Enter 3 or less."]);
    crate::page_quality::hold();
}

#[test]
fn a_button_asks_for_what_it_needs() {
    let (_dir, root) = project(FILES);
    let page = "/repairs/00000000-0000-4000-8000-0000000000b1";
    let html = text(&get_with(&root, page, &[]));
    has(
        &html,
        &[
            "<label for=\"quote-hours\">Hours of work</label><input id=\"quote-hours\" name=\"hours\"",
        ],
    );
    let press = |hours: &str| {
        let mut fields = filled(&html);
        fields.retain(|(name, _)| name != "hours");
        fields.push(("hours".into(), hours.into()));
        fields.push(("_press".into(), "booked.quote".into()));
        posted(&root, page, &fields)
    };
    for (hours, status, told) in [
        ("", 422, "Enter an answer."),
        ("0", 422, "Enter 1 or more."),
        ("41", 409, "That&#39;s more than a new bicycle."),
    ] {
        let html = at(&press(hours), status, "We&#39;re mending Red racer");
        has(
            &html,
            &[
                &format!("id=\"quote-hours-wrong\">{told}</p>"),
                &format!("value=\"{hours}\" aria-describedby"),
                "role=\"alert\">Check your answers</p>",
            ],
        );
    }
    assert_eq!(press("3").status, 303);
    crate::page_quality::hold();
}

/// The form, its mechanic picked from cards of the app's own.
fn with_cards() -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let journey = files
        .iter_mut()
        .find(|(path, _)| path.ends_with("follow_repair.jadpo"))
        .expect("the journey");
    let left = "                        left: MechanicView.places\n";
    assert_eq!(journey.1.matches(left).count(), 1);
    journey.1 = journey.1.replace(
        left,
        &format!("{left}                        component: MechanicCards\n"),
    );
    journey.1 = format!("use repairs/components {{ MechanicCards }}\n{}", journey.1);
    for (path, text) in [
        (
            "domains/repairs/components/mechanic_cards.jadpo",
            "use repairs/types { MechanicView }\n\n/// The mechanics, a card each.\ncomponent MechanicCards {\n    takes: [MechanicView]\n}\n",
        ),
        (
            "domains/repairs/components/mechanic_cards.html",
            "<ul>\n{{ for one in data }}\n<li><button type=\"button\" value=\"{{ one.id }}\">{{ one.name }}</button></li>\n{{ /for }}\n</ul>\n",
        ),
        (
            "domains/repairs/components/mechanic_cards.js",
            "function start(el, { answer }) {\n  el.addEventListener('click', (event) => answer(event.target.value));\n}\n",
        ),
    ] {
        files.push((path, text.to_string()));
    }
    files
}

#[test]
fn an_apps_own_component_draws_a_question() {
    let files = with_cards();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(at, text)| (*at, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let opened = get_with(&root, "/repairs", &[]);
    let first = at(&opened, 200, "What needs mending?");
    assert!(!first.contains("data-asks hidden"), "{first}");
    // Every step has the script, so going between them loads nothing more.
    has(&first, &["/_jadpo/repairs-mechanic-cards-"]);
    let second = at(
        &sent(&root, &first, &BICYCLE, "next"),
        200,
        "Who should mend it?",
    );
    has(
        &second,
        &[
            // Jadpo's own choices are there for whoever has no script.
            "<legend>",
            &format!("name=\"mechanic_id\" value=\"{SAM}\""),
            "</div><div class=\"component-mechanic-cards\" data-start=\"repairs.mechanic_cards\"",
            " role=\"group\" data-asks hidden>",
            &format!("<button type=\"button\" value=\"{SAM}\">Sam &lt;Spanner&gt;</button>"),
        ],
    );
    let html = at(
        &sent(&root, &second, &[], "next"),
        422,
        "Who should mend it?",
    );
    has(&html, &["Choose one of these.", "data-asks hidden>"]);
    at(
        &sent(&root, &second, &[("mechanic_id", SAM)], "next"),
        200,
        "About you",
    );
    crate::page_quality::hold();
}
