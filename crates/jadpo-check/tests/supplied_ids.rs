//! Ids the client makes (area 5, "Ids the client makes"; area 6, "A create
//! that gives its `id`"; chunk F2), in the checker: an entity's `id` opts
//! in with `supplied: true`, on a `Uuid` pinning no version but 7; a create
//! may then give it, typed `Entity.id`, and maps the taken id under
//! `Entity.id` in `conflict:`; nothing else sets it; Redis can't keep one;
//! and the API record, and so OpenAPI, is unchanged by it.

use crate::support;

use jadpo_db::{Database, Layout};

const NAMES: &str = "type NoteBody = Text {\n    max_length: 200\n}\n\ntype NoteIdTaken = Failure {\n    kind: FailureKind.conflict\n}\n\n";

fn note(id: &str) -> String {
    format!("entity Note {{\n{id}    body: NoteBody\n}}\n\n")
}

const SUPPLIED: &str = "    id: Uuid {\n        supplied: true\n    }\n";

fn rules(source: &str) -> Vec<String> {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &format!("{NAMES}{source}"))],
    );
    jadpo_check::check(&db, project)
        .iter()
        .map(|d| d.rule.id.to_string())
        .collect()
}

const NONE: &[&str] = &[];

const MAPPED: &str = "        conflict: {\n            Note.id: NoteIdTaken\n        }\n";

fn add(set: &str, conflict: &str) -> String {
    format!(
        "action add(note_id: Note.id, body: Note.body) fails NoteIdTaken -> Note {{\n    return attempt Note.create {{\n        set: {{\n{set}            body: body\n        }}\n{conflict}    }}\n}}\n"
    )
}

const GIVES_ID: &str = "            id: note_id\n";

#[test]
fn a_create_gives_a_supplied_id_and_maps_a_taken_one() {
    assert_eq!(
        rules(&format!("{}{}", note(SUPPLIED), add(GIVES_ID, MAPPED))),
        NONE
    );
    assert_eq!(
        rules(&format!("{}{}", note(SUPPLIED), add(GIVES_ID, ""))),
        ["data.conflict_unmapped"],
        "a taken id is a conflict the create maps"
    );
    let generated = "action jot(body: Note.body) -> Note {\n    return Note.create {\n        set: {\n            body: body\n        }\n    }\n}\n";
    assert_eq!(
        rules(&format!("{}{generated}", note(SUPPLIED))),
        NONE,
        "a create that leaves it out gets a generated one"
    );
    assert_eq!(
        rules(&format!("{}{}", note(SUPPLIED), add("", MAPPED))),
        ["data.conflict_cannot_break"],
        "a generated id is held by no record"
    );
}

#[test]
fn only_an_entity_whose_id_is_supplied_takes_one() {
    assert_eq!(
        rules(&format!("{}{}", note("    id: Uuid\n"), add(GIVES_ID, ""))),
        ["data.set_generated_field"]
    );
}

#[test]
fn nothing_but_a_create_sets_a_supplied_id() {
    let update = "action move(note: Note, note_id: Note.id) -> Note {\n    return Note.update(note) {\n        set: {\n            id: note_id\n        }\n    }\n}\n";
    assert_eq!(
        rules(&format!("{}{update}", note(SUPPLIED))),
        ["data.set_generated_field"]
    );
    let patch = "type NoteChanges = Input {\n    pick: [Note.id, Note.body]\n    optional: all\n}\n\naction edit(note: Note, changes: NoteChanges) -> Note {\n    return Note.update(note) {\n        patch: changes\n    }\n}\n";
    assert_eq!(
        rules(&format!("{}{patch}", note(SUPPLIED))),
        ["data.set_generated_field"]
    );
}

