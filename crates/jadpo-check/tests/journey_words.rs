//! Area 22's words, in the checker: a page holds none, so each stage's title
//! and text are in its domain's language files, nested as the journey is,
//! and are translations like any other: every supported locale has them,
//! what a wording may write is what the page's route returns, and a
//! translation service is sent them and gives them back.

use jadpo_check::translations::exchange::{Wording, catalogue, file_for, write_members};
use jadpo_check::translations::sources::{Entry, hash, record_path, render};
use jadpo_db::{Database, Layout};

use crate::support;

const APP: &str = "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb, Locale.de_de]\n}\n";

const FILES: [(&str, &str); 7] = [
    ("app.jadpo", APP),
    (
        "domains/repairs/types/repair_stage.jadpo",
        "/// Where a repair is.\ntype RepairStage = Enum {\n    booked\n    mended\n}\n",
    ),
    (
        "domains/repairs/entities/repair.jadpo",
        "use repairs/types { RepairStage }\n\n/// A bicycle left to be mended.\nentity Repair {\n    id: Uuid\n    bicycle: Text\n    stage: RepairStage\n\n    lifecycle: {\n        initial: {\n            stage: RepairStage.booked\n        }\n        transitions: {\n            finish: {\n                when: stage == RepairStage.booked\n                set: {\n                    stage: RepairStage.mended\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/repairs/types/repair_view.jadpo",
        "use repairs/types { RepairStage }\n\n/// A repair as its owner sees it.\ntype RepairView = Output {\n    bicycle: Text\n    stage: RepairStage\n}\n",
    ),
    (
        "domains/repairs/queries/find_repair.jadpo",
        "use repairs/entities { Repair, RepairNotFound }\nuse repairs/types { RepairView }\n\n/// One repair.\nquery find_repair(repair_id: Repair.id) fails RepairNotFound -> RepairView {\n    from: Repair\n    where: Repair.id == repair_id\n    missing: RepairNotFound\n}\n",
    ),
    (
        "domains/repairs/routes/api_repairs.jadpo",
        "use repairs/entities { Repair }\nuse repairs/types { RepairView }\nuse repairs/queries { find_repair }\n\n/// Repairs.\nroutes ApiRepairs {\n    prefix: /api/repairs\n\n    /// One repair.\n    GET /{repair_id: Repair.id} {\n        authentication: RouteAuthentication.none\n        output: RepairView\n        run: find_repair(repair_id)\n    }\n}\n",
    ),
    (
        "domains/repairs/journeys/book_repair.jadpo",
        "use repairs/entities { Repair }\n\n/// Someone books a repair and collects their bicycle.\njourney BookRepair {\n    path: /repairs/{repair_id}\n    load: GET /api/repairs/{repair_id}\n\n    stages: Repair.stage {\n        booked: {\n            waits_for: {\n                workshop: 3d\n            }\n        }\n        mended: {\n            ends: Ending.goal\n        }\n    }\n}\n",
    ),
];

const EN: &str = "domains/repairs/translations/en_gb.jadpo";
const DE: &str = "domains/repairs/translations/de_de.jadpo";

const ENGLISH: &str = r#"translations {
    book_repair: {
        stages: {
            booked: "We're mending it" {
                say: "Your {bicycle} is with us."
            }
            mended: "Ready to ride"
        }
    }
    repair_not_found: "We can't find that repair."
}
"#;

const GERMAN: &str = r#"translations {
    book_repair: {
        stages: {
            booked: "Wir reparieren es" {
                say: "{bicycle} ist bei uns."
            }
            mended: "Fertig"
        }
    }
    repair_not_found: "Diese Reparatur gibt es nicht."
}
"#;

fn files<'a>(english: &'a str, german: Option<&'a str>) -> Vec<(&'a str, &'a str)> {
    let mut files = FILES.to_vec();
    files.push((EN, english));
    files.extend(german.map(|german| (DE, german)));
    files
}

