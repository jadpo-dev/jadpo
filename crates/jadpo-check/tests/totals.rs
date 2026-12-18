//! Totals the runtime keeps (area 5, "Totals the runtime keeps"; chunk
//! Q17), in the checker: a total counts or sums another entity's records
//! through their reference to its own, in one domain and database, with a
//! condition written as a lifecycle's `when:` on their fields; its type
//! fits what it totals; no write sets it; a write that can take it past a
//! bound of its type maps the bound in `conflict:`, keyed by the total,
//! unless the values it gives leave the record out; its readers may read
//! what it counts; and the schema records it on its column with its bound
//! in a check of its own.

use crate::support;

use jadpo_db::{Database, Layout};

const NAMES: &str = "type Count = Int {\n    min: 0\n}\n\ntype Few = Int {\n    min: 0\n    max: 3\n}\n\ntype Points = Int {\n    min: 1\n}\n\ntype Raised = Int {\n    min: 0\n    max: 50000\n}\n\ntype Full = Failure {\n    kind: FailureKind.conflict\n}\n\n";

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

fn messages(source: &str) -> Vec<String> {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &format!("{NAMES}{source}"))],
    );
    jadpo_check::check(&db, project)
        .iter()
        .map(|d| format!("{}: {}", d.rule.id, d.message))
        .collect()
}

const NONE: &[&str] = &[];

/// A story counting its cheers by `total`, of type `ty`, and a cheer
/// with `more` fields.
fn stories(ty: &str, total: &str, more: &str) -> String {
    format!(
        "entity Story {{\n    id: Uuid\n    cheers: {ty} {{\n        total: {total}\n    }}\n}}\n\nentity Cheer {{\n    id: Uuid\n    story_id: Story.id {{\n        on_delete: OnDelete.cascade\n    }}\n    loud: Bool\n    amount: Points\n{more}}}\n\n"
    )
}

#[test]
fn a_total_counts_or_sums_the_records_that_refer_to_its_own() {
    assert_eq!(rules(&stories("Count", "count(Cheer.story_id)", "")), NONE);
    assert_eq!(
        rules(&stories(
            "Count",
            "count(Cheer.story_id, Cheer.loud == true)",
            ""
        )),
        NONE
    );
    assert_eq!(
        rules(&stories("Count", "sum(Cheer.story_id, Cheer.amount)", "")),
        NONE
    );
    assert_eq!(
        rules(&stories("Count", "count(Cheer.id)", "")),
        ["data.total_invalid"],
        "not a reference to the story"
    );
    assert_eq!(
        rules(&stories("Count", "count(Cheer.story)", "")),
        ["data.total_invalid"],
        "no such field"
    );
    assert_eq!(
        rules(&stories("Count", "max(Cheer.story_id)", "")),
        ["data.total_invalid"],
        "neither a count nor a sum"
    );
    assert_eq!(
        rules(&stories("Count", "sum(Cheer.story_id, Cheer.loud)", "")),
        ["data.total_invalid"],
        "a `Bool` adds up to nothing"
    );
    assert_eq!(
        rules(&stories(
            "Count",
            "count(Cheer.story_id, Cheer.seen_at < clock.now)",
            "    seen_at: Instant\n"
        )),
        ["data.total_invalid"],
        "a condition never reads the time"
    );
    assert_eq!(
        rules(&stories("Count", "count(Cheer.story_id, loud == true)", "")),
        ["data.lifecycle_condition"],
        "a condition names the counted record's fields with its entity"
    );
}

#[test]
fn a_totals_type_fits_what_it_totals() {
    assert_eq!(
        rules(&stories("Points", "count(Cheer.story_id)", "")),
        ["data.total_type"],
        "a count starts at 0"
    );
    assert_eq!(
        rules(&stories("Count?", "count(Cheer.story_id)", "")),
        ["data.total_type"],
        "never `none`"
    );
    // A sum of parts above and below 0 with a bound: removing one could
    // pass it.
    assert_eq!(
        rules(
            "type Change = Int {}\n\ntype Balance = Int {\n    min: 0\n}\n\nentity Account {\n    id: Uuid\n    balance: Balance {\n        total: sum(Entry.account_id, Entry.change)\n    }\n}\n\nentity Entry {\n    id: Uuid\n    account_id: Account.id {\n        on_delete: OnDelete.cascade\n    }\n    change: Change\n}\n"
        ),
        ["data.total_type"]
    );
}

