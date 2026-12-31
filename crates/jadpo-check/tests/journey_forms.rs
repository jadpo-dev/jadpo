//! Area 22's forms, in the checker: a form asks for each answer its route
//! needs once and nothing else, choices come from a route, each refusal the
//! person can put right goes back to an answer, and sending it opens the
//! page of the record it made.

use jadpo_db::Layout;

use crate::support;

const FILES: [(&str, &str); 14] = [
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
        "domains/repairs/types/repair_stage.jadpo",
        "/// Where a repair is.\ntype RepairStage = Enum {\n    booked\n    mended\n}\n",
    ),
    (
        "domains/repairs/entities/mechanic.jadpo",
        "/// Someone who mends bicycles.\nentity Mechanic {\n    id: Uuid\n    name: Text\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/repairs/entities/repair.jadpo",
        r"use repairs/entities { Mechanic }
use repairs/types { RepairStage }

/// A bicycle left to be mended.
entity Repair {
    id: Uuid
    bicycle: Text
    note: Text?
    mechanic_id: Mechanic.id {
        on_delete: OnDelete.restricted
    }
    stage: RepairStage

    lifecycle: {
        initial: {
            stage: RepairStage.booked
        }
        transitions: {
            finish: {
                when: stage == RepairStage.booked
                set: {
                    stage: RepairStage.mended
                }
            }
        }
    }

    policy: {
        read: [Access.public]
        create: [Access.public]
    }
}
",
    ),
    (
        "domains/repairs/failures/mechanic_busy.jadpo",
        "/// The mechanic has no room this week.\ntype MechanicBusy = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/repairs/types/book_repair_input.jadpo",
        "use repairs/entities { Mechanic }\n\n/// What someone sends to book a repair.\ntype BookRepairInput = Input {\n    bicycle: Text\n    note: Text {\n        optional: true\n    }\n    mechanic_id: Mechanic.id\n}\n",
    ),
    (
        "domains/repairs/types/repair_view.jadpo",
        "use repairs/entities { Repair }\nuse repairs/types { RepairStage }\n\n/// A repair as its owner sees it.\ntype RepairView = Output {\n    id: Repair.id\n    bicycle: Text\n    stage: RepairStage\n}\n",
    ),
    (
        "domains/repairs/types/mechanic_view.jadpo",
        "use repairs/entities { Mechanic }\n\n/// A mechanic to choose.\ntype MechanicView = Output {\n    id: Mechanic.id\n    name: Text\n}\n",
    ),
    (
        "domains/repairs/queries/find_repair.jadpo",
        "use repairs/entities { Repair, RepairNotFound }\nuse repairs/types { RepairView }\n\n/// One repair.\nquery find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {\n    from: Repair\n    where: Repair.id == repair_id\n    missing: RepairNotFound\n}\n",
    ),
    (
        "domains/repairs/queries/list_mechanics.jadpo",
        "use repairs/entities { Mechanic }\nuse repairs/types { MechanicView }\n\n/// Every mechanic, by name.\nquery list_mechanics() -> List<MechanicView> {\n    from: Mechanic\n    order: [Mechanic.name asc]\n    limit: 50\n}\n",
    ),
    (
        "domains/repairs/actions/book_repair.jadpo",
        r#"use repairs/entities { MechanicNotFound, Repair }
use repairs/types { BookRepairInput, RepairView }
use repairs/failures { MechanicBusy }

/// Books a repair.
action book_repair(input: BookRepairInput) fails MechanicBusy, MechanicNotFound -> RepairView {
    if (input.bicycle == "tandem") {
        reject MechanicBusy
    }
    var repair: Repair = attempt Repair.create {
        set: {
            bicycle: input.bicycle
            note: input.note
            mechanic_id: input.mechanic_id
        }
    }
    return RepairView {
        id: repair.id
        bicycle: repair.bicycle
        stage: repair.stage
    }
}
"#,
    ),
    (
        "domains/repairs/routes/api_repairs.jadpo",
        r"use repairs/entities { Repair }
use repairs/types { BookRepairInput, MechanicView, RepairView }
use repairs/actions { book_repair }
use repairs/queries { find_repair, list_mechanics }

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
        run: find_repair(repair_id)
    }
}
",
    ),
    (
        ENGLISH,
        r#"translations {
    follow_repair: {
        form: {
            steps: {
                bicycle: "What needs mending?" {
                    say: "Tell us about the bicycle."
                    fields: {
                        bicycle: "Which bicycle is it?"
                        note: "Anything else? (optional)" {
                            hint: "Such as where it rattles."
                        }
                    }
                }
                who: "Who should mend it?" {
                    fields: {
                        mechanic_id: "Mechanic" {
                            none: "Nobody is free this week."
                        }
                    }
                }
            }
            check: "Check your booking" {
                send: "Book it"
            }
        }
        stages: {
            booked: "We're mending it"
            mended: "Ready to ride"
        }
    }
    mechanic_busy: "That mechanic has no room this week."
    mechanic_not_found: "That mechanic has left."
    repair_not_found: "We can't find that repair."
}
"#,
    ),
    (JOURNEY, PAGE),
];

const ENGLISH: &str = "domains/repairs/translations/en_gb.jadpo";

const JOURNEY: &str = "domains/repairs/journeys/follow_repair.jadpo";

