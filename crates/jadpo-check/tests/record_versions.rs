//! A record's version (area 6, "A change made from an old copy"; chunk
//! Q16): an entity keeps at most one required `RecordVersion`, which no
//! write sets; `expected_version:` on an update, a transition or a delete
//! takes a value of it and makes the write able to break `Todo.version`,
//! which `conflict:` maps, with no catch-all; a create takes none, a write
//! without it can't break the version, and an entity with none has nothing
//! to expect. The version reaches the graph as the write's
//! `expected_version` site, its arm as the version field's.

use crate::support;

use jadpo_check::types::{callables_of, typed_body};
use jadpo_db::{Database, Layout};
use jadpo_graph::body::{Expr, Node};

const NAMES: &str = "type TodoTitle = Text {\n    max_length: 200\n}\n\ntype TodoChanged = Failure {\n    kind: FailureKind.conflict\n}\n\nentity Todo {\n    id: Uuid\n    title: TodoTitle\n    version: RecordVersion\n    deleted_at: Instant?\n\n    lifecycle: {\n        visible: deleted_at == none\n        transitions: {\n            delete: {\n                when: deleted_at == none\n                set: {\n                    deleted_at: clock.now\n                }\n            }\n        }\n    }\n}\n\n";

fn project(source: &str) -> (Database, jadpo_db::Project) {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &format!("{NAMES}{source}"))],
    );
    (db, project)
}

fn rules(source: &str) -> Vec<String> {
    let (db, project) = project(source);
    jadpo_check::check(&db, project)
        .iter()
        .map(|d| d.rule.id.to_string())
        .collect()
}

const NONE: &[&str] = &[];

const RENAME: &str = "action rename(todo_id: Todo.id, title: Todo.title, version: Todo.version) fails TodoNotFound, TodoChanged -> Todo {\n    return attempt Todo.update(todo_id) {\n        expected_version: version\n        set: {\n            title: title\n        }\n        conflict: {\n            Todo.version: TodoChanged\n        }\n    }\n}\n";

#[test]
fn a_change_from_a_copy_maps_a_stale_version() {
    assert_eq!(rules(RENAME), NONE);
    // A delete, here the lifecycle's `delete` transition, takes it too.
    assert_eq!(
        rules(
            "action remove(todo: Todo, version: Todo.version) fails TodoChanged -> Unit {\n    attempt Todo.delete(todo) {\n        expected_version: version\n        conflict: {\n            Todo.version: TodoChanged\n        }\n    }\n}\n"
        ),
        NONE,
        "a delete"
    );
}

#[test]
fn what_a_version_refuses() {
    // Nothing maps the stale version.
    assert_eq!(
        rules(
            "action rename(todo_id: Todo.id, title: Todo.title, version: Todo.version) fails TodoNotFound -> Todo {\n    return attempt Todo.update(todo_id) {\n        expected_version: version\n        set: {\n            title: title\n        }\n    }\n}\n"
        ),
        ["data.conflict_unmapped"]
    );
    // A write without `expected_version:` can't break it.
    assert_eq!(
        rules(
            "action rename(todo_id: Todo.id, title: Todo.title) fails TodoNotFound, TodoChanged -> Todo {\n    return attempt Todo.update(todo_id) {\n        set: {\n            title: title\n        }\n        conflict: {\n            Todo.version: TodoChanged\n        }\n    }\n}\n"
        ),
        ["data.conflict_cannot_break"]
    );
    // A create has no copy to be out of date.
    assert_eq!(
        rules(
            "action add(title: Todo.title, version: Todo.version) -> Todo {\n    return Todo.create {\n        expected_version: version\n        set: {\n            title: title\n        }\n    }\n}\n"
        ),
        ["data.write_section_unexpected"]
    );
    // Code never sets the version.
    assert_eq!(
        rules(
            "action bump(todo_id: Todo.id, version: Todo.version) fails TodoNotFound -> Todo {\n    return attempt Todo.update(todo_id) {\n        set: {\n            version: version\n        }\n    }\n}\n"
        ),
        ["data.set_generated_field"]
    );
    // A value of another type.
    assert_eq!(
        rules(
            "action rename(todo_id: Todo.id, title: Todo.title) fails TodoNotFound, TodoChanged -> Todo {\n    return attempt Todo.update(todo_id) {\n        expected_version: title\n        set: {\n            title: title\n        }\n        conflict: {\n            Todo.version: TodoChanged\n        }\n    }\n}\n"
        ),
        ["type.mismatch"]
    );
}

#[test]
fn the_expected_version_and_its_arm_reach_the_graph() {
    let (db, project) = project(RENAME);
    let file = project.files(&db)[0];
    let write = callables_of(&db, file)
        .into_iter()
        .find_map(|callable| {
            let body = typed_body(&db, project, callable).body.clone();
            body.sites.iter().find_map(|site| match &site.node {
                Node::Expr(Expr::Write {
                    expected_version,
                    conflicts,
                    ..
                }) => Some((*expected_version, conflicts.clone())),
                _ => None,
            })
        })
        .expect("a write");
    assert!(write.0.is_some(), "no expected version");
    assert_eq!(write.1.len(), 1);
    assert_eq!(write.1[0].rule.name(), "Todo.version");
}