fn problems(english: &str, german: Option<&str>) -> Vec<String> {
    support::problems(Layout::Project, &files(english, german))
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        // Jadpo ships none of its own messages in German.
        .filter(|problem| !problem.contains("translation.jadpo_missing"))
        .collect()
}

/// The problems with `from` in the English words written `to`.
fn with(from: &str, to: &str) -> Vec<String> {
    assert_eq!(ENGLISH.matches(from).count(), 1, "{from}");
    problems(&ENGLISH.replace(from, to), Some(GERMAN))
}

#[test]
fn every_stage_is_worded_in_every_language() {
    assert_eq!(problems(ENGLISH, Some(GERMAN)), Vec::<String>::new());
}

#[test]
fn a_stage_with_no_title_is_refused() {
    let found = with("            mended: \"Ready to ride\"\n", "");
    assert_eq!(
        found,
        [format!(
            "{EN} translation.wording_missing: `book_repair.stages.mended` has no wording in `{EN}`"
        )]
    );
}

#[test]
fn a_language_with_no_file_is_refused() {
    let found = problems(ENGLISH, None);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("translation.file_missing"), "{found:?}");
}

#[test]
fn text_one_language_has_the_others_have_too() {
    let german = GERMAN.replace(
        " {\n                say: \"{bicycle} ist bei uns.\"\n            }",
        "",
    );
    assert_eq!(
        problems(ENGLISH, Some(&german)),
        [format!(
            "{DE} translation.wording_missing: `book_repair.stages.booked.say` has no wording in `{DE}`"
        )]
    );
}

#[test]
fn a_stage_needs_no_text_when_no_language_has_any() {
    let without = |words: &str, text: &str| words.replace(text, "");
    let english = without(
        ENGLISH,
        " {\n                say: \"Your {bicycle} is with us.\"\n            }",
    );
    let german = without(
        GERMAN,
        " {\n                say: \"{bicycle} ist bei uns.\"\n            }",
    );
    assert_eq!(problems(&english, Some(&german)), Vec::<String>::new());
}

#[test]
fn words_for_no_stage_are_refused() {
    let found = with(
        "            mended: \"Ready to ride\"\n",
        "            mended: \"Ready to ride\"\n            painted: \"Painted\"\n",
    );
    assert_eq!(
        found,
        [format!(
            "{EN} translation.member_unknown: `book_repair.stages.painted` words nothing"
        )]
    );
}

#[test]
fn a_wording_writes_only_what_the_route_returns() {
    let found = with("{bicycle}", "{colour}");
    assert_eq!(
        found,
        [format!(
            "{EN} translation.placeholder_unknown: `{{colour}}` isn't a field of `RepairView`"
        )]
    );
}

#[test]
fn a_title_is_a_string() {
    let found = with("mended: \"Ready to ride\"", "mended: 3");
    assert!(
        found
            .iter()
            .any(|p| p.contains("translation.wording_shape")),
        "{found:?}"
    );
}

#[test]
fn a_journey_with_a_mistake_says_nothing_of_its_words() {
    let mut files = files(ENGLISH, Some(GERMAN));
    let broken = FILES[6].1.replace("Ending.goal", "3");
    files.retain(|(path, _)| *path != FILES[6].0);
    files.push((FILES[6].0, &broken));
    let found: Vec<String> = support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("translation.jadpo_missing"))
        .collect();
    assert!(found.iter().any(|p| p.contains("journey.")), "{found:?}");
    assert!(
        !found.iter().any(|p| p.contains("translation.")),
        "{found:?}"
    );
}

