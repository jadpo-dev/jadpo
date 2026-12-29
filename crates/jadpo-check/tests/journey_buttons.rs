//! Area 22's buttons, in the checker: a stage's button calls one of the
//! app's routes, can work at that stage, asks for what the route needs,
//! and is never refused by a rule the page could have said first.

use jadpo_db::Layout;

use crate::support;

const JOURNEY: &str = "domains/shop/journeys/follow_parcel.jadpo";
const ENGLISH: &str = "domains/shop/translations/en_gb.jadpo";
const ACTION: &str = "domains/shop/actions/mark_ready.jadpo";

const FILES: [(&str, &str); 14] = [
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/shop/types/parcel_stage.jadpo",
        "/// Where a parcel is.\ntype ParcelStage = Enum {\n    packing\n    ready\n    collected\n}\n",
    ),
    (
        "domains/shop/entities/parcel.jadpo",
        r"use shop/types { ParcelStage }

/// Something to collect.
entity Parcel {
    id: Uuid
    packed: Bool
    note: Text?
    stage: ParcelStage

    lifecycle: {
        initial: {
            stage: ParcelStage.packing
        }
        transitions: {
            finish: {
                when: stage == ParcelStage.packing
                set: {
                    stage: ParcelStage.ready
                }
            }
            hand_over: {
                when: stage == ParcelStage.ready
                set: {
                    stage: ParcelStage.collected
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
",
    ),
    (
        "domains/shop/failures/parcel_moved.jadpo",
        "/// Someone has already dealt with it.\ntype ParcelMoved = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/shop/failures/not_packed.jadpo",
        "/// Something is still to go in.\ntype NotPacked = Failure {\n    kind: FailureKind.rejected\n}\n",
    ),
    (
        "domains/shop/types/parcel_view.jadpo",
        "use shop/types { ParcelStage }\n\n/// A parcel as its page shows it.\ntype ParcelView = Output {\n    packed: Bool\n    stage: ParcelStage\n}\n",
    ),
    (
        "domains/shop/types/hand_over_input.jadpo",
        "/// Who took it.\ntype HandOverInput = Input {\n    taken_by: Text\n}\n",
    ),
    (
        "domains/shop/queries/find_parcel.jadpo",
        "use shop/entities { Parcel, ParcelNotFound }\nuse shop/types { ParcelView }\n\n/// One parcel.\nquery find_parcel(parcel_id: Parcel.id) fails ParcelNotFound -> ParcelView {\n    from: Parcel\n    where: Parcel.id == parcel_id\n    missing: ParcelNotFound\n}\n",
    ),
    (
        ACTION,
        r"use shop/entities { Parcel, ParcelNotFound }
use shop/failures { NotPacked, ParcelMoved }

/// Says a parcel can be collected.
action mark_ready(parcel_id: Parcel.id) fails NotPacked, ParcelMoved, ParcelNotFound {
    var parcel: Parcel = attempt Parcel.get(parcel_id)
    if (not parcel.packed) {
        reject NotPacked
    }
    attempt Parcel.finish(parcel) {
        conflict: {
            Parcel.finish: ParcelMoved
        }
    }
}
",
    ),
    (
        "domains/shop/actions/hand_over.jadpo",
        r"use shop/entities { Parcel, ParcelNotFound }
use shop/types { HandOverInput }
use shop/failures { ParcelMoved }

/// Gives a parcel to whoever came for it.
action hand_over(parcel_id: Parcel.id, input: HandOverInput) fails ParcelMoved, ParcelNotFound {
    attempt Parcel.update(parcel_id) {
        set: {
            note: input.taken_by
        }
    }
    attempt Parcel.hand_over(parcel_id) {
        conflict: {
            Parcel.hand_over: ParcelMoved
        }
    }
}
",
    ),
    (
        "domains/shop/routes/api_parcels.jadpo",
        r"use shop/entities { Parcel }
use shop/types { HandOverInput, ParcelView }
use shop/actions { hand_over, mark_ready }
use shop/queries { find_parcel }

/// Parcels.
routes ApiParcels {
    prefix: /api/parcels

    /// One parcel.
    GET /{parcel_id: Parcel.id} {
        authentication: RouteAuthentication.none
        output: ParcelView
        run: find_parcel(parcel_id)
    }

    /// Says it can be collected.
    POST /{parcel_id: Parcel.id}/ready {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: mark_ready(parcel_id)
    }

    /// Hands it over.
    POST /{parcel_id: Parcel.id}/hand-over {
        authentication: RouteAuthentication.none
        input: HandOverInput
        status: SuccessStatus.no_content
        run: hand_over(parcel_id, input)
    }
}
",
    ),
    (
        ENGLISH,
        r#"translations {
    follow_parcel: {
        stages: {
            packing: "Being packed" {
                actions: {
                    ready: "Ready to collect" {
                        needs: "Pack everything first."
                    }
                }
            }
            ready: "Ready to collect" {
                actions: {
                    hand_over: "Hand it over" {
                        fields: {
                            taken_by: "Who took it?"
                        }
                    }
                }
            }
            collected: "Collected"
        }
    }
    not_packed: "Something is still to go in."
    parcel_moved: "Someone has already dealt with this."
    parcel_not_found: "We can't find that parcel."
}
"#,
    ),
    (JOURNEY, PAGE),
    // An app's own `Button` is nothing to do with a page's.
    (
        "domains/shop/types/button.jadpo",
        "/// A button on the till.\ntype Button = Enum {\n    small\n    large\n}\n",
    ),
];

const PAGE: &str = r"use shop/entities { Parcel }
use shop/types { ParcelView }

/// Someone collects a parcel.
journey FollowParcel {
    path: /parcels/{parcel_id}
    load: GET /api/parcels/{parcel_id}

    stages: Parcel.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
            actions: {
                ready: {
                    on_press: POST /api/parcels/{parcel_id}/ready
                    needs: ParcelView.packed
                }
            }
        }
        ready: {
            waits_for: {
                customer: 2d
            }
            actions: {
                hand_over: {
                    on_press: POST /api/parcels/{parcel_id}/hand-over
                    button: Button.secondary
                    fields: [taken_by]
                }
            }
        }
        collected: {
            ends: Ending.goal
        }
    }
}
";

/// The problems with each change made in the one file that holds it.
fn with(changes: &[(&str, &str)]) -> Vec<String> {
    with_files(&[], changes)
}

/// The same, with `more` files.
fn with_files(more: &[(&str, &str)], changes: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .chain(more)
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (from, to) in changes {
        let mut held = files.iter_mut().filter(|(_, text)| text.contains(from));
        let (_, text) = held.next().expect(from);
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
        assert!(held.next().is_none(), "{from}");
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !problem.contains("`api/main.jadpo_record` is missing")
                && !problem.contains("`Button` isn't used")
        })
        .collect()
}