#[test]
fn supplied_is_a_setting_of_an_entity_s_id_alone() {
    let body =
        "entity Note {\n    id: Uuid\n    body: NoteBody {\n        supplied: true\n    }\n}\n";
    assert_eq!(rules(body), ["type.unknown_setting"]);
    let object = "type Draft = Object {\n    id: Uuid {\n        supplied: true\n    }\n}\n";
    assert_eq!(rules(object), ["type.unknown_setting"]);
    assert_eq!(
        rules(&note("    id: Uuid {\n        supplied: 1\n    }\n")),
        ["type.setting_value"]
    );
}

#[test]
fn an_id_type_pinning_another_version_can_t_be_supplied() {
    let pinned = "type NoteId = Uuid {\n    version: UuidVersion.v4\n}\n\n";
    assert_eq!(
        rules(&format!(
            "{pinned}{}",
            note("    id: NoteId {\n        supplied: true\n    }\n")
        )),
        ["data.identity_type"]
    );
    let own = "type NoteId = Uuid {\n    version: UuidVersion.v7\n}\n\n";
    assert_eq!(
        rules(&format!(
            "{own}{}",
            note("    id: NoteId {\n        supplied: true\n    }\n")
        )),
        NONE
    );
}

#[test]
fn redis_can_t_keep_a_supplied_id() {
    let files: &[(&str, &str)] = &[
        (
            "app.jadpo",
            "application {\n    connections: {\n        drafts: {\n            driver: Driver.redis\n            url: config.redis_url\n        }\n    }\n}\n",
        ),
        (
            "config.jadpo",
            "type RedisUrl = Text {\n    secret: true\n}\n\nconfig {\n    redis_url: RedisUrl\n}\n",
        ),
        (
            "domains/notes/entities/draft.jadpo",
            "/// A draft, kept for a day.\nentity Draft {\n    id: Uuid {\n        supplied: true\n    }\n\n    store: drafts\n    expires_after: 1d\n}\n",
        ),
    ];
    let found = support::rules(Layout::Project, files);
    assert!(
        found.iter().any(|rule| rule == "data.redis_unsupported"),
        "{found:?}"
    );
}

#[test]
fn the_api_record_is_unchanged_by_it() {
    let files = |id: &str| -> Vec<(&'static str, String)> {
        vec![
            ("app.jadpo", "application {}\n".to_string()),
            (
                "domains/notes/entities/note.jadpo",
                format!("/// A note a phone makes.\nentity Note {{\n{id}\n    policy: {{\n        create: [Access.public]\n        read: [Access.public]\n    }}\n}}\n"),
            ),
            (
                "domains/notes/types/note_view.jadpo",
                "use notes/entities { Note }\n\n/// A note as anyone sees it.\ntype NoteView = Output {\n    pick: [Note.id]\n}\n".to_string(),
            ),
            (
                "domains/notes/queries/one_note.jadpo",
                "use notes/entities { Note, NoteNotFound }\nuse notes/types { NoteView }\n\n/// One note.\nquery one_note(note_id: Note.id) fails NoteNotFound -> NoteView {\n    from: Note\n    where: Note.id == note_id\n    missing: NoteNotFound\n}\n".to_string(),
            ),
            (
                "domains/notes/routes/notes.jadpo",
                "use notes/entities { Note }\nuse notes/types { NoteView }\nuse notes/queries { one_note }\n\n/// Notes.\nroutes Notes {\n    prefix: /notes\n\n    /// One note.\n    GET /{note_id: Note.id} {\n        authentication: RouteAuthentication.none\n        output: NoteView\n        run: one_note(note_id)\n    }\n}\n".to_string(),
            ),
        ]
    };
    let record = |id: &str| {
        let owned = files(id);
        let borrowed: Vec<(&str, &str)> = owned.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let db = Database::default();
        let project = support::project(&db, Layout::Project, &borrowed);
        jadpo_check::routes::record::record_texts(&db, project)
            .get("main")
            .cloned()
            .expect("a record")
    };
    // A route that takes a `Note.id` keeps its entry, its key included.
    assert_eq!(record("    id: Uuid\n"), record(SUPPLIED));
}
