//! Area 16, "Audit trail" (chunk B11): `audit: { retention: { after: } }`
//! on an entity keeps a history of every change to its records, in a
//! `jadpo_audit` table in its own store, read back with the generated
//! `Entity.history(id)`. Its retention is a `Duration` setting counted
//! from each entry's own time, applied by the entity's purge schedule.
//! A personal value is kept as a keyed hash. A `File`, a field with a
//! retention of its own, a person's record that something other than
//! erasure removes, a change a cascade makes and an erasure that keeps an
//! audited record each check (chunk B16): the runtime keeps and removes
//! what each holds as area 16 says.

use jadpo_db::{Database, Layout};
use jadpo_graph::{Detail, Key, Kind, Status};

use crate::support;

/// The problems of `source` alone, after the settings, as `rule: message`.
fn problems(source: &str) -> Vec<String> {
    support::problems(Layout::Loose, &[("main.jadpo", &with_settings(source))])
        .into_iter()
        .map(|problem| problem.trim_start().to_string())
        .collect()
}

/// Whether the one problem of `source` is `rule`, its message holding
/// `what`.
fn refused_once(source: &str, rule: &str, what: &str) {
    let found = problems(source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with(&format!("main.jadpo {rule}:")) && found[0].contains(what),
        "{found:?}"
    );
}

fn with_settings(source: &str) -> String {
    format!("{SETTINGS}\n{source}")
}

const SETTINGS: &str = "config {
    audit_retention: Duration {
        default: 2557d
    }
    label: Text {
        default: \"x\"
    }
}

type Note = Text {
    max_length: 80
}
";

/// An invoice whose every change is kept seven years.
const INVOICE: &str = "entity Invoice {
    id: Uuid
    note: Note?

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
        delete: [Access.public]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
";

#[test]
fn an_audited_entity_checks_and_keeps_its_history_beside_it() {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &with_settings(INVOICE))],
    );
    let found = jadpo_check::check(&db, project);
    assert!(found.is_empty(), "{found:?}");
    let schema = jadpo_check::data::schema(&db, project);
    let main = schema.stores.get("main").expect("main");
    assert!(
        main.tables.contains_key("jadpo_audit"),
        "{:?}",
        main.tables.keys()
    );
    // Its retention gives it the purge schedule.
    let names: Vec<String> = jadpo_check::schedules::schedules(&db, project)
        .iter()
        .map(|schedule| schedule.name.clone())
        .collect();
    assert_eq!(names, ["Invoice.purge"]);
}

#[test]
fn an_audit_without_retention_keeps_entries_until_erasure_and_needs_no_schedule() {
    let db = Database::default();
    let source = INVOICE.replace(
        "audit: {\n        retention: {\n            after: config.audit_retention\n        }\n    }",
        "audit: {}",
    );
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &with_settings(&source))],
    );
    let found = jadpo_check::check(&db, project);
    assert!(found.is_empty(), "{found:?}");
    assert!(jadpo_check::schedules::schedules(&db, project).is_empty());
}

#[test]
fn an_unaudited_store_has_no_history_table() {
    let db = Database::default();
    let source = INVOICE.replace(
        "    audit: {\n        retention: {\n            after: config.audit_retention\n        }\n    }\n",
        "",
    );
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &with_settings(&source))],
    );
    let schema = jadpo_check::data::schema(&db, project);
    let main = schema.stores.get("main").expect("main");
    assert!(!main.tables.contains_key("jadpo_audit"));
}

#[test]
fn the_audit_kind_is_built_and_its_node_holds_how_long_entries_are_kept() {
    assert_eq!(Kind::Audit.status(), Status::Built);
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &with_settings(INVOICE))],
    );
    let graph = jadpo_check::graph::graph(&db, project);
    let node = graph
        .nodes()
        .iter()
        .find(|node| node.key == Key::new(Kind::Audit, "Invoice"))
        .expect("the audit node");
    assert_eq!(node.parent, Some(Key::new(Kind::Entity, "Invoice")));
    assert_eq!(
        node.detail,
        Detail::Audit {
            kept: "kept after config.audit_retention".to_string()
        }
    );
}

#[test]
fn audit_takes_a_block() {
    refused_once(
        &INVOICE.replace(
            "audit: {\n        retention: {\n            after: config.audit_retention\n        }\n    }",
            "audit: true",
        ),
        "type.setting_value",
        "`audit:` takes",
    );
}

