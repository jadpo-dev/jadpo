//! Rules across an entity's fields (area 5, "Rules across an entity's
//! fields"; chunk Q14), in the checker: an entity names rules across its
//! stored fields as an object does, under names of their own; every write
//! over a field a rule reads maps it in `conflict:`, keyed `Entity.rule`,
//! unless the values it gives prove it; a change by `id` that leaves a
//! field the rule reads as stored checks it in its statement, which needs
//! its exact SQL form; the database holds each rule with one as a `CHECK`
//! constraint; a rule may not read a field erasure or retention clears;
//! and a data builder is given the fields a rule reads.

use crate::support;

use jadpo_db::{Database, Layout};
use jadpo_graph::{Detail, Kind};

const NAMES: &str = "type Moment = Instant {}\n\ntype Note = Text {\n    max_length: 80\n}\n\ntype Nights = Int {\n    min: 1\n    max: 30\n}\n\ntype Backwards = Failure {\n    kind: FailureKind.conflict\n}\n\ntype TooLong = Failure {\n    kind: FailureKind.invalid_value\n}\n\ntype BookingNotFound = Failure {\n    kind: FailureKind.not_found\n}\n\n";

fn booking(more: &str) -> String {
    format!(
        "entity Booking {{\n    id: Uuid\n    starts: Moment\n    ends: Moment\n    nights: Nights\n    note: Note?\n    rule ends_after_start: ends > starts\n{more}}}\n\n"
    )
}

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

const MAPPED: &str =
    "        conflict: {\n            Booking.ends_after_start: Backwards\n        }\n";

fn book(conflict: &str) -> String {
    format!(
        "action book(starts: Moment, ends: Moment) fails Backwards -> Booking {{\n    return attempt Booking.create {{\n        set: {{\n            starts: starts\n            ends: ends\n            nights: 1\n            note: none\n        }}\n{conflict}    }}\n}}\n"
    )
}

#[test]
fn an_entity_names_rules_across_its_fields_under_names_of_their_own() {
    assert_eq!(rules(&booking("")), NONE);
    assert_eq!(
        rules(&booking("    rule starts: ends > starts\n")),
        ["type.rule_name_taken"],
        "a field's name"
    );
    assert_eq!(
        rules(&booking(
            "    rule per_start: ends > starts\n\n    unique: {\n        per_start: [starts, ends]\n    }\n"
        )),
        ["type.rule_name_taken"],
        "a unique rule's name"
    );
    assert_eq!(
        rules(&booking("    rule soon: ends < clock.now\n")),
        ["type.rule_outside_fields"],
        "no clock"
    );
    assert_eq!(
        rules(&booking("    rule counted: nights\n")),
        ["type.rule_not_condition"]
    );
}

#[test]
fn each_rule_is_a_node_of_its_entity() {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &format!("{NAMES}{}", booking("")))],
    );
    let graph = jadpo_check::graph::graph(&db, project);
    let id = graph
        .named(Kind::Rule, "Booking.ends_after_start")
        .expect("the rule's node");
    let node = graph.node(id);
    assert!(
        matches!(&node.detail, Detail::Rule { order: 0, condition } if condition == "ends > starts"),
        "{:?}",
        node.detail
    );
    let parent = node.parent.clone().expect("its entity");
    assert_eq!(
        graph.node(graph.find(&parent).expect("entity")).kind,
        Kind::Entity
    );
}

#[test]
fn a_create_maps_each_rule_it_can_break_unless_what_it_gives_proves_it() {
    assert_eq!(rules(&format!("{}{}", booking(""), book(MAPPED))), NONE);
    assert_eq!(
        rules(&format!("{}{}", booking(""), book(""))),
        ["data.conflict_unmapped"]
    );
    // A condition around the write proves the rule, so no arm is needed,
    // and one is refused.
    let checked = |conflict: &str| {
        format!(
            "{}action book(starts: Moment, ends: Moment) fails Backwards -> Booking {{\n    if (ends <= starts) {{\n        reject Backwards\n    }}\n    return Booking.create {{\n        set: {{\n            starts: starts\n            ends: ends\n            nights: 1\n            note: none\n        }}\n{conflict}    }}\n}}\n",
            booking("")
        )
    };
    assert_eq!(rules(&checked("")), NONE);
    assert_eq!(rules(&checked(MAPPED)), ["data.conflict_cannot_break"]);
    // The arm names a `conflict` failure.
    assert_eq!(
        rules(&format!(
            "{}{}",
            booking(""),
            book("        conflict: {\n            Booking.ends_after_start: TooLong\n        }\n")
                .replace("fails Backwards", "fails TooLong")
        )),
        ["failure.mapping_kind"]
    );
    // A misspelt rule.
    assert_eq!(
        rules(&format!(
            "{}{}",
            booking(""),
            book("        conflict: {\n            Booking.ends_after: Backwards\n        }\n")
        )),
        ["data.conflict_unknown"]
    );
}