const PAGE: &str = r"use repairs/entities { Repair }
use repairs/types { MechanicView }

/// Someone books a repair and collects their bicycle.
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, note]
            }
            who: {
                fields: {
                    mechanic_id: {
                        from: GET /api/repairs/mechanics
                        name: MechanicView.name
                    }
                }
            }
        }
        if_refused: {
            MechanicBusy: {
                back_to: mechanic_id
            }
            MechanicNotFound: {
                back_to: mechanic_id
            }
        }
    }

    stages: Repair.stage {
        booked: {
            waits_for: {
                workshop: 3d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
";

/// The problems with each `from` in the page written `to`.
fn with(changes: &[(&str, &str)]) -> Vec<String> {
    let (page, words): (Vec<_>, Vec<_>) = changes.iter().partition(|(from, _)| PAGE.contains(from));
    worded(&page, &words)
}

/// The same, with each of `words` changed in the English file too.
fn worded(changes: &[(&str, &str)], words: &[(&str, &str)]) -> Vec<String> {
    let mut page = PAGE.to_string();
    for (from, to) in changes {
        assert_eq!(page.matches(from).count(), 1, "{from}");
        page = page.replace(from, to);
    }
    let mut files = FILES.to_vec();
    files.retain(|(path, _)| *path != JOURNEY);
    files.push((JOURNEY, &page));
    let english = files
        .iter()
        .position(|(path, _)| *path == ENGLISH)
        .expect("the English file");
    let mut text = files[english].1.to_string();
    for (from, to) in words {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replace(from, to);
    }
    files[english].1 = &text;
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

fn one(changes: &[(&str, &str)], rule: &str, message: &str) {
    assert_eq!(with(changes), [format!("{JOURNEY} {rule}: {message}")]);
}

#[test]
fn a_whole_form_has_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

/// A step is asked differently on a platform, and the form there is still held
/// to everything its route needs.
#[test]
fn a_step_and_a_refusal_differ_on_a_platform() {
    let differs = |inside: &str| {
        with(&[(
            "    form: {\n",
            &format!(
                "    platform_overrides: {{\n        android: {{ form: {inside} }}\n    }}\n\n    form: {{\n"
            ),
        )])
    };
    assert_eq!(
        differs("{ steps: { bicycle: { fields: [bicycle] } } }"),
        Vec::<String>::new()
    );
    let found = differs("{ steps: { bicycle: { fields: [note] } } }");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("journey.form_field_missing: On Android, ")
            && found[0].contains("`bicycle`"),
        "{found:#?}"
    );
    assert_eq!(
        differs("{ if_refused: { MechanicBusy: { back_to: bicycle } } }"),
        Vec::<String>::new()
    );
    let found = differs("{ if_refused: { MechanicBusy: none } }");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("journey.form_refusal: On Android, "),
        "{found:#?}"
    );
    assert_eq!(
        differs("{ on_submit: POST /api/repairs }"),
        [format!(
            "{JOURNEY} page.platform_invalid: `form.on_submit` can't differ between platforms"
        )]
    );
}

/// The problems when the mechanic is drawn by a component declared with
/// `takes` and the script `script`.
fn drawn_by(takes: &str, script: &str) -> Vec<String> {
    let name = "name: MechanicView.name\n";
    let page = format!(
        "use repairs/components {{ MechanicCards }}\n{}",
        PAGE.replace(
            name,
            &format!("{name}                        component: MechanicCards\n")
        )
    );
    let component = format!(
        "use repairs/types {{ MechanicView }}\n\n/// The mechanics, a card each.\ncomponent MechanicCards {{\n{takes}}}\n"
    );
    let mut files = FILES.to_vec();
    files.retain(|(path, _)| *path != JOURNEY);
    files.push((JOURNEY, &page));
    for (path, text) in [
        (
            "domains/repairs/components/mechanic_cards.jadpo",
            component.as_str(),
        ),
        (
            "domains/repairs/components/mechanic_cards.html",
            "<p></p>\n",
        ),
        ("domains/repairs/components/mechanic_cards.js", script),
    ] {
        files.push((path, text));
    }
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

#[test]
fn a_component_draws_what_a_question_is_chosen_from() {
    let takes = "    takes: [MechanicView]\n";
    let answers = "function start(el, { answer }) {\n  el.onclick = () => answer('1');\n}\n";
    assert_eq!(drawn_by(takes, answers), Vec::<String>::new());
    for (takes, script, message) in [
        (
            takes,
            "function start(el) {\n  el.hidden = false;\n}\n",
            "`MechanicCards` never gives the question an answer",
        ),
        (
            "    takes: MechanicView\n",
            answers,
            "`MechanicCards` takes `MechanicView`, and is given `List<MechanicView>`",
        ),
    ] {
        assert_eq!(
            drawn_by(takes, script),
            [format!("{JOURNEY} component.use_invalid: {message}")]
        );
    }
}

#[test]
fn every_answer_the_route_needs_is_asked_for() {
    one(
        &[("[bicycle, note]", "[note]")],
        "journey.form_field_missing",
        "The form never asks for `bicycle`",
    );
}

#[test]
fn an_optional_answer_may_be_left_out() {
    let note = "\n                        note: \"Anything else? (optional)\" {\n                            hint: \"Such as where it rattles.\"\n                        }";
    assert_eq!(
        with(&[("[bicycle, note]", "[bicycle]"), (note, "")]),
        Vec::<String>::new()
    );
}

#[test]
fn nothing_else_is_asked_for() {
    one(
        &[("[bicycle, note]", "[bicycle, noet]")],
        "journey.form_invalid",
        "`BookRepairInput` has no field `noet`",
    );
}

#[test]
fn an_answer_is_asked_for_once() {
    one(
        &[("[bicycle, note]", "[bicycle, note, bicycle]")],
        "journey.form_invalid",
        "`bicycle` is asked for twice",
    );
}

#[test]
fn another_records_id_is_chosen_never_typed() {
    one(
        &[
            (
                "{\n                    mechanic_id: {\n                        from: GET /api/repairs/mechanics\n                        name: MechanicView.name\n                    }\n                }",
                "[mechanic_id]",
            ),
            ("use repairs/types { MechanicView }\n", ""),
        ],
        "journey.form_choices_required",
        "Nothing says what `mechanic_id` is chosen from",
    );
}

#[test]
fn a_choice_is_named_by_something_to_read() {
    one(
        &[("name: MechanicView.name", "name: MechanicView.id")],
        "journey.form_invalid",
        "`MechanicView.id` can't name a choice",
    );
}

#[test]
fn a_choice_is_named_by_presentation_text() {
    let views = FILES
        .iter()
        .find(|(_, text)| text.contains("type MechanicView"));
    let (path, text) = views.expect("the type of a choice");
    let text = text.replace("name: Text", "name: PresentationText");
    let mut files = FILES.to_vec();
    files.retain(|(held, _)| held != path);
    files.push((path, &text));
    let found = support::problems(Layout::Project, &files);
    let about_the_page = found.iter().filter(|problem| problem.starts_with(JOURNEY));
    assert_eq!(about_the_page.count(), 0, "{found:?}");
}

#[test]
fn choices_come_from_a_route_that_lists_them() {
    one(
        &[(
            "from: GET /api/repairs/mechanics",
            "from: GET /api/repairs/{repair_id}",
        )],
        "journey.route_invalid",
        "Nothing gives `from:` its `{repair_id}`",
    );
}

#[test]
fn a_choice_shows_what_its_route_returns() {
    one(
        &[("name: MechanicView.name", "name: MechanicView.nmae")],
        "journey.form_invalid",
        "`name:` isn't a field of `MechanicView`",
    );
}

#[test]
fn a_form_is_never_sent_to_a_get() {
    one(
        &[(
            "on_submit: POST /api/repairs",
            "on_submit: GET /api/repairs/mechanics",
        )],
        "journey.route_invalid",
        "`on_submit:` calls a route that changes something, and `GET` only reads",
    );
}

#[test]
fn a_form_is_sent_to_a_route_the_app_has() {
    one(
        &[(
            "on_submit: POST /api/repairs",
            "on_submit: POST /api/repair",
        )],
        "journey.route_invalid",
        "The app has no route `POST /api/repair`",
    );
}

#[test]
fn a_refusal_the_person_can_put_right_goes_back_to_an_answer() {
    let refused =
        "\n            MechanicBusy: {\n                back_to: mechanic_id\n            }";
    one(
        &[(refused, "")],
        "journey.form_refusal",
        "Nothing says what to do about `MechanicBusy`",
    );
    one(
        &[(
            "MechanicBusy: {\n                back_to: mechanic_id",
            "MechanicBusy: {\n                back_to: mechanic",
        )],
        "journey.form_refusal",
        "The form never asks for `mechanic`",
    );
}

#[test]
fn a_choice_that_has_gone_goes_back_to_choosing() {
    one(
        &[(
            "\n            MechanicNotFound: {\n                back_to: mechanic_id\n            }",
            "",
        )],
        "journey.form_refusal",
        "Nothing says what to do about `MechanicNotFound`",
    );
}

#[test]
fn a_form_only_answers_refusals_its_route_gives() {
    let found = with(&[(
        "MechanicBusy: {",
        "RepairNotFound: {\n                back_to: bicycle\n            }\n            MechanicBusy: {",
    )]);
    assert!(
        found.iter().any(|problem| problem
            .contains("`POST /api/repairs` is never refused with `RepairNotFound`")),
        "{found:?}"
    );
}

#[test]
fn a_form_says_where_it_is_sent_and_what_it_asks() {
    one(
        &[("        on_submit: POST /api/repairs\n", "")],
        "journey.form_invalid",
        "The form has no `on_submit:`",
    );
}

/// The form is asked at the page's address up to what names a record.
#[test]
fn a_form_has_an_address_of_its_own() {
    let mut files = FILES.to_vec();
    let app = files[0].1.replace(
        "        main: {\n            prefix: /api\n        }\n",
        "        main: {}\n",
    );
    files[0].1 = &app;
    let routes = files
        .iter()
        .position(|(path, _)| path.ends_with("api_repairs.jadpo"))
        .expect("the routes");
    let moved = files[routes]
        .1
        .replace("prefix: /api/repairs", "prefix: /repairs");
    let page = PAGE.replace("/api/repairs", "/repairs").replace(
        "path: /repairs/{repair_id}",
        "path: /repairs/{repair_id}/follow",
    );
    files[routes].1 = &moved;
    files.retain(|(path, _)| *path != JOURNEY);
    files.push((JOURNEY, &page));
    let found: Vec<String> = support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| problem.contains("journey."))
        .collect();
    assert_eq!(
        found,
        [format!(
            "{JOURNEY} journey.path_taken: `FollowRepair`'s form is at `/repairs`, which `POST /repairs` answers"
        )]
    );
}

#[test]
fn a_value_to_choose_has_words() {
    let mut files = FILES.to_vec();
    let input = files
        .iter()
        .position(|(path, _)| path.ends_with("book_repair_input.jadpo"))
        .expect("the input");
    let asked = files[input]
        .1
        .replace(
            "Mechanic }\n",
            "Mechanic }\nuse repairs/types { BicycleKind }\n",
        )
        .replace(
            "    bicycle: Text\n",
            "    bicycle: Text\n    kind: BicycleKind\n",
        );
    files[input].1 = &asked;
    files.push((
        "domains/repairs/types/bicycle_kind.jadpo",
        "/// What sort it is.\ntype BicycleKind = Enum {\n    road\n    folding\n}\n",
    ));
    let page = PAGE.replace("[bicycle, note]", "[bicycle, kind, note]");
    files.retain(|(path, _)| *path != JOURNEY);
    files.push((JOURNEY, &page));
    let label = "bicycle: \"Which bicycle is it?\"";
    let checked = |kinds: &str| {
        let mut files = files.clone();
        let english = files
            .iter()
            .position(|(path, _)| *path == ENGLISH)
            .expect("the English file");
        let text = files[english]
            .1
            .replace(
                label,
                &format!("{label}\n                        kind: \"What sort?\""),
            )
            .replace("    mechanic_busy:", &format!("{kinds}    mechanic_busy:"));
        files[english].1 = &text;
        support::problems(Layout::Project, &files)
            .into_iter()
            .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        checked(""),
        [format!(
            "{JOURNEY} journey.form_invalid: The values of `BicycleKind` have no words"
        )]
    );
    assert_eq!(
        checked(
            "    bicycle_kind: {\n        road: \"Road\"\n        folding: \"Folding\"\n    }\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn every_part_of_a_form_is_worded() {
    for (from, key) in [
        (
            "\n                        bicycle: \"Which bicycle is it?\"",
            "steps.bicycle.fields.bicycle",
        ),
        (
            "\n                            none: \"Nobody is free this week.\"",
            "steps.who.fields.mechanic_id.none",
        ),
        ("\n                send: \"Book it\"", "check.send"),
    ] {
        assert_eq!(
            with(&[(from, "")]),
            [format!(
                "{ENGLISH} translation.wording_missing: `follow_repair.form.{key}` has no wording in `{ENGLISH}`"
            )]
        );
    }
}

#[test]
fn a_hint_may_be_left_out_and_words_for_nothing_may_not_stay() {
    assert_eq!(
        with(&[(
            " {\n                            hint: \"Such as where it rattles.\"\n                        }",
            ""
        )]),
        Vec::<String>::new()
    );
    assert_eq!(
        with(&[("hint: ", "hnit: ")]),
        [format!(
            "{ENGLISH} translation.member_unknown: `follow_repair.form.steps.bicycle.fields.note.hnit` words nothing"
        )]
    );
}

/// The same app where booking also takes the parts wanted, as many as the
/// person adds, chosen from what the shop has.
fn with_a_basket(page: (&str, &str), words: (&str, &str)) -> Vec<String> {
    let swap = |text: &str, from: &str, to: &str| {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text.replace(from, to)
    };
    let mut files: Vec<(String, String)> = FILES
        .iter()
        .map(|(path, text)| {
            let text = match *path {
                "domains/repairs/types/book_repair_input.jadpo" => swap(
                    &swap(
                        text,
                        "    mechanic_id: Mechanic.id\n",
                        "    mechanic_id: Mechanic.id\n    parts: List<PartWanted>\n",
                    ),
                    "use repairs/entities { Mechanic }\n",
                    "use repairs/entities { Mechanic }\nuse repairs/types { PartWanted }\n",
                ),
                "domains/repairs/routes/api_repairs.jadpo" => swap(
                    &swap(
                        &swap(
                            text,
                            "    /// Books one.\n",
                            "    /// What the shop has.\n    GET /parts {\n        authentication: RouteAuthentication.none\n        output: List<PartView>\n        run: list_parts()\n    }\n\n    /// Books one.\n",
                        ),
                        "MechanicView, RepairView }",
                        "MechanicView, PartView, RepairView }",
                    ),
                    "list_mechanics }",
                    "list_mechanics, list_parts }",
                ),
                JOURNEY => swap(
                    &swap(
                        &swap(
                            text,
                            "            who: {\n",
                            "            parts: {\n                fields: {\n                    parts: {\n                        from: GET /api/repairs/parts\n                        name: PartView.name\n                        left: PartView.in_stock\n                    }\n                }\n            }\n            who: {\n",
                        ),
                        "{ MechanicView }",
                        "{ MechanicView, PartView }",
                    ),
                    page.0,
                    page.1,
                ),
                ENGLISH => swap(
                    &swap(
                        text,
                        "                who: ",
                        r#"                parts: "Do you need any parts?" {
                    fields: {
                        parts: "Parts" {
                            none: "Nothing added yet"
                            add: "Add {name}"
                            count: "How many of {name}"
                            remove: "Remove {name}"
                            left: {
                                some: "{in_stock} left"
                                none: "None left"
                                short: "Only {in_stock} left"
                            }
                        }
                    }
                }
                who: "#,
                    ),
                    words.0,
                    words.1,
                ),
                _ => (*text).to_string(),
            };
            ((*path).to_string(), text)
        })
        .collect();
    for (path, text) in [
        (
            "domains/repairs/entities/part.jadpo",
            "/// Something the shop sells.\nentity Part {\n    id: Uuid\n    name: Text\n    in_stock: Int\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
        ),
        (
            "domains/repairs/types/part_view.jadpo",
            "use repairs/entities { Part }\n\n/// A part to choose.\ntype PartView = Output {\n    id: Part.id\n    name: Text\n    in_stock: Int\n}\n",
        ),
        (
            "domains/repairs/types/part_wanted.jadpo",
            "use repairs/entities { Part }\n\n/// A part someone wants, and how many.\ntype PartWanted = Input {\n    part_id: Part.id\n    quantity: Int {\n        min: 1\n        max: 10\n    }\n}\n",
        ),
        (
            "domains/repairs/queries/list_parts.jadpo",
            "use repairs/entities { Part }\nuse repairs/types { PartView }\n\n/// Every part, by name.\nquery list_parts() -> List<PartView> {\n    from: Part\n    order: [Part.name asc]\n    limit: 50\n}\n",
        ),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

#[test]
fn a_basket_is_chosen_and_worded() {
    let same = ("path: ", "path: ");
    let words = ("Add {name}", "Add {name}");
    assert_eq!(with_a_basket(same, words), Vec::<String>::new());
    assert_eq!(
        with_a_basket(same, ("Add {name}", "Add {nmae}")),
        [format!(
            "{ENGLISH} translation.placeholder_unknown: `{{nmae}}` isn't a field of `PartView`"
        )]
    );
    assert_eq!(
        with_a_basket(
            (
                "{\n                    parts: {\n                        from: GET /api/repairs/parts\n                        name: PartView.name\n                        left: PartView.in_stock\n                    }\n                }",
                "[parts]"
            ),
            words
        )
        .iter()
        .filter(|problem| problem.contains("journey."))
        .collect::<Vec<_>>(),
        [&format!(
            "{JOURNEY} journey.form_choices_required: Nothing says what `parts` is chosen from"
        )]
    );
}

/// The app where a mechanic is chosen among those of a workshop, and the fee
/// they were shown is agreed to, with `changes` made to its files.
fn of_a_workshop(changes: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut left: Vec<(&str, &str)> = changes.to_vec();
    let own = [
        (
            "domains/repairs/types/book_repair_input.jadpo",
            vec![
                ("{ Mechanic }", "{ Mechanic, Workshop }"),
                (
                    "    mechanic_id: Mechanic.id\n",
                    "    workshop_id: Workshop.id\n    mechanic_id: Mechanic.id\n    fee: Money\n",
                ),
            ],
        ),
        (
            "domains/repairs/routes/api_repairs.jadpo",
            vec![
                ("{ Repair }", "{ Mechanic, Repair, Workshop }"),
                (
                    "MechanicView, RepairView }",
                    "FeeView, MechanicView, RepairView, WorkshopView }",
                ),
                (
                    "find_repair, list_mechanics }",
                    "find_fee, find_repair, list_mechanics, list_workshops }",
                ),
                (
                    "    GET /mechanics {\n",
                    "    GET /workshops {\n        authentication: RouteAuthentication.none\n        output: List<WorkshopView>\n        run: list_workshops()\n    }\n\n    /// What one asks.\n    GET /mechanics/{mechanic_id: Mechanic.id}/fee {\n        authentication: RouteAuthentication.none\n        output: FeeView\n        run: find_fee(mechanic_id)\n    }\n\n    /// Who works there.\n    GET /workshops/{workshop_id: Workshop.id}/mechanics {\n",
                ),
                ("run: list_mechanics()", "run: list_mechanics(workshop_id)"),
            ],
        ),
        (
            "domains/repairs/entities/mechanic.jadpo",
            vec![
                (
                    "/// Someone",
                    "use repairs/entities { Workshop }\n\n/// Someone",
                ),
                (
                    "    name: Text\n",
                    "    name: Text\n    fee: Money\n    workshop_id: Workshop.id {\n        on_delete: OnDelete.restricted\n    }\n",
                ),
            ],
        ),
        (
            "domains/repairs/queries/list_mechanics.jadpo",
            vec![
                ("{ Mechanic }", "{ Mechanic, Workshop }"),
                (
                    "list_mechanics()",
                    "list_mechanics(workshop_id: Workshop.id)",
                ),
                (
                    "    from: Mechanic\n",
                    "    from: Mechanic\n    where: Mechanic.workshop_id == workshop_id\n",
                ),
            ],
        ),
        (
            JOURNEY,
            vec![
                (
                    "{ MechanicView }",
                    "{ FeeView, MechanicView, WorkshopView }",
                ),
                (
                    "            who: {\n",
                    "            place: {\n                fields: {\n                    workshop_id: {\n                        from: GET /api/repairs/workshops\n                        name: WorkshopView.name\n                    }\n                }\n            }\n            who: {\n",
                ),
                (
                    "GET /api/repairs/mechanics\n",
                    "GET /api/repairs/workshops/{workshop_id}/mechanics\n",
                ),
                (
                    "        if_refused: {\n            MechanicBusy: {\n                back_to: mechanic_id\n",
                    "        agrees_to: {\n            fee: {\n                from: GET /api/repairs/mechanics/{mechanic_id}/fee\n                name: FeeView.fee\n            }\n        }\n        if_refused: {\n            MechanicBusy: {\n                back_to: check\n",
                ),
            ],
        ),
        (
            ENGLISH,
            vec![
                (
                    "                who: ",
                    "                place: \"Where?\" {\n                    fields: {\n                        workshop_id: \"Workshop\" {\n                            none: \"None are open.\"\n                        }\n                    }\n                }\n                who: ",
                ),
                (
                    "            check: ",
                    "            agrees_to: {\n                fee: \"To pay\"\n            }\n            check: ",
                ),
            ],
        ),
    ];
    let added = [
        (
            "domains/repairs/entities/workshop.jadpo",
            "/// Where bicycles are mended.\nentity Workshop {\n    id: Uuid\n    name: Text\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
        ),
        (
            "domains/repairs/types/workshop_view.jadpo",
            "use repairs/entities { Workshop }\n\n/// A workshop to choose.\ntype WorkshopView = Output {\n    id: Workshop.id\n    name: Text\n}\n",
        ),
        (
            "domains/repairs/types/fee_view.jadpo",
            "/// What a mechanic asks.\ntype FeeView = Output {\n    name: Text\n    fee: Money\n}\n",
        ),
        (
            "domains/repairs/queries/list_workshops.jadpo",
            "use repairs/entities { Workshop }\nuse repairs/types { WorkshopView }\n\n/// Every workshop, by name.\nquery list_workshops() -> List<WorkshopView> {\n    from: Workshop\n    order: [Workshop.name asc]\n    limit: 50\n}\n",
        ),
        (
            "domains/repairs/queries/find_fee.jadpo",
            "use repairs/entities { Mechanic, MechanicNotFound }\nuse repairs/types { FeeView }\n\n/// What one asks.\nquery find_fee(mechanic_id: Mechanic.id) fails MechanicNotFound -> FeeView {\n    from: Mechanic\n    where: Mechanic.id == mechanic_id\n    missing: MechanicNotFound\n}\n",
        ),
    ];
    for (path, text) in FILES.iter().chain(&added) {
        let mut text = (*text).to_string();
        for (from, to) in own
            .iter()
            .filter(|(held, _)| held == path)
            .flat_map(|(_, all)| all)
        {
            assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
            text = text.replace(from, to);
        }
        left.retain(|(from, to)| {
            let here = text.matches(from).count() == 1;
            if here {
                text = text.replace(from, to);
            }
            !here
        });
        files.push(((*path).to_string(), text));
    }
    assert!(left.is_empty(), "{left:?}");
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

#[test]
fn choices_may_depend_on_an_answer_to_an_earlier_step() {
    assert_eq!(of_a_workshop(&[]), Vec::<String>::new());
    let refused = |changes: &[(&str, &str)]| {
        assert_eq!(
            of_a_workshop(changes),
            [format!(
                "{JOURNEY} journey.route_invalid: Nothing gives `from:` its `{{workshop_id}}`"
            )]
        );
    };
    let place = "            place: {\n                fields: {\n                    workshop_id: {\n                        from: GET /api/repairs/workshops\n                        name: WorkshopView.name\n                    }\n                }\n            }\n";
    // Asked in the same step, which is drawn whole.
    let both = format!("{place}            who: {{\n                fields: {{\n");
    let together = "            who: {\n                fields: {\n                    workshop_id: {\n                        from: GET /api/repairs/workshops\n                        name: WorkshopView.name\n                    }\n";
    refused(&[(&both, together)]);
    // One that may have no answer.
    refused(&[(
        "    workshop_id: Workshop.id\n",
        "    workshop_id: Workshop.id {\n        optional: true\n    }\n",
    )]);
}

#[test]
fn what_someone_agrees_to_is_shown_and_never_asked_for() {
    let agreed = "        agrees_to: {\n            fee: {\n                from: GET /api/repairs/mechanics/{mechanic_id}/fee\n                name: FeeView.fee\n            }\n        }\n";
    let one = |changes: &[(&str, &str)], message: &str| {
        let problems = of_a_workshop(changes);
        // An import only the changed line used is a problem of its own.
        let wanted = format!("{JOURNEY} {message}");
        assert!(problems.contains(&wanted), "{problems:#?}");
    };
    one(
        &[(agreed, "")],
        "journey.form_field_missing: The form never asks for `fee`",
    );
    one(
        &[("name: FeeView.fee", "name: FeeView.name")],
        "journey.form_invalid: `FeeView.name` isn't what `fee` takes",
    );
    one(
        &[("[bicycle, note]", "[bicycle, note, fee]")],
        "journey.form_invalid: `fee` is asked for twice",
    );
    one(
        &[("                name: FeeView.fee\n", "")],
        "journey.form_invalid: `fee` doesn't say what is shown",
    );
    one(
        &[(
            "GET /api/repairs/mechanics/{mechanic_id}/fee",
            "GET /api/repairs/workshops",
        )],
        "journey.route_invalid: `GET /api/repairs/workshops` doesn't return one record",
    );
    one(
        &[(
            "            fee: {\n                from: GET /api/repairs/mechanics/{mechanic_id}/fee\n                name: FeeView.fee\n            }\n",
            "",
        )],
        "journey.form_field_missing: The form never asks for `fee`",
    );
}

#[test]
fn going_back_to_check_needs_something_new_there() {
    let problems = with(&[(
        "            MechanicBusy: {\n                back_to: mechanic_id",
        "            MechanicBusy: {\n                back_to: check",
    )]);
    assert_eq!(
        problems,
        [format!(
            "{JOURNEY} journey.form_refusal: Nothing on the page `check` could have changed"
        )]
    );
}

#[test]
fn a_form_lists_what_goes_with_the_answers() {
    let steps = "        on_submit: ";
    let one = |check: &str, message: &str| {
        let written = format!("        check: {{\n{check}        }}\n{steps}");
        let problems = of_a_workshop(&[(steps, &written)]);
        let wanted = format!("{JOURNEY} {message}");
        assert!(problems.contains(&wanted), "{problems:#?}");
    };
    let load = "            load: GET /api/repairs/workshops\n";
    one(
        "",
        "journey.form_invalid: `check:` doesn't say what it lists",
    );
    one(
        &format!("{load}            rows: WorkshopView.name\n"),
        "journey.form_invalid: `GET /api/repairs/workshops` returns the list itself",
    );
    one(
        "            load: GET /api/repairs/mechanics/{mechanic_id}/fee\n",
        "journey.form_invalid: `check:` doesn't say which list it shows",
    );
    one(
        &format!("{load}            each: {{\n                goes_to: /\n            }}\n"),
        "journey.form_invalid: A row here only shows something",
    );
    // Its words are asked for.
    let listed = format!("        check: {{\n{load}        }}\n{steps}");
    let problems = of_a_workshop(&[(steps, &listed)]);
    for word in ["check.each", "check.none"] {
        assert!(
            problems.iter().any(|problem| problem.contains(word)),
            "{word}: {problems:#?}"
        );
    }
}

const ANSWERS: &str = "domains/repairs/types/book_repair_input.jadpo";

/// The problems with a form that also asks for each of `asked`, a field
/// with its type and what the form says of it.
fn asking(asked: &[(&str, &str, &str)]) -> Vec<String> {
    let of = |write: &dyn Fn(&(&str, &str, &str)) -> String| {
        asked.iter().map(write).collect::<Vec<_>>().join("\n")
    };
    let page = PAGE.replace(
        "fields: [bicycle, note]",
        &format!(
            "fields: {{\nbicycle: {{}}\nnote: {{}}\n{}\n}}",
            of(&|(name, _, says)| format!("{name}: {{{says}}}"))
        ),
    );
    let mut files = FILES.to_vec();
    files.retain(|(path, _)| *path != JOURNEY);
    files.push((JOURNEY, &page));
    let held = |path: &str| {
        let mut found = FILES.iter().filter(|(held, _)| *held == path);
        found.next().expect("a file").1
    };
    let input = held(ANSWERS).replace(
        "    bicycle: Text\n",
        &format!(
            "    bicycle: Text\n{}\n",
            of(&|(name, ty, _)| format!("{name}: {ty}"))
        ),
    );
    let english = held(ENGLISH).replace(
        "bicycle: \"Which bicycle is it?\"\n",
        &format!(
            "bicycle: \"Which bicycle is it?\"\n{}\n",
            of(&|(name, _, _)| format!("{name}: \"{name}\""))
        ),
    );
    for (path, text) in &mut files {
        match *path {
            ANSWERS => *text = &input,
            ENGLISH => *text = &english,
            _ => {}
        }
    }
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

fn refused(asked: &[(&str, &str, &str)], message: &str) {
    assert_eq!(
        asking(asked),
        [format!("{JOURNEY} journey.form_invalid: {message}")]
    );
}

const FEW: &str = "Int { min: 1 max: 5 }";
const SLIDER: &str = "shown_as: Control.slider";

#[test]
fn an_answer_may_say_what_it_is_given_with() {
    let code = "Text { min_length: 6 max_length: 6 }";
    let fine: [&[_]; 6] = [
        &[("hours", FEW, SLIDER)],
        &[("hours", FEW, "shown_as: Control.stars")],
        &[("hours", code, "shown_as: Control.code")],
        &[
            ("low", FEW, "shown_as: Control.slider\nup_to: high"),
            ("high", FEW, SLIDER),
        ],
        &[
            ("low", "LocalTime", "up_to: high"),
            ("high", "LocalTime", ""),
        ],
        &[
            ("low", "Decimal", "up_to: high"),
            ("high", "Decimal { optional: true }", ""),
        ],
    ];
    for asked in fine {
        assert_eq!(asking(asked), Vec::<String>::new(), "{asked:?}");
    }
    refused(
        &[("hours", FEW, "shown_as: Control.slidr")],
        "`shown_as:` doesn't say what the answer is given with",
    );
    for (ty, control) in [
        ("Int", "slider"),
        ("Text", "slider"),
        ("Int { min: 0 max: 5 }", "stars"),
        ("Int { min: 1 max: 11 }", "stars"),
        ("Text { max_length: 6 }", "code"),
        (FEW, "code"),
    ] {
        refused(
            &[("hours", ty, &format!("shown_as: Control.{control}"))],
            &format!("`hours` can't be shown as `Control.{control}`"),
        );
    }
}

#[test]
fn a_slider_that_may_be_left_out_says_what_it_is_then() {
    let optional = "Int { min: 1 max: 5 optional: true }";
    refused(
        &[("hours", optional, SLIDER)],
        "Nobody could leave `hours` out",
    );
    let known = "Int { min: 1 max: 5 default: 2 }";
    assert_eq!(asking(&[("hours", known, SLIDER)]), Vec::<String>::new());
}

#[test]
fn a_range_goes_up_to_the_answer_after_it() {
    let after = "`low` doesn't go up to the answer after it";
    refused(&[("low", FEW, "up_to: high")], after);
    refused(
        &[
            ("low", FEW, "up_to: high"),
            ("other", FEW, ""),
            ("high", FEW, ""),
        ],
        after,
    );
    let unlike = "`low` and `high` aren't the two ends of a range";
    for (first, second, shown) in [
        (FEW, "Decimal", ""),
        ("Text", "Text", ""),
        ("CalendarDate", "LocalDateTime", ""),
        (FEW, FEW, SLIDER),
    ] {
        refused(
            &[("low", first, "up_to: high"), ("high", second, shown)],
            unlike,
        );
    }
}

/// The repairs of the other tests, where a photo of the bicycle is sent too
/// (area 22, "Sending a file"; chunk PG14).
fn with_a_photo(edits: &[(&str, &str)]) -> Vec<String> {
    let changes = [
        (
            "application {\n",
            "application {\n    connections: {\n        photos: {\n            driver: Driver.disk\n            path: \"/var/lib/repairs\"\n        }\n    }\n",
        ),
        (
            "    note: Text?\n    mechanic_id",
            "    note: Text?\n    photo: File {\n        store: photos\n        max_size: 5mb\n        types: [FileType.jpeg]\n    }\n    mechanic_id",
        ),
        (
            "type BookRepairInput = Input {\n",
            "type BookRepairInput = Input {\n    photo: FileUpload\n",
        ),
        (
            "            note: input.note\n",
            "            note: input.note\n            photo: input.photo\n",
        ),
        ("{ book_repair }", "{ any_slot, book_repair, photo_slot }"),
        (
            "    /// Books one.\n",
            "    /// Where its photo goes.\n    POST /slots {\n        authentication: RouteAuthentication.none\n        output: UploadSlot\n        run: photo_slot()\n    }\n\n    /// Where one's new photo goes.\n    POST /{repair_id: Repair.id}/slots {\n        authentication: RouteAuthentication.none\n        output: UploadSlot\n        run: any_slot(repair_id)\n    }\n\n    /// Books one.\n",
        ),
        (
            "fields: [bicycle, note]",
            "fields: {\n                    bicycle: {}\n                    note: {}\n                    photo: {\n                        from: POST /api/repairs/slots\n                    }\n                }",
        ),
        (
            "bicycle: \"Which bicycle is it?\"\n",
            "bicycle: \"Which bicycle is it?\"\n                        photo: \"A photo of it\"\n",
        ),
    ];
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    files.push((
        "domains/repairs/actions/photo_slot.jadpo",
        "use repairs/entities { Repair }\n\n/// Where a photo goes.\naction photo_slot() -> UploadSlot {\n    return Repair.photo_upload()\n}\n".to_string(),
    ));
    files.push((
        "domains/repairs/actions/any_slot.jadpo",
        "use repairs/actions { photo_slot }\nuse repairs/entities { Repair }\n\n/// Where a repair's new photo goes.\naction any_slot(repair_id: Repair.id) -> UploadSlot {\n    return photo_slot()\n}\n".to_string(),
    ));
    for (from, to) in changes.iter().chain(edits) {
        let mut met = false;
        for (_, text) in &mut files {
            met |= text.contains(from);
            *text = text.replace(from, to);
        }
        assert!(met, "nothing has {from}");
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|one| !one.contains("record.out_of_date"));
    found
}

#[test]
fn a_file_goes_where_a_route_says() {
    assert_eq!(with_a_photo(&[]), Vec::<String>::new());
    let from = "from: POST /api/repairs/slots";
    let told = |edits: &[(&str, &str)], says: &str| {
        let found = with_a_photo(edits);
        assert!(
            found
                .iter()
                .any(|one| one.contains(&format!("journey.form_file: {says}"))),
            "{found:?}"
        );
    };
    told(
        &[(
            "photo: {\n                        from: POST /api/repairs/slots\n                    }",
            "photo: {}",
        )],
        "Nothing says where `photo` goes",
    );
    // A route that gives no slot, or that wants something first.
    told(
        &[(from, "from: POST /api/repairs")],
        "`POST /api/repairs` doesn't just give a slot",
    );
    told(
        &[(from, "from: POST /api/repairs/{repair_id}/slots")],
        "Nothing gives `POST /api/repairs/{repair_id}/slots` its `{repair_id}`",
    );
    told(
        &[(
            from,
            "from: POST /api/repairs/slots\n                        name: MechanicView.name",
        )],
        "`photo` is a file, which takes only `from:`",
    );
    told(
        &[("max_size: 5mb", "max_size: 101mb")],
        "`Repair.photo` is too large to send from a page",
    );
}