#[test]
fn audit_takes_only_a_retention() {
    refused_once(
        &INVOICE.replace(
            "        retention: {\n            after",
            "        retain: {\n            after",
        ),
        "type.unknown_setting",
        "`retain` isn't part of `audit:`",
    );
}

#[test]
fn an_audits_retention_counts_from_each_entry() {
    refused_once(
        &INVOICE.replace(
            "            after: config.audit_retention\n",
            "            after: config.audit_retention\n            since: note\n",
        ),
        "type.unknown_setting",
        "counts from each entry's own time",
    );
}

#[test]
fn an_audits_period_is_a_duration_setting() {
    refused_once(
        &INVOICE.replace("after: config.audit_retention", "after: 30d"),
        "data.retention_period",
        "is written in place",
    );
    refused_once(
        &INVOICE.replace("after: config.audit_retention", "after: config.label"),
        "data.retention_period",
        "isn't a duration",
    );
}

/// A personal value is kept in a history as a keyed hash, so an entity
/// holding one may be audited (area 16, "What the audit trail doesn't
/// keep yet").
#[test]
fn a_personal_value_is_kept_in_a_history_as_a_hash() {
    for source in [
        INVOICE
            .replace(
                "    note: Note?\n",
                "    note: Note?\n    payer: Note {\n        personal: PersonalData.identifying\n    }\n",
            )
            .replace("    audit: {", "    person: true\n\n    audit: {"),
        // A standard type that is personal data whatever holds it.
        INVOICE.replace(
            "    note: Note?\n",
            "    note: Note?\n    payer_phone: PhoneNumber\n",
        ),
        // An email address is one, with nothing marking it.
        INVOICE.replace("    note: Note?\n", "    note: Note?\n    payer: Email\n"),
    ] {
        let found = problems(&source);
        assert!(
            found.iter().all(|problem| !problem.contains("Auditing `Invoice`")),
            "{found:?}"
        );
    }
}

/// A `File`, and a field with a retention of its own, are kept in a
/// history (area 16, "Files in a history" and "A field with its own
/// retention"; chunk B16).
#[test]
fn a_file_or_a_field_with_its_own_retention_is_kept_in_a_history() {
    let found = problems(&INVOICE.replace(
        "    note: Note?\n",
        "    note: Note?\n    sent_at: Instant\n    reference: Note? {\n        retention: {\n            after: config.audit_retention\n            since: sent_at\n        }\n    }\n",
    ));
    assert!(found.is_empty(), "{found:?}");
    let app = "application {\n    connections: {\n        scans: {\n            driver: Driver.disk\n            path: \"/var/lib/billing/scans\"\n        }\n    }\n}\n";
    let source = with_settings(&INVOICE.replace(
        "    note: Note?\n",
        "    note: Note?\n    scan: File? {\n        store: scans\n        max_size: 5mb\n    }\n",
    ));
    let found: Vec<String> = support::problems(
        Layout::Loose,
        &[("app.jadpo", app), ("main.jadpo", &source)],
    )
    .into_iter()
    .map(|problem| problem.trim_start().to_string())
    .collect();
    assert!(found.is_empty(), "{found:?}");
}

/// A person, and a note of theirs that is audited.
const PERSON: &str = "entity Owner {
    id: Uuid

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    person: true
}

entity OwnerNote {
    id: Uuid
    owner_id: Owner.id {
        on_delete: OnDelete.cascade
    }
    written_at: Instant

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    audit: {}
}
";

#[test]
fn a_persons_audited_record_erasure_deletes_checks() {
    let found = problems(&format!(
        "{PERSON}
action forget(owner_id: Owner.id) fails OwnerNotFound -> Unit {{
    attempt Owner.erase(owner_id)
}}
"
    ));
    assert!(found.is_empty(), "{found:?}");
}

/// A person's audited record removed other than by their erasure is
/// audited as any delete, its history kept until its own retention (area
/// 16, "Deleting a person's records"; chunk B16): by its own retention, a
/// delete in code, or a cascade from a delete in code, which writes an
/// entry for each record it changes.
#[test]
fn a_persons_audited_record_something_else_removes_checks() {
    let found = problems(&PERSON.replace(
        "    audit: {}\n",
        "    retention: {\n        after: config.audit_retention\n        since: written_at\n    }\n\n    audit: {}\n",
    ));
    assert!(found.is_empty(), "{found:?}");
    let found = problems(&format!(
        "{PERSON}
action drop_note(note_id: OwnerNote.id) fails OwnerNoteNotFound -> Unit {{
    attempt OwnerNote.delete(note_id)
}}
"
    ));
    assert!(found.is_empty(), "{found:?}");
}