#[test]
fn an_update_maps_only_the_rules_over_the_fields_it_writes() {
    let update = |target: &str, set: &str, conflict: &str| {
        let mut fails: Vec<&str> = Vec::new();
        if target == "booking_id" {
            fails.push("BookingNotFound");
        }
        if !conflict.is_empty() {
            fails.push("Backwards");
        }
        let fails = if fails.is_empty() {
            String::new()
        } else {
            format!("fails {} ", fails.join(", "))
        };
        let attempt = if fails.is_empty() { "" } else { "attempt " };
        format!(
            "{}action change(booking: Booking, booking_id: Booking.id, ends: Moment, nights: Nights) {fails}-> Booking {{\n    return {attempt}Booking.update({target}) {{\n        set: {{\n{set}        }}\n{conflict}    }}\n}}\n",
            booking("")
        )
    };
    let ends = "            ends: ends\n";
    let nights = "            nights: nights\n";
    assert_eq!(rules(&update("booking", ends, MAPPED)), NONE);
    assert_eq!(rules(&update("booking_id", ends, MAPPED)), NONE);
    assert_eq!(
        rules(&update("booking", ends, "")),
        ["data.conflict_unmapped"]
    );
    assert_eq!(rules(&update("booking_id", nights, "")), NONE);
    assert_eq!(
        rules(&update("booking_id", nights, MAPPED)),
        ["data.conflict_cannot_break"],
        "it writes no field the rule reads"
    );
}

#[test]
fn a_change_by_id_checks_in_its_statement_only_a_rule_with_an_sql_form() {
    // `match` has no SQL form, so an update by `id` that leaves `note` as
    // it is stored can't be checked by the database.
    let noted = booking(
        "    rule short_note: match note {\n        none -> true\n        some(written) -> nights <= 7\n    }\n",
    );
    let update = |target: &str, set: &str| {
        let fails = if target == "booking_id" {
            "BookingNotFound, Backwards"
        } else {
            "Backwards"
        };
        format!(
            "{noted}action change(booking: Booking, booking_id: Booking.id, nights: Nights, note: Note) fails {fails} -> Booking {{\n    return attempt Booking.update({target}) {{\n        set: {{\n{set}        }}\n        conflict: {{\n            Booking.short_note: Backwards\n        }}\n    }}\n}}\n"
        )
    };
    let nights = "            nights: nights\n";
    assert_eq!(
        rules(&update("booking_id", nights)),
        ["data.stored_value_unproven"]
    );
    // Loaded first, the record is checked before its statement.
    assert_eq!(rules(&update("booking", nights)), NONE);
    // Given every field it reads, so is a change by `id`.
    assert_eq!(
        rules(&update(
            "booking_id",
            "            nights: nights\n            note: note\n"
        )),
        NONE
    );
}

#[test]
fn a_rule_may_not_read_a_field_erasure_or_retention_clears() {
    let source = "type VisitorNotFound = Failure {\n    kind: FailureKind.not_found\n}\n\nentity Visitor {\n    id: Uuid\n    signup_ip: IpAddress? {\n        retention: {\n            after: config.signup_ip_kept\n            since: created_at\n        }\n    }\n    created_at: Instant {\n        generated: Generated.on_create\n    }\n    rule known: match signup_ip {\n        none -> false\n        some(ip) -> true\n    }\n}\n";
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[
            ("main.jadpo", &format!("{NAMES}{source}")),
            (
                "config.jadpo",
                "config {\n    signup_ip_kept: Duration {\n        default: 30d\n    }\n}\n",
            ),
        ],
    );
    let found: Vec<String> = jadpo_check::check(&db, project)
        .iter()
        .map(|d| d.rule.id.to_string())
        .collect();
    assert_eq!(found, ["data.rule_erased_field"]);
}

#[test]
fn a_data_builder_is_given_the_fields_a_rule_reads() {
    let test = |given: &str| {
        format!(
            "{}test \"made\" {{\n    var booking: Booking = make.Booking {{\n{given}    }}\n    assert booking.nights == 1\n}}\n",
            booking("")
        )
    };
    assert_eq!(
        rules(&test(
            "        starts: \"2026-03-02T09:00:00Z\"\n        ends: \"2026-03-02T10:00:00Z\"\n        nights: 1\n"
        )),
        NONE
    );
    assert_eq!(rules(&test("        nights: 1\n")), ["type.missing_field"]);
}

#[test]
fn the_database_holds_a_rule_with_an_sql_form_as_a_check() {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[(
            "main.jadpo",
            &format!(
                "{NAMES}{}",
                booking(
                    "    rule a_week: nights <= 7 and nights != 3\n    rule short_note: match note {\n        none -> true\n        some(written) -> nights <= 7\n    }\n"
                )
            ),
        )],
    );
    let schema = jadpo_check::data::schema(&db, project);
    let table = schema
        .stores
        .values()
        .find_map(|store| store.tables.get("booking"))
        .expect("the table");
    let held: Vec<(String, String)> = table
        .checks
        .iter()
        .filter_map(|(name, check)| Some((name.clone(), check.rule.as_ref()?.condition())))
        .collect();
    assert_eq!(
        held,
        [
            (
                "booking_a_week_rule".to_string(),
                "(\"nights\" <= 7 AND \"nights\" <> 3)".to_string()
            ),
            (
                "booking_ends_after_start_rule".to_string(),
                "\"ends\" > \"starts\"".to_string()
            ),
        ],
        "a `match` is the application's alone"
    );
}
