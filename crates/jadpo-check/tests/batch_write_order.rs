//! Actions on D1 (area 5, "Actions on D1"; chunk Q20b): D1 has no
//! transaction an action can hold open, so an action writing a D1 store
//! runs its reads first and sends its writes together at its end. A read
//! after a write, a write worked out from what an earlier one gave back,
//! and a caught refusal it carries on from are `data.batch_write_order`; the
//! same action on PostgreSQL is accepted.

use crate::support;

use jadpo_db::Layout;

const D1: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.d1\n        }\n    }\n}\n";

/// The default store, `main` on PostgreSQL.
const POSTGRES: &str = "application {\n}\n";

const BASE: &[(&str, &str)] = &[
    (
        "domains/pantry/types/note.jadpo",
        "type Note = Text {\n    max_length: 40\n}\n",
    ),
    (
        "domains/pantry/failures/no_room.jadpo",
        "type NoRoom = Failure {\n    kind: FailureKind.unavailable\n}\n",
    ),
    (
        "domains/pantry/entities/shelf.jadpo",
        "use pantry/types { Note }\n\nentity Shelf {\n    id: Uuid\n    note: Note\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/pantry/entities/jar.jadpo",
        "use pantry/entities { Shelf }\nuse pantry/types { Note }\n\nentity Jar {\n    id: Uuid\n    shelf_id: Shelf.id {\n        on_delete: OnDelete.cascade\n    }\n    label: Note\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n    }\n}\n",
    ),
    // Writes only.
    (
        "domains/pantry/actions/add_shelf.jadpo",
        "use pantry/entities { Shelf }\nuse pantry/types { Note }\n\naction add_shelf(note: Note) -> Shelf {\n    return Shelf.create {\n        set: {\n            note: note\n        }\n    }\n}\n",
    ),
    // Refuses, or writes.
    (
        "domains/pantry/actions/add_shelf_if_room.jadpo",
        "use pantry/entities { Shelf }\nuse pantry/failures { NoRoom }\nuse pantry/types { Note }\n\naction add_shelf_if_room(note: Note) fails NoRoom -> Shelf {\n    if (note == \"\") {\n        reject NoRoom\n    }\n    return Shelf.create {\n        set: {\n            note: note\n        }\n    }\n}\n",
    ),
];

/// The imports every `keep` may use; one it doesn't use isn't reported.
const IMPORTS: &str = "use pantry/actions { add_shelf, add_shelf_if_room }\nuse pantry/entities { Jar, Shelf, ShelfNotFound }\nuse pantry/failures { NoRoom }\nuse pantry/types { Note }\n\n";

const KEEP: &str = "domains/pantry/actions/keep.jadpo";

/// Each problem `keep` gives with `app`, as `path rule: message`, but for
/// unused names and migrations, which these projects don't keep.
fn problems(app: &str, keep: &str) -> Vec<String> {
    let keep = format!("{IMPORTS}{keep}");
    let files: Vec<(&str, &str)> = std::iter::once(("app.jadpo", app))
        .chain(BASE.iter().copied())
        .chain(std::iter::once((KEEP, keep.as_str())))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "import.unused",
                "layout.unused_declaration",
                "semantic.unused_variable",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
        })
        .collect()
}

#[test]
fn reads_first_then_writes_that_stand_alone_check() {
    assert_eq!(
        problems(
            D1,
            "action keep(shelf_id: Shelf.id, note: Note) fails ShelfNotFound -> Shelf {\n    var shelf: Shelf = attempt Shelf.get(shelf_id)\n    var moved: Shelf = Shelf.update(shelf) {\n        set: {\n            note: note\n        }\n    }\n    Jar.create {\n        set: {\n            shelf_id: shelf.id\n            label: note\n        }\n    }\n    var other: Shelf = add_shelf(note)\n    return moved\n}\n"
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_read_after_a_write_is_refused_on_d1_only() {
    let keep = "action keep(shelf_id: Shelf.id, note: Note) fails ShelfNotFound -> Shelf {\n    var added: Shelf = add_shelf(note)\n    return attempt Shelf.get(shelf_id)\n}\n";
    assert_eq!(
        problems(D1, keep),
        [format!(
            "{KEEP} data.batch_write_order: `Shelf.get` reads after `add_shelf` writes, in an action on D1"
        )]
    );
    assert_eq!(problems(POSTGRES, keep), Vec::<String>::new());
}

#[test]
fn a_write_worked_out_from_an_earlier_write_is_refused_on_d1_only() {
    let keep = "action keep(note: Note) -> Shelf {\n    var shelf: Shelf = Shelf.create {\n        set: {\n            note: note\n        }\n    }\n    Jar.create {\n        set: {\n            shelf_id: shelf.id\n            label: note\n        }\n    }\n    return shelf\n}\n";
    assert_eq!(
        problems(D1, keep),
        [format!(
            "{KEEP} data.batch_write_order: `Jar.create` uses what `Shelf.create` writes, in an action on D1"
        )]
    );
    assert_eq!(problems(POSTGRES, keep), Vec::<String>::new());
}

#[test]
fn a_caught_refusal_it_carries_on_from_is_refused_but_one_passed_on_checks() {
    assert_eq!(
        problems(
            D1,
            "action keep(note: Note) -> Unit {\n    match add_shelf_if_room(note) {\n        success -> {}\n        NoRoom -> {}\n    }\n}\n"
        ),
        [format!(
            "{KEEP} data.batch_write_order: `keep` carries on after `add_shelf_if_room` is refused, in an action on D1"
        )]
    );
    for keep in [
        "action keep(note: Note) fails NoRoom -> Shelf {\n    return attempt add_shelf_if_room(note)\n}\n",
        "action keep(note: Note) fails NoRoom -> Unit {\n    match add_shelf_if_room(note) {\n        success -> {}\n        NoRoom -> reject NoRoom\n    }\n}\n",
    ] {
        assert_eq!(problems(D1, keep), Vec::<String>::new(), "{keep}");
    }
}

#[test]
fn a_write_in_one_turn_of_a_loop_meets_a_read_in_the_next() {
    assert_eq!(
        problems(
            D1,
            "action keep(shelf_ids: List<Shelf.id>, note: Note) fails ShelfNotFound -> Unit {\n    for shelf_id in shelf_ids {\n        var shelf: Shelf = attempt Shelf.get(shelf_id)\n        var moved: Shelf = Shelf.update(shelf) {\n            set: {\n                note: note\n            }\n        }\n    }\n}\n"
        ),
        [
            format!(
                "{KEEP} data.batch_write_order: `Shelf.get` reads after `Shelf.update` writes, in an action on D1"
            ),
            format!("{KEEP} data.read_in_loop: `Shelf.get` reads once for every item of the loop"),
        ]
    );
}