fn one(changes: &[(&str, &str)], rule: &str, message: &str) {
    assert_eq!(with(changes), [format!("{JOURNEY} {rule}: {message}")]);
}

#[test]
fn whole_buttons_have_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

#[test]
fn a_button_the_app_would_refuse_is_held_back_or_explained() {
    let held = "\n                    needs: ParcelView.packed";
    // The page can tell nothing is packed, and never says so. That someone
    // was quicker is nothing it could tell, so it isn't asked about.
    let found = with(&[
        (held, ""),
        (
            "use shop/types { ParcelView }\n\n/// Someone collects",
            "\n/// Someone collects",
        ),
    ]);
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.button_refusal: `ready` can be refused with `NotPacked`, and the page doesn't say so"
        )),
        "{found:?}"
    );
    let words =
        " {\n                        needs: \"Pack everything first.\"\n                    }";
    assert_eq!(
        with(&[
            (
                held,
                "\n                    if_refused: {\n                        NotPacked: {}\n                    }"
            ),
            (
                "use shop/types { ParcelView }\n\n/// Someone collects",
                "\n/// Someone collects"
            ),
            (words, ""),
        ]),
        Vec::<String>::new()
    );
}

#[test]
fn a_failure_that_says_more_than_moved_on_counts() {
    let found = with(&[
        ("reject NotPacked", "reject ParcelMoved"),
        (
            "use shop/failures { NotPacked, ParcelMoved }",
            "use shop/failures { ParcelMoved }",
        ),
        ("fails NotPacked, ParcelMoved", "fails ParcelMoved"),
        ("\n                    needs: ParcelView.packed", ""),
    ]);
    assert!(
        found.iter().any(|problem| problem
            .contains("journey.button_refusal: `ready` can be refused with `ParcelMoved`")),
        "{found:?}"
    );
}