#[test]
fn no_write_sets_a_total_and_a_bound_is_mapped_where_a_write_can_pass_it() {
    let base = stories("Few", "count(Cheer.story_id, Cheer.loud == true)", "");
    let create = |conflict: &str| {
        format!(
            "{base}action cheer_story(story_id: Story.id) fails StoryNotFound, Full -> Cheer {{\n    return attempt Cheer.create {{\n        set: {{\n            story_id: story_id\n            loud: true\n            amount: 1\n        }}\n{conflict}    }}\n}}\n"
        )
    };
    let mapped = "        conflict: {\n            Story.cheers: Full\n        }\n";
    assert_eq!(rules(&create(mapped)), NONE);
    assert_eq!(rules(&create("")), ["data.conflict_unmapped"]);
    // Quietening a cheer leaves it out of what the total counts: no arm.
    let quieten = |conflict: &str| {
        format!(
            "{base}action quieten(cheer_id: Cheer.id) fails CheerNotFound -> Cheer {{\n    return attempt Cheer.update(cheer_id) {{\n        set: {{\n            loud: false\n        }}\n{conflict}    }}\n}}\n"
        )
    };
    assert_eq!(rules(&quieten("")), NONE);
    assert_eq!(rules(&quieten(mapped)), ["data.conflict_cannot_break"]);
    // Making one loud can add it.
    let louden = format!(
        "{base}action louden(cheer_id: Cheer.id) fails CheerNotFound -> Cheer {{\n    return attempt Cheer.update(cheer_id) {{\n        set: {{\n            loud: true\n        }}\n    }}\n}}\n"
    );
    assert_eq!(rules(&louden), ["data.conflict_unmapped"]);
    // A write never sets a total.
    let set = format!(
        "{base}action reset(story_id: Story.id) fails StoryNotFound -> Story {{\n    return attempt Story.update(story_id) {{\n        set: {{\n            cheers: 0\n        }}\n    }}\n}}\n"
    );
    let found = messages(&set);
    assert!(
        found.iter().any(|m| m
            == "data.set_generated_field: `Story.update` sets `cheers`, which the runtime keeps"),
        "{found:?}"
    );
}

#[test]
fn a_total_keeps_to_what_only_a_field_its_writes_set_can_mean() {
    assert_eq!(
        rules(
            "entity Story {\n    id: Uuid\n    cheers: Count {\n        total: count(Cheer.story_id)\n        unique: true\n    }\n}\n\nentity Cheer {\n    id: Uuid\n    story_id: Story.id {\n        on_delete: OnDelete.cascade\n    }\n}\n"
        ),
        ["data.total_invalid"],
        "a total is unique to nothing"
    );
    assert_eq!(
        rules(
            "entity Story {\n    id: Uuid\n    limit: Count\n    cheers: Count {\n        total: count(Cheer.story_id)\n    }\n\n    rule within: cheers <= limit\n}\n\nentity Cheer {\n    id: Uuid\n    story_id: Story.id {\n        on_delete: OnDelete.cascade\n    }\n}\n"
        ),
        ["data.total_invalid"],
        "a rule across fields doesn't read one"
    );
    assert_eq!(
        rules(
            "type CheerCount = Event {\n    count: Count {\n        total: count(Cheer.story_id)\n    }\n}\n"
        ),
        ["data.total_invalid"],
        "an event's field keeps no total"
    );
}

#[test]
fn a_public_count_of_private_records_needs_a_persons_approval() {
    let source = "type Handle = Text {\n    max_length: 40\n}\n\nentity Reader {\n    id: Uuid\n    handle: Handle {\n        unique: true\n    }\n\n    policy: {\n        read: [id]\n    }\n}\n\nprincipal {\n    user: {\n        subject: Reader.handle\n    }\n}\n\nentity Story {\n    id: Uuid\n    cheers: Count {\n        total: count(Cheer.story_id)\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n\nentity Cheer {\n    id: Uuid\n    story_id: Story.id {\n        on_delete: OnDelete.cascade\n    }\n    reader_id: Reader.id {\n        on_delete: OnDelete.cascade\n    }\n\n    policy: {\n        read: CHEERS\n    }\n}\n";
    assert_eq!(
        rules(&source.replace("CHEERS", "[reader_id]")),
        ["policy.output_field_unproved"],
        "only a cheer's reader may read it"
    );
    assert_eq!(
        rules(&source.replace("CHEERS", "[Access.public]")),
        NONE,
        "public cheers, a public count"
    );
}
