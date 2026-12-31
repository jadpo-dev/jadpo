//! What each answer of a form is asked with (area 22, "What each answer is
//! asked with"), drawn and sent as a browser with no script sends it. What
//! the script adds is tested in a browser, by `jadpo-runtime`'s
//! `tests/page_script/fields.test.mjs`.

use crate::drawn_forms::{at, has, sent_to};
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"application {
    display_name: "Halls"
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
"#,
    ),
    (
        "domains/halls/types/town.jadpo",
        r"/// Where a hall is.
type Town = Enum {
    ashford
    bath
    bristol
    cardiff
    derby
    durham
    ely
    exeter
    glasgow
    hull
    leeds
    lincoln
    newport
    oxford
    perth
    ripon
    salford
    truro
    wells
    york
}
",
    ),
    (
        "domains/halls/types/booking_stage.jadpo",
        r"/// Where a booking is.
type BookingStage = Enum {
    asked
    held
}
",
    ),
    (
        "domains/halls/entities/booking.jadpo",
        r"use halls/types { BookingStage }

/// A hall someone asked for.
entity Booking {
    id: Uuid
    stage: BookingStage

    lifecycle: {
        initial: {
            stage: BookingStage.asked
        }
        transitions: {
            finish: {
                when: stage == BookingStage.asked
                set: {
                    stage: BookingStage.held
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
        "domains/halls/types/ask_input.jadpo",
        r#"use halls/types { Town }

/// What someone tells the hall.
type HallNotes = Text {
    max_length: 300
}

/// A code from a letter.
type LetterCode = Text {
    min_length: 6
    max_length: 6
    pattern: "[0-9]{6}"
}

/// What someone sends to ask for a hall.
type AskInput = Input {
    town: Town
    days: DateRange
    doors: LocalTime
    close: LocalTime
    visit: LocalDateTime {
        optional: true
    }
    people: Int {
        min: 10
        max: 200
        default: 50
    }
    least: Int {
        min: 0
        max: 500
        optional: true
    }
    most: Int {
        min: 0
        max: 500
        optional: true
    }
    tables: Int {
        min: 0
        max: 12
        default: 4
    }
    kitchen: Bool {
        default: false
    }
    notes: HallNotes {
        optional: true
    }
    stars: Int {
        min: 1
        max: 5
        optional: true
    }
    code: LetterCode
}
"#,
    ),
    (
        "domains/halls/types/booking_view.jadpo",
        r"use halls/entities { Booking }
use halls/types { BookingStage }

/// A booking as who asked for it sees it.
type BookingView = Output {
    id: Booking.id
    said: Text
    stage: BookingStage
}
",
    ),
    (
        "domains/halls/actions/show_booking.jadpo",
        r#"use halls/entities { Booking }
use halls/types { BookingStage, BookingView }

/// One booking.
action show_booking(booking_id: Booking.id) -> BookingView {
    return BookingView {
        id: booking_id
        said: "a hall"
        stage: BookingStage.asked
    }
}
"#,
    ),
    (
        "domains/halls/actions/ask_for_hall.jadpo",
        r#"use halls/entities { Booking }
use halls/types { AskInput, BookingStage, BookingView }

/// Asks for a hall.
action ask_for_hall(input: AskInput) -> BookingView {
    return BookingView {
        id: Booking.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
        said: "a hall"
        stage: BookingStage.asked
    }
}
"#,
    ),
    (
        "domains/halls/routes/api_halls.jadpo",
        r"use halls/entities { Booking }
use halls/types { AskInput, BookingView }
use halls/actions { ask_for_hall, show_booking }

/// Halls.
routes ApiHalls {
    prefix: /api/halls

    /// Asks for one.
    POST / {
        authentication: RouteAuthentication.none
        input: AskInput
        output: BookingView
        run: ask_for_hall(input)
    }

    /// One booking.
    GET /{booking_id: Booking.id} {
        authentication: RouteAuthentication.none
        output: BookingView
        run: show_booking(booking_id)
    }
}
",
    ),
    (
        "domains/halls/journeys/hire_hall.jadpo",
        r"use halls/entities { Booking }

/// Someone asks for a hall.
journey HireHall {
    path: /halls/{booking_id}
    load: GET /api/halls/{booking_id}

    form: {
        on_submit: POST /api/halls
        steps: {
            when: {
                fields: {
                    town: {}
                    days: {}
                    doors: {
                        up_to: close
                    }
                    close: {}
                    visit: {}
                }
            }
            hall: {
                fields: {
                    people: {
                        shown_as: Control.slider
                    }
                    least: {
                        shown_as: Control.slider
                        up_to: most
                    }
                    most: {
                        shown_as: Control.slider
                    }
                    tables: {}
                    kitchen: {}
                    notes: {}
                }
            }
            last: {
                fields: {
                    stars: {
                        shown_as: Control.stars
                    }
                    code: {
                        shown_as: Control.code
                    }
                }
            }
        }
    }

    stages: Booking.stage {
        asked: {
            waits_for: {
                hall: 3d
            }
        }
        held: {
            ends: Ending.goal
        }
    }
}
",
    ),
    (
        "domains/halls/translations/en_gb.jadpo",
        r#"translations {
    hire_hall: {
        form: {
            steps: {
                when: "Where and when" {
                    fields: {
                        town: "Town"
                        days: "Which days?" {
                            hint: "One day is the same day twice."
                        }
                        doors: "Doors open"
                        close: "Doors close"
                        visit: "When would you like to look round? (optional)"
                    }
                }
                hall: "The hall" {
                    fields: {
                        people: "How many people?"
                        least: "Lowest price"
                        most: "Highest price"
                        tables: "Tables"
                        kitchen: "Use the kitchen"
                        notes: "Anything else? (optional)"
                    }
                }
                last: "Nearly there" {
                    fields: {
                        stars: "How easy was this? (optional)"
                        code: "The code in our letter" {
                            hint: "Six digits."
                        }
                    }
                }
            }
            check: "Check your request" {
                send: "Ask for it"
            }
        }
        stages: {
            asked: "We've asked for {said}"
            held: "It's yours"
        }
    }
    town: {
        ashford: "Ashford"
        bath: "Bath"
        bristol: "Bristol"
        cardiff: "Cardiff"
        derby: "Derby"
        durham: "Durham"
        ely: "Ely"
        exeter: "Exeter"
        glasgow: "Glasgow"
        hull: "Hull"
        leeds: "Leeds"
        lincoln: "Lincoln"
        newport: "Newport"
        oxford: "Oxford"
        perth: "Perth"
        ripon: "Ripon"
        salford: "Salford"
        truro: "Truro"
        wells: "Wells"
        york: "York"
    }
}
"#,
    ),
    (
        "policy.jadpo",
        r"use halls

policy {
    actions: {
        halls.ask_for_hall: [Access.public]
        halls.show_booking: [Access.public]
    }
}
",
    ),
];

const WHEN: &str = "Where and when";
const HALL: &str = "The hall";
const LAST: &str = "Nearly there";

const DAYS: [(&str, &str); 6] = [
    ("town", "leeds"),
    ("days.start", "2027-03-05"),
    ("days.end", "2027-03-07"),
    ("doors", "18:00"),
    ("close", "22:30"),
    ("visit", "2027-02-01T10:30"),
];

#[test]
fn dates_and_times_are_asked_for_with_the_browsers_own() {
    let (_dir, root) = project(FILES);
    let opened = get_with(&root, "/halls", &[]);
    let header = |name: &str| {
        let mut held = opened.headers.iter().filter(|(held, _)| held == name);
        held.next()
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let first = at(&opened, 200, WHEN);
    has(
        &first,
        &[
            // A long list can be searched, once the script is there.
            "<div class=\"combo\"><select id=\"town\" name=\"town\" data-search=\"Nothing matches that.\">",
            "<legend>Which days?</legend><p class=\"hint\" id=\"days-hint\">",
            "<label for=\"days-start\">From</label><input id=\"days-start\" name=\"days.start\" type=\"date\" value=\"\">",
            "<label for=\"days-end\">To</label><input id=\"days-end\" name=\"days.end\" type=\"date\" value=\"\">",
            "<div class=\"range\"><div class=\"field\"><label for=\"doors\">Doors open</label><input id=\"doors\" name=\"doors\" type=\"time\"",
            "name=\"visit\" type=\"datetime-local\"",
            "<script src=\"/_jadpo/fields-",
        ],
    );
    let policy = header("content-security-policy");
    assert!(policy.contains("; script-src 'sha256-"), "{policy}");
    assert!(!policy.contains("connect-src"), "{policy}");
    let src = first.split("<script src=\"").nth(1).expect("a script");
    let script = get_with(&root, src.split('"').next().expect("its address"), &[]);
    assert_eq!(script.status, 200);

    // Nothing answered.
    let html = at(&sent_to(&root, "/halls", &first, &[], "next"), 422, WHEN);
    has(
        &html,
        &[
            "id=\"days-wrong\">Enter an answer.",
            "id=\"doors-wrong\">Enter an answer.",
        ],
    );

    // Only one of the days, and no time at all.
    let mut wrong = DAYS;
    wrong[2].1 = "";
    wrong[3].1 = "25:00";
    let html = at(&sent_to(&root, "/halls", &html, &wrong, "next"), 422, WHEN);
    has(
        &html,
        &[
            "id=\"days-wrong\">Enter a real date.",
            "name=\"days.start\" type=\"date\" value=\"2027-03-05\"",
            "id=\"doors-wrong\">Enter a real time.",
        ],
    );

    // Each the wrong way round.
    let mut wrong = DAYS;
    wrong[2].1 = "2027-03-04";
    wrong[4].1 = "17:59";
    let html = at(&sent_to(&root, "/halls", &html, &wrong, "next"), 422, WHEN);
    has(
        &html,
        &[
            "id=\"days-wrong\">Enter 5 Mar 2027 or later.",
            "id=\"close-wrong\">Enter 18:00 or later.",
        ],
    );
    assert!(!html.contains("doors-wrong"), "{html}");
    at(&sent_to(&root, "/halls", &html, &DAYS, "next"), 200, HALL);
    crate::page_quality::hold();
}

#[test]
fn numbers_and_yes_or_no_start_as_what_they_are_when_left() {
    let (_dir, root) = project(FILES);
    let first = at(&get_with(&root, "/halls", &[]), 200, WHEN);
    let hall = at(&sent_to(&root, "/halls", &first, &DAYS, "next"), 200, HALL);
    has(
        &hall,
        &[
            "name=\"people\" type=\"range\" min=\"10\" max=\"200\" value=\"50\">",
            "<span>10</span><span>200</span>",
            "<div class=\"range\"><div class=\"field slide\"><label for=\"least\">",
            "name=\"least\" type=\"range\" min=\"0\" max=\"500\" value=\"0\">",
            "name=\"most\" type=\"range\" min=\"0\" max=\"500\" value=\"500\">",
            "name=\"tables\" type=\"text\" inputmode=\"numeric\" autocomplete=\"off\" data-min=\"0\" data-max=\"12\" value=\"4\">",
            "<input type=\"checkbox\" role=\"switch\" id=\"kitchen\" name=\"kitchen\" value=\"yes\"><input type=\"hidden\" name=\"kitchen\" value=\"no\"><label for=\"kitchen\">Use the kitchen</label>",
            "aria-describedby=\"notes-most\"",
            "data-count=\"300\" data-says=\"Characters left: {count}\"><span>Use 300 characters or fewer.</span>",
        ],
    );

    // The low end past the high one, and a number past its most.
    let wrong = [("least", "400"), ("most", "100"), ("tables", "13")];
    let html = at(&sent_to(&root, "/halls", &hall, &wrong, "next"), 422, HALL);
    has(
        &html,
        &[
            "id=\"most-wrong\">Enter 400 or more.",
            "id=\"tables-wrong\">Enter 12 or less.",
        ],
    );

    let right = [("least", "0"), ("most", "100"), ("tables", "12")];
    let on = [right[0], right[1], right[2], ("kitchen", "yes")];
    let last = at(&sent_to(&root, "/halls", &html, &on, "next"), 200, LAST);
    has(
        &last,
        &[
            "<fieldset class=\"field stars\"><legend>",
            "name=\"stars\" value=\"4\"><label for=\"stars-4\"><span>4 out of 5</span></label>",
            "class=\"code\" type=\"text\" size=\"6\" inputmode=\"numeric\" autocomplete=\"one-time-code\"",
        ],
    );

    // A code is read without the space it was copied with.
    let done = [("stars", "4"), ("code", " 123 456 ")];
    let check = at(
        &sent_to(&root, "/halls", &last, &done, "next"),
        200,
        "Check your request",
    );
    // A slider left where it rests is no answer.
    has(
        &check,
        &[
            "Leeds",
            "5 Mar 2027 – 7 Mar 2027",
            "22:30",
            "1 February 2027 at 10:30",
            "4 out of 5",
            "123456",
            "name=\"kitchen\" value=\"yes\"",
            "name=\"days.start\" value=\"2027-03-05\"",
            "name=\"most\" value=\"100\"",
        ],
    );
    assert!(!check.contains("name=\"least\" value"), "{check}");
    let sent = sent_to(&root, "/halls", &check, &[], "send");
    assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
    crate::page_quality::hold();
}