#[test]
fn a_button_works_at_its_stage() {
    one(
        &[(
            "POST /api/parcels/{parcel_id}/hand-over\n                    button: Button.secondary\n                    fields: [taken_by]",
            "POST /api/parcels/{parcel_id}/ready\n                    needs: ParcelView.packed",
        )],
        "journey.button_stage",
        "`hand_over` can never work at `ready`",
    );
}

#[test]
fn a_button_asks_for_what_its_route_needs() {
    one(
        &[("\n                    fields: [taken_by]", "")],
        "journey.form_field_missing",
        "The button never asks for `taken_by`",
    );
}

#[test]
fn a_button_calls_a_route_that_changes_something() {
    one(
        &[(
            "on_press: POST /api/parcels/{parcel_id}/ready",
            "on_press: GET /api/parcels/{parcel_id}",
        )],
        "journey.route_invalid",
        "`on_press:` calls a route that changes something, and `GET` only reads",
    );
    one(
        &[(
            "on_press: POST /api/parcels/{parcel_id}/ready\n                    ",
            "",
        )],
        "journey.button_invalid",
        "`ready` doesn't say what it does",
    );
}

#[test]
fn needs_is_a_yes_or_no_the_page_has() {
    one(
        &[("needs: ParcelView.packed", "needs: ParcelView.stage")],
        "journey.button_invalid",
        "`needs:` isn't something the page can check",
    );
}

#[test]
fn a_button_looks_one_of_three_ways() {
    one(
        &[("Button.secondary", "Button.small")],
        "journey.button_invalid",
        "`button:` doesn't say how it looks",
    );
}

/// A dialog is worded, and stays open until the server has answered.
#[test]
fn a_button_asks_in_a_dialog() {
    let hand_over = "button: Button.secondary";
    let dialog = "button: Button.destructive\n                    dialog: Dialog.side";
    let worded = (
        "hand_over: \"Hand it over\" {",
        "hand_over: \"Hand it over\" {\n                        dialog: \"Hand it over?\" {\n                            say: \"Ask for their name.\"\n                        }",
    );
    assert_eq!(with(&[(hand_over, dialog), worded]), Vec::<String>::new());
    assert_eq!(
        with(&[(hand_over, dialog)]),
        [format!(
            "{ENGLISH} translation.wording_missing: `follow_parcel.stages.ready.actions.hand_over.dialog` has no wording in `{ENGLISH}`"
        )]
    );
    let kept = format!("{dialog}\n                    keep_offline: true");
    for (written, message) in [
        ("dialog: Dialog.top", "`dialog:` doesn't say where it opens"),
        ("dialog: true", "`dialog:` doesn't say where it opens"),
        (
            &kept,
            "`hand_over` asks in a dialog, so its press can't be kept for later",
        ),
    ] {
        let found = with(&[(hand_over, written)]);
        assert!(
            found.contains(&format!("{JOURNEY} journey.button_invalid: {message}")),
            "{found:#?}"
        );
    }
}

#[test]
fn a_button_and_why_it_is_held_back_are_worded() {
    for (from, key) in [
        (
            " {\n                        needs: \"Pack everything first.\"\n                    }",
            "packing.actions.ready.needs",
        ),
        (
            " {\n                        fields: {\n                            taken_by: \"Who took it?\"\n                        }\n                    }",
            "ready.actions.hand_over.fields.taken_by",
        ),
    ] {
        assert_eq!(
            with(&[(from, "")]),
            [format!(
                "{ENGLISH} translation.wording_missing: `follow_parcel.stages.{key}` has no wording in `{ENGLISH}`"
            )]
        );
    }
}

/// The shop with a button that leaves to pay for posting a parcel, written
/// as `button`, and what is wrong with it.
fn leaving(button: &str) -> Vec<String> {
    with_files(
        &[(
            "config.jadpo",
            "config {\n    post_office: Url\n    counter: Text {\n        default: \"one\"\n    }\n}\n",
        )],
        &[
            (
                "    note: Text?\n    stage: ParcelStage\n",
                "    note: Text?\n    postage_at: Url?\n    stage: ParcelStage\n",
            ),
            (
                "type ParcelView = Output {\n",
                "type ParcelView = Output {\n    postage_at: Url?\n",
            ),
            (
                "            actions: {\n                hand_over: {\n",
                &format!(
                    "            actions: {{\n                post: {{\n                    {button}\n                }}\n                hand_over: {{\n"
                ),
            ),
            (
                "                    hand_over: \"Hand it over\"",
                "                    post: \"Pay to post it\"\n                    hand_over: \"Hand it over\"",
            ),
        ],
    )
    .into_iter()
    .filter(|problem| !problem.contains("isn't used"))
    .collect()
}

