//! Area 16, "An engine instead of PostgreSQL" (chunk C4): `search: {
//! store: }` names a connection whose package provides `search`, mapped
//! in `provides/search.jadpo` onto the package's own operations as data;
//! a `matches` query on such an entity may only filter by equality on what
//! the engine's documents hold, and gives its records best first.

use crate::support;

use jadpo_db::Layout;

const HOME: &str = "shared/providers/open_search/v1";

/// The OpenSearch package the CLI's tests hold, as the app's own
/// integration.
const PACKAGE: [(&str, &str); 19] = [
    (
        "package.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/package.jadpo"),
    ),
    (
        "provider.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/provider.jadpo"),
    ),
    (
        "resources/documents.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/resources/documents.jadpo"
        ),
    ),
    (
        "failures/not_found.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/failures/not_found.jadpo"
        ),
    ),
    (
        "libraries/open_search.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/libraries/open_search.jadpo"
        ),
    ),
    (
        "types/update_document.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/update_document.jadpo"
        ),
    ),
    (
        "types/delete_document.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/delete_document.jadpo"
        ),
    ),
    (
        "types/document_result.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/document_result.jadpo"
        ),
    ),
    (
        "types/search_request.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/search_request.jadpo"
        ),
    ),
    (
        "types/search_asked.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/search_asked.jadpo"
        ),
    ),
    (
        "types/search_body.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/types/search_body.jadpo"),
    ),
    (
        "types/bool_query.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/types/bool_query.jadpo"),
    ),
    (
        "types/simple_query.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/simple_query.jadpo"
        ),
    ),
    (
        "types/simple_query_string.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/simple_query_string.jadpo"
        ),
    ),
    (
        "types/term_filter.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/types/term_filter.jadpo"),
    ),
    (
        "types/search_response.jadpo",
        include_str!(
            "../../jadpo-cli/tests/fixtures/packages/open_search/types/search_response.jadpo"
        ),
    ),
    (
        "types/search_hits.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/types/search_hits.jadpo"),
    ),
    (
        "types/search_hit.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/types/search_hit.jadpo"),
    ),
    (
        "provides/search.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/provides/search.jadpo"),
    ),
];