#[test]
fn a_translation_service_is_sent_each_wording() {
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files(ENGLISH, Some(GERMAN)));
    let found = catalogue(&db, project).expect("locales");
    let ids: Vec<String> = found.entries.iter().map(|entry| entry.id(None)).collect();
    for id in [
        "repairs.book_repair.stages.booked",
        "repairs.book_repair.stages.booked.say",
        "repairs.book_repair.stages.mended",
    ] {
        assert!(ids.iter().any(|seen| seen == id), "{id}: {ids:?}");
    }
    let text = found
        .entries
        .iter()
        .find(|entry| entry.member == "book_repair.stages.booked.say")
        .expect("the text");
    assert_eq!(text.placeholders, ["bicycle", "stage"]);
    assert!(text.description.is_some());
}

/// What the German file holds once `changes` come back from a service.
fn written(german: Option<&str>, changes: &[(&str, &str)]) -> String {
    let db = Database::default();
    let project = support::project(&db, Layout::Project, &files(ENGLISH, german));
    let changes: Vec<_> = changes
        .iter()
        .map(|(name, text)| {
            (
                None,
                format!("book_repair.stages.{name}"),
                Wording::Text((*text).to_string()),
            )
        })
        .collect();
    let file = file_for(&db, project, "repairs", "de_de");
    let out = write_members(file.zip(german), &changes);
    jadpo_fmt::format_file(&out).expect("the file parses")
}

/// The journey's German words alone.
fn german() -> String {
    GERMAN.replace(
        "    repair_not_found: \"Diese Reparatur gibt es nicht.\"\n",
        "",
    )
}

const BACK: [(&str, &str); 3] = [
    ("booked", "Wir reparieren es"),
    ("booked.say", "{bicycle} ist bei uns."),
    ("mended", "Fertig"),
];

#[test]
fn what_comes_back_is_written_where_it_nests() {
    // No file, one with nothing of the journey's, and ones with some of it.
    assert_eq!(written(None, &BACK), german());
    assert_eq!(written(Some("translations {\n}\n"), &BACK), german());
    assert_eq!(
        written(
            Some(
                "translations {\n    book_repair: {\n        stages: {\n            booked: \"Alt\"\n        }\n    }\n}\n"
            ),
            &BACK
        ),
        german()
    );
    assert_eq!(
        written(
            Some(
                "translations {\n    book_repair: {\n        stages: {\n            booked: {\n                say: \"Alt\"\n            }\n        }\n    }\n}\n"
            ),
            &BACK
        ),
        german()
    );
    assert_eq!(written(Some(GERMAN), &BACK), GERMAN);
}

#[test]
fn words_that_changed_make_their_translation_stale() {
    let entry = |member: &str, from: &str, wording: &str| Entry {
        locale: "de_de".to_string(),
        member: member.to_string(),
        from: hash(from),
        wording: hash(wording),
        accepted: true,
    };
    let record = |booked: &str| {
        render(&[
            entry("book_repair.stages.booked", booked, "Wir reparieren es"),
            entry(
                "book_repair.stages.booked.say",
                "Your {bicycle} is with us.",
                "{bicycle} ist bei uns.",
            ),
            entry("book_repair.stages.mended", "Ready to ride", "Fertig"),
            entry(
                "repair_not_found",
                "We can't find that repair.",
                "Diese Reparatur gibt es nicht.",
            ),
        ])
    };
    let stale = |booked: &str| -> Vec<String> {
        let db = Database::default();
        let path = record_path("repairs");
        let record = record(booked);
        let project = support::project_with_records(
            &db,
            Layout::Project,
            &files(ENGLISH, Some(GERMAN)),
            &[(path.as_str(), record.as_str())],
        );
        jadpo_check::check(&db, project)
            .iter()
            .filter(|found| found.rule.id.starts_with("translation.s"))
            .map(|found| format!("{} {}", found.rule.id, found.message))
            .collect()
    };
    assert_eq!(stale("We're mending it"), Vec::<String>::new());
    assert_eq!(
        stale("It's in the workshop"),
        [
            "translation.stale `book_repair.stages.booked` in `de_de` was translated from `en_gb` wording that has since changed"
        ]
    );
}