const ONLY: &str = " {\n                        only: config.post_office\n                    }";

#[test]
fn a_button_may_leave_for_one_other_site() {
    assert_eq!(
        leaving(&format!("leaves_for: ParcelView.postage_at{ONLY}")),
        Vec::<String>::new()
    );
}

#[test]
fn it_leaves_for_an_address_its_route_returns() {
    for address in [
        "ParcelView.packed",
        "ParcelView.nowhere",
        "Parcel.postage_at",
    ] {
        assert_eq!(
            leaving(&format!("leaves_for: {address}{ONLY}")),
            [format!(
                "{JOURNEY} journey.leave_address_invalid: `GET /api/parcels/{{parcel_id}}` doesn't return the address `post` leaves for"
            )],
            "{address}"
        );
    }
    // Its own route answers after the page's, and this one returns nothing.
    let found = leaving(&format!(
        "on_press: POST /api/parcels/{{parcel_id}}/ready\n                    leaves_for: ParcelView.postage_at{ONLY}"
    ));
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.leave_address_invalid: `POST /api/parcels/{{parcel_id}}/ready` doesn't return the address `post` leaves for"
        )),
        "{found:?}"
    );
}

#[test]
fn it_names_the_one_site_it_may_leave_for() {
    for only in [
        "",
        " {\n                        only: config.counter\n                    }",
        " {\n                        only: \"https://post.example\"\n                    }",
    ] {
        assert_eq!(
            leaving(&format!("leaves_for: ParcelView.postage_at{only}")),
            [format!(
                "{JOURNEY} journey.leave_site_required: `post` could send people to any site"
            )],
            "{only}"
        );
    }
}

/// The other site's page would open long after the press.
#[test]
fn a_press_that_leaves_is_never_kept_for_later() {
    let found = leaving(&format!(
        "on_press: POST /api/parcels/{{parcel_id}}/ready\n                    leaves_for: ParcelView.postage_at{ONLY}\n                    keep_offline: true"
    ));
    assert!(
        found.contains(&format!(
            "{JOURNEY} journey.button_invalid: `post` is kept for later, and `leaves_for:` leaves the page"
        )),
        "{found:?}"
    );
    assert_eq!(
        leaving(&format!(
            "leaves_for: ParcelView.postage_at{ONLY}\n                    keep_offline: true"
        )),
        [format!(
            "{JOURNEY} journey.button_invalid: `post` calls no route, so `keep_offline:` has nothing to do"
        )]
    );
}

#[test]
fn a_button_that_calls_no_route_asks_for_nothing() {
    assert_eq!(
        leaving(&format!(
            "leaves_for: ParcelView.postage_at{ONLY}\n                    fields: [taken_by]"
        )),
        [format!(
            "{JOURNEY} journey.button_invalid: `post` calls no route, so `fields:` has nothing to do"
        )]
    );
}

/// A question starts as what the button's record holds, when that answers
/// it.
#[test]
fn a_question_starts_as_what_there_is_already() {
    let starts = |field: &str| {
        with(&[
            (
                "    packed: Bool\n    stage: ParcelStage\n}",
                "    packed: Bool\n    note: Text?\n    stage: ParcelStage\n}",
            ),
            (
                "fields: [taken_by]",
                &format!(
                    "fields: {{\n                        taken_by: {{\n                            starts_as: {field}\n                        }}\n                    }}"
                ),
            ),
        ])
    };
    assert_eq!(starts("ParcelView.note"), Vec::<String>::new());
    assert_eq!(
        starts("ParcelView.packed"),
        [format!(
            "{JOURNEY} journey.form_invalid: `taken_by` can't start as `ParcelView.packed`"
        )]
    );
    assert_eq!(
        starts("ParcelView.colour"),
        [format!(
            "{JOURNEY} journey.form_invalid: `starts_as:` isn't a field of `ParcelView`"
        )]
    );
}