const MAPPING: &str =
    include_str!("../../jadpo-cli/tests/fixtures/packages/open_search/provides/search.jadpo");

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        notes_index: {\n            package: OpenSearch.v1\n            domains: [notes]\n            credential: config.search_token\n            host: config.search_host\n            index: \"notes\"\n        }\n    }\n}\n";

const CONFIG: &str =
    "config {\n    search_host: Url\n    search_token: Text {\n        secret: true\n    }\n}\n";

/// A note searched in `store`, with `query` beside it.
fn note(store: &str) -> String {
    format!(
        "/// What a note says.\ntype NoteText = Text {{\n    max_length: 2000\n}}\n\n/// A note.\nentity Note {{\n    id: Uuid\n    shelf: NoteText\n    body: NoteText\n\n    policy: {{\n        read: [Access.public]\n    }}\n\n    search: {{\n        fields: [body, shelf]\n        language: SearchLanguage.english\n        store: {store}\n    }}\n}}\n"
    )
}

/// Each problem of the project, but for unused declarations, migrations
/// and records, which these projects don't keep.
fn problems(store: &str, query: &str, mapping: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let mut files: Vec<(String, String)> = vec![
        ("app.jadpo".into(), APP.into()),
        ("config.jadpo".into(), CONFIG.into()),
        ("domains/notes/entities/note.jadpo".into(), note(store)),
        ("domains/notes/queries/search_notes.jadpo".into(), query.into()),
        (
            "domains/notes/types/note_view.jadpo".into(),
            "use notes/entities { Note }\n\n/// A note in a list.\ntype NoteView = Output {\n    pick: [Note.id, Note.body]\n}\n".into(),
        ),
    ];
    for (path, text) in PACKAGE {
        let text = if path == "provides/search.jadpo" {
            mapping
        } else {
            text
        };
        if !text.is_empty() {
            files.push((format!("{HOME}/{path}"), text.to_string()));
        }
    }
    for (path, text) in extra {
        files.push(((*path).to_string(), (*text).to_string()));
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !["import.unused", "layout.unused_declaration"]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

const PAGED: &str = "use notes/entities { Note }\nuse notes/types { NoteView }\n\n/// The notes on a shelf whose words match, best first.\nquery search_notes(phrase: SearchText, shelf: Note.shelf, after: PageCursor?) -> Page<NoteView> {\n    from: Note\n    where: Note matches phrase and Note.shelf == shelf\n    page: {\n        size: 10\n        after: after\n    }\n}\n";

#[test]
fn an_engine_named_by_store_searches_with_equality_filters() {
    assert_eq!(
        problems("notes_index", PAGED, MAPPING, &[]),
        Vec::<String>::new()
    );
}

#[test]
fn store_names_a_connection_whose_package_provides_search() {
    let found = problems("nowhere", PAGED, MAPPING, &[]);
    assert!(
        found.iter().any(|problem| problem.contains(
            "search.settings_invalid: `Note`'s search names `nowhere`, which is no connection to a package"
        )),
        "{found:#?}"
    );
    let found = problems("notes_index", PAGED, "", &[]);
    assert!(
        found.iter().any(|problem| problem.contains(
            "search.settings_invalid: `OpenSearch.v1` doesn't provide `search`, so `Note`'s words can't be kept in it"
        )),
        "{found:#?}"
    );
}

#[test]
fn only_equality_on_what_a_document_holds_reaches_an_engine() {
    let other = PAGED.replace("Note.shelf == shelf", "Note.shelf != shelf");
    let found = problems("notes_index", &other, MAPPING, &[]);
    assert!(
        found.iter().any(|problem| problem.contains(
            "query.condition_unsupported: `search_notes` searches `Note` in an engine, which can't compare `shelf` other than by `==`"
        )),
        "{found:#?}"
    );
    let ordered = "use notes/entities { Note }\nuse notes/types { NoteView }\n\n/// The notes whose words match, by shelf.\nquery search_notes(phrase: SearchText) -> List<NoteView> {\n    from: Note\n    where: Note matches phrase\n    order: [Note.shelf asc]\n    limit: 10\n}\n";
    let found = problems("notes_index", ordered, MAPPING, &[]);
    assert!(
        found.iter().any(|problem| problem.contains(
            "query.condition_unsupported: `search_notes` searches `Note` in an engine and orders its records"
        )),
        "{found:#?}"
    );
}

#[test]
fn a_search_mapping_maps_every_operation_as_data() {
    let without_remove = {
        let start = MAPPING.find("    remove: {").expect("remove");
        let end = MAPPING.find("    find: {").expect("find");
        format!("{}{}", &MAPPING[..start], &MAPPING[end..])
    };
    let found = problems("notes_index", PAGED, &without_remove, &[]);
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `provide search` doesn't map `remove:`")),
        "{found:#?}"
    );
    let unknown = MAPPING.replace("gone: [not_found]", "gone: [missing]");
    let found = problems("notes_index", PAGED, &unknown, &[]);
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `documents.delete` has no failure `missing`")),
        "{found:#?}"
    );
    let unsent = MAPPING.replace("size: search.limit", "size: 10");
    let found = problems("notes_index", PAGED, &unsent, &[]);
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `find:` doesn't give `search.limit`")),
        "{found:#?}"
    );
    let misplaced = MAPPING.replace("size: search.limit", "size: search.phrase");
    let found = problems("notes_index", PAGED, &misplaced, &[]);
    assert!(
        found.iter().any(|problem| problem.contains(
            "package.provider_invalid: `search.phrase` doesn't fit a field of type `Int`"
        )),
        "{found:#?}"
    );
}