/// A delete whose cascade deletes or clears an audited record writes an
/// entry for each (area 16, "Changes a delete's cascade makes"; chunk
/// B16).
#[test]
fn a_delete_whose_cascade_changes_an_audited_record_checks() {
    for source in [
        PERSON.to_string(),
        PERSON.replace(
            "    owner_id: Owner.id {\n        on_delete: OnDelete.cascade\n    }",
            "    owner_id: Owner.id? {\n        on_delete: OnDelete.cleared\n    }",
        ),
    ] {
        let found = problems(&format!(
            "{source}
action drop_owner(owner_id: Owner.id) fails OwnerNotFound -> Unit {{
    attempt Owner.delete(owner_id)
}}
"
        ));
        assert!(found.is_empty(), "{found:?}");
    }
}

/// An erasure that keeps an audited record keeps its history with the
/// person's values erased (area 16, "Erasure and the records it keeps";
/// chunk B16).
#[test]
fn an_erasure_that_keeps_an_audited_record_checks() {
    let source = PERSON.replace(
        "    owner_id: Owner.id {\n        on_delete: OnDelete.cascade\n    }",
        "    owner_id: Owner.id? {\n        on_delete: OnDelete.cleared\n    }",
    );
    let found = problems(&format!(
        "{source}
action forget(owner_id: Owner.id) fails OwnerNotFound -> Unit {{
    attempt Owner.erase(owner_id)
}}
"
    ));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn history_is_an_audited_entitys_alone() {
    refused_once(
        &format!(
            "{}
action changes(invoice_id: Invoice.id) -> Page<AuditEntry> {{
    return Invoice.history(invoice_id)
}}
",
            INVOICE.replace(
                "    audit: {\n        retention: {\n            after: config.audit_retention\n        }\n    }\n",
                ""
            )
        ),
        "semantic.unknown_callee",
        "`Invoice` keeps no history",
    );
}

#[test]
fn history_takes_an_id_and_after() {
    let found = problems(&format!(
        "{INVOICE}
action changes(invoice_id: Invoice.id, after: PageCursor?) -> Page<AuditEntry> {{
    return Invoice.history(invoice_id, after: after)
}}

action entries(invoice_id: Invoice.id) -> List<AuditEntry> {{
    var page: Page<AuditEntry> = Invoice.history(invoice_id)
    return page.items
}}
"
    ));
    assert!(found.is_empty(), "{found:?}");
    refused_once(
        &format!(
            "{INVOICE}
action changes(invoice_id: Invoice.id) -> Page<AuditEntry> {{
    return Invoice.history(invoice_id, invoice_id)
}}
"
        ),
        "type.argument_count",
        "takes a record's `id` and, for a later page, `after:`",
    );
}

#[test]
fn a_subscriber_hears_audit_entries_only_when_something_is_audited() {
    let subscriber = "action forward(event: AuditEntryRecorded) -> Unit {
    assert list.count(event.fields) >= 0
}

subscriber forward_entries {
    on: AuditEntryRecorded
    run: forward(event)
}
";
    let found = problems(&format!("{INVOICE}\n{subscriber}"));
    assert!(found.is_empty(), "{found:?}");
    let without = INVOICE.replace(
        "    audit: {\n        retention: {\n            after: config.audit_retention\n        }\n    }\n",
        "",
    );
    refused_once(
        &format!("{without}\n{subscriber}"),
        "subscriber.event_invalid",
        "Nothing publishes `AuditEntryRecorded`",
    );
}

#[test]
fn the_permissions_report_says_which_entities_are_audited() {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &with_settings(INVOICE))],
    );
    let report = jadpo_check::policy::report::report(&db, project);
    assert!(
        report.markdown.contains(
            "Audited: each change is kept in its history for `config.audit_retention`, which `Invoice.history` shows to those who may read the record, without the fields they may not."
        ),
        "{}",
        report.markdown
    );
}
