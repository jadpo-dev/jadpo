//! A project whose functions call each other across files, so the checker
//! solves them together, and edits to it that still compile (`jadpo-lsp`
//! and `jadpo-codegen` share it).

use std::collections::BTreeMap;

use crate::mutate::Rng;

/// The project's files, by path.
pub fn files() -> BTreeMap<String, String> {
    (ROUND.iter())
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

/// One call, condition or result changed in one of `files`, so what goes
/// round changes and the checker enters the cycle there: the file and what
/// was done. `None` when the edit picked has no place in the file picked.
pub fn flip(files: &mut BTreeMap<String, String>, rng: &mut Rng) -> Option<(String, String)> {
    // The declarations' parameters are `first: Amount`, so only calls and
    // results change.
    let paths: Vec<String> = files.keys().filter(|path| *path != BASE).cloned().collect();
    let path = &paths[rng.below(paths.len())];
    let (from, to) = FLIPS[rng.below(FLIPS.len())];
    let places: Vec<usize> = files[path].match_indices(from).map(|(at, _)| at).collect();
    if places.is_empty() {
        return None;
    }
    let at = places[rng.below(places.len())];
    let text = files.get_mut(path).expect("the file");
    text.replace_range(at..at + from.len(), to);
    let what = format!("{path}: `{}` to `{}`", from.trim(), to.trim());
    Some((path.clone(), what))
}

const FLIPS: &[(&str, &str)] = &[
    ("(first, second", "(second, first"),
    ("(second, first", "(first, second"),
    (", false)", ", true)"),
    (", true)", ", false)"),
    ("return first\n", "return second\n"),
    ("return second\n", "return first\n"),
    ("project.spent", "project.budget"),
    ("project.budget", "project.spent"),
    ("-> last(", "-> after("),
    ("-> after(", "-> last("),
    ("-> link.amount", "-> 0"),
    ("-> 0", "-> link.amount"),
];

const BASE: &str = "company.jadpo";

/// A company whose projects' budgets only editors read, shown through
/// functions that call each other.
const ROUND: &[(&str, &str)] = &[
    (
        BASE,
        r#"principal {
    user: {
        subject: Person.handle
    }
}

authentication {
    api_token: {}
}

policy {
    tenant: Company
}

type Handle = Text {
    max_length: 40
}

type Label = Text {
    max_length: 80
}

type Amount = Int {
    min: 0
}

entity Person {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
        tenant: Tenancy.shared
    }
}

type Role = Enum {
    owner
    editor
    viewer
}

entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [Role.owner, Role.editor, Role.viewer]
    }
}

entity Membership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    person_id: Person.id {
        on_delete: OnDelete.cascade
    }
    role: Role

    membership: {
        scope: company_id
        member: person_id
        role: role
    }

    policy: {
        read: [Role.owner, person_id]
    }
}

entity Project {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    name: Label
    budget: Amount {
        policy: {
            read: [Role.editor]
            update: [Role.editor]
        }
    }
    spent: Amount {
        policy: {
            read: [Role.owner]
            update: [Role.owner]
        }
    }

    policy: {
        create: [Role.owner, Role.editor]
        read: [Role.owner, Role.editor, Role.viewer]
        update: [Role.owner, Role.editor]
    }
}

type Swap = Bool {}

type Shown = Output {
    amount: Amount
}

type Link = Object {
    amount: Amount
    next: Link?
}
"#,
    ),
    (
        "a.jadpo",
        r#"function there(first: Amount, second: Amount, swap: Swap) -> Amount {
    if (swap) {
        return back(second, first)
    }
    return first
}

function show_first(first: Amount, second: Amount, swap: Swap) -> Shown {
    if (swap) {
        return show_second(second, first, false)
    }
    return Shown {
        amount: there(first, second, swap)
    }
}

function last(link: Link) -> Amount {
    return match link.next {
        some(next) -> after(next)
        none -> link.amount
    }
}
"#,
    ),
    (
        "b.jadpo",
        r#"function back(first: Amount, second: Amount) -> Amount {
    return between(first, second, false)
}

function show_second(first: Amount, second: Amount, swap: Swap) -> Shown {
    if (swap) {
        return show_first(second, first, false)
    }
    return Shown {
        amount: between(first, second, swap)
    }
}
"#,
    ),
    (
        "c.jadpo",
        r#"function between(first: Amount, second: Amount, swap: Swap) -> Amount {
    if (swap) {
        return back(second, first)
    }
    return there(second, first, true)
}

function after(link: Link) -> Amount {
    return match link.next {
        some(next) -> last(next)
        none -> 0
    }
}
"#,
    ),
    (
        "d.jadpo",
        r#"action round(project_id: Project.id) fails ProjectNotFound -> Shown {
    var project: Project = attempt Project.get(project_id)
    return Shown {
        amount: there(project.spent, project.budget, true)
    }
}

action show_project(project_id: Project.id) fails ProjectNotFound -> Shown {
    var project: Project = attempt Project.get(project_id)
    return show_first(project.spent, project.budget, true)
}
"#,
    ),
    (
        "e.jadpo",
        r#"action between_them(project_id: Project.id) fails ProjectNotFound -> Shown {
    var project: Project = attempt Project.get(project_id)
    return show_second(project.budget, project.spent, false)
}

action tail(project_id: Project.id) fails ProjectNotFound -> Shown {
    var project: Project = attempt Project.get(project_id)
    var link: Link = Link {
        amount: project.spent
        next: Link {
            amount: project.budget
            next: none
        }
    }
    return Shown {
        amount: last(link)
    }
}
"#,
    ),
];
