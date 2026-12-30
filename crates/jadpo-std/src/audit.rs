//! The audit trail (area 16, "Audit trail"; chunk B11): an entity with
//! an `audit:` section keeps a history of every change to its records,
//! one `jadpo_audit` row a change, written in the transaction that makes
//! it. What an entry holds, as a program reads it through
//! `Entity.history(id)` and a subscriber of `AuditEntryRecorded` is
//! given it, and the plans `jadpo-plan` decides for both executors: what
//! a write records ([`AuditPlan`]) and what `history` reads
//! ([`HistoryPlan`]).
//!
//! A changed field's value is kept as its canonical text, as `text.from`
//! gives it, or its JSON for a type with no single text form: the form
//! area 15 hashes a marked field from, so the same entry reads the same
//! on both executors.

use crate::Builtin;
use crate::batch::Part;
use crate::read::{Param, SqlType};
use crate::write::{Returned, WriteSource};

/// One entry of a record's history, as `history` gives it.
pub const AUDIT_ENTRY: &str = "AuditEntry";
/// One changed field of an entry.
pub const AUDIT_FIELD_CHANGE: &str = "AuditFieldChange";
/// The built-in event each entry is also emitted as when something
/// subscribes to it (area 16, "Sending audit entries elsewhere").
pub const AUDIT_ENTRY_RECORDED: &str = "AuditEntryRecorded";
/// The identity key the outbox keeps `AuditEntryRecorded` under, and its
/// subscribers listen for.
pub const AUDIT_EVENT_KEY: &str = "jadpo.AuditEntryRecorded";
/// The generated query, `Invoice.history(invoice_id)`.
pub const HISTORY: &str = "history";
/// How many entries one page of a history holds: `PageSize`'s default.
pub const HISTORY_PAGE: u32 = 25;

/// `AuditEntry`'s fields, in order: when, what kind of change, who made
/// it (the signed-in user's or service's `id`), the outermost action it
/// was made through, the request that made it and the trace it was made
/// in, for a change a delete's cascade made the entity and `id` of the
/// record whose delete made it (chunk B16), and each changed field.
pub const ENTRY_FIELDS: [(&str, Part); 11] = [
    ("at", Part::Of(Builtin::Instant)),
    ("change", Part::Enum(crate::AuditChange::NAME)),
    ("by", Part::Enum(crate::AuditBy::NAME)),
    ("user_id", Part::Optional(Builtin::Uuid)),
    ("service_id", Part::Optional(Builtin::Uuid)),
    ("action", Part::Optional(Builtin::Text)),
    ("request", Part::Optional(Builtin::Text)),
    ("trace", Part::Optional(Builtin::Text)),
    ("cause_entity", Part::Optional(Builtin::Text)),
    ("cause_id", Part::Optional(Builtin::Uuid)),
    ("fields", Part::List(AUDIT_FIELD_CHANGE)),
];

/// What stands in an entry's `before` or `after` for a value that was an
/// erased person's (area 16, "Erasure and the records it keeps"; chunk
/// B16): no reference's or marked field's text can read it, since each is
/// a UUID or a keyed hash.
pub const ERASED: &str = "<erased>";

/// `AuditFieldChange`'s fields: the field's name and its value before and
/// after, each `none` when it had none.
pub const FIELD_CHANGE_FIELDS: [(&str, Part); 3] = [
    ("field", Part::Of(Builtin::Text)),
    ("before", Part::Optional(Builtin::Text)),
    ("after", Part::Optional(Builtin::Text)),
];

/// `AuditEntryRecorded`'s fields: the entity's name and the record's `id`,
/// then an entry's.
pub const EVENT_FIELDS: [(&str, Part); 13] = [
    ("entity", Part::Of(Builtin::Text)),
    ("record_id", Part::Of(Builtin::Uuid)),
    ENTRY_FIELDS[0],
    ENTRY_FIELDS[1],
    ENTRY_FIELDS[2],
    ENTRY_FIELDS[3],
    ENTRY_FIELDS[4],
    ENTRY_FIELDS[5],
    ENTRY_FIELDS[6],
    ENTRY_FIELDS[7],
    ENTRY_FIELDS[8],
    ENTRY_FIELDS[9],
    ENTRY_FIELDS[10],
];

/// The fields of one of the audit trail's objects, which only the runtime
/// builds, by its name.
pub fn object_fields(name: &str) -> Option<&'static [(&'static str, Part)]> {
    match name {
        AUDIT_ENTRY => Some(&ENTRY_FIELDS),
        AUDIT_FIELD_CHANGE => Some(&FIELD_CHANGE_FIELDS),
        AUDIT_ENTRY_RECORDED => Some(&EVENT_FIELDS),
        _ => None,
    }
}

/// What a write of an audited entity records, beside its statement, in
/// the same transaction.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AuditPlan {
    /// The entity's name, as `AuditEntryRecorded` gives it.
    pub entity: String,
    /// Its born name, which its entries are kept under.
    pub born: String,
    /// For an update or a delete: the record as it was, read and locked
    /// before the write changes it.
    pub before: Option<AuditBefore>,
    /// For a lifecycle's `delete` transition, which keeps the record and
    /// returns nothing: the record as the transition left it, read by the
    /// same statement once it has run.
    pub after: Option<AuditBefore>,
    /// The fields an entry records, in the entity's order: every field
    /// but `id` and those no request may touch.
    pub fields: Vec<AuditedField>,
    /// The identity keys of the subscribers `AuditEntryRecorded` is
    /// delivered to; with none, it isn't emitted.
    pub subscribers: Vec<String>,
}

/// The record a change starts from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AuditBefore {
    /// `SELECT` of every column by `id` (`$1`), locking the row as the
    /// write will: `FOR NO KEY UPDATE` before an update, `FOR UPDATE`
    /// before a delete.
    pub sql: String,
    /// Where the record's `id` comes from: the `id` the write is given, or
    /// its loaded record's.
    pub id: WriteSource,
    /// What the row becomes, as the write's own returned row.
    pub returned: Returned,
}

/// A field an entry records, and how its value becomes text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AuditedField {
    pub name: String,
    /// For a JSON-held field, its codec in the plan's JSON table, which
    /// writes each `File` it holds, however deep, as its id, name, size
    /// and digest ([`crate::files::AUDITED_FILE`]): its value is kept as
    /// that JSON. Otherwise its canonical text.
    pub json: Option<u32>,
    /// Whether the history says only that it changed, never what it holds:
    /// a field kept sealed (area 15, "Encrypted fields"; chunk P9), or one
    /// holding a `PasswordHash`, however deep, which never leaves the
    /// server (chunk B16).
    pub sealed: bool,
    /// Whether it is personal data, kept as a keyed hash: the history shows
    /// that it changed, not what it was (area 16, "Personal data in a
    /// history").
    #[serde(default)]
    pub hashed: bool,
    /// For a field with a `retention:` of its own (area 16, "A field with
    /// its own retention"; chunk B16): the `Instant` field its `since:`
    /// names. Its copy in an entry keeps the earlier of that field's values
    /// before and after the change, which its purge counts from.
    #[serde(default)]
    pub since: Option<String>,
}

/// What a delete's cascade changes of audited records, each written an
/// entry of its own beside the delete's, in its transaction (area 16,
/// "Changes a delete's cascade makes"; chunk B16).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct CascadePlan {
    /// The deleted record's entity, by name, as `AuditEntryRecorded` and
    /// `history` give `cause_entity`.
    pub entity: String,
    /// Its born name, which `jadpo_audit` keeps `cause_entity` as.
    pub born: String,
    /// Where the deleted record's `id` comes from.
    pub id: WriteSource,
    /// Each audited entity's records the cascade reaches.
    pub reached: Vec<AuditCascade>,
}

/// One audited entity's records a delete's cascade reaches.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AuditCascade {
    /// What an entry of one records: `before` and `after` are `None`.
    pub plan: AuditPlan,
    /// Every column of each record it reaches, from the deleted record's
    /// `id` (`$1`) however deep the cascades go, locked as the delete
    /// will change them, read before it runs.
    pub sql: String,
    /// What each row reads as.
    pub returned: Returned,
    /// For records the cascade keeps, changing a reference `OnDelete.cleared`
    /// sets to `none`: each read again by its `id` (`$1`) once the delete
    /// has run. `None` for records it deletes.
    pub after: Option<String>,
}

/// What `Entity.history(id)` reads: a page of the record's entries, newest
/// first, for a caller its `read` grant lets see the record, without the
/// fields whose own `policy:` keeps them from the caller.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct HistoryPlan {
    /// The store the entity and its history live in.
    pub store: String,
    /// The entity's born name, which its entries are kept under.
    pub born: String,
    /// Whether the record may be read: `SELECT` of one row by `id` (`$1`,
    /// the call's first argument) under the entity's lifecycle and its
    /// `read` grant, with a `Bool` column for each field in `restricted`,
    /// whether the caller may read it. No row and the page is empty. A
    /// call without a caller asks nothing and reads every entry.
    pub access: String,
    pub params: Vec<Param>,
    /// The fields whose own `policy:` narrows who reads them, in the order
    /// `access` selects their grants.
    pub restricted: Vec<String>,
    /// The fields the entity declares now that an entry may hold. An entry
    /// also holds the fields retired or dropped since it was written, whose
    /// grants went with them, so nobody is known to be allowed to read them:
    /// a caller is never given one, and only a call without a caller reads
    /// them (chunk V3).
    pub fields: Vec<String>,
    /// The tag a cursor of this history carries, so a cursor from
    /// anything else is refused.
    pub tag: u64,
    /// Each entity a delete of whose records cascades to this one, its born
    /// name, which an entry keeps `cause_entity` as, beside its name now
    /// (chunk B16).
    #[serde(default)]
    pub causes: Vec<(String, String)>,
}

/// The type a page cursor's position in a history is sent as: an entry's
/// `seq`.
pub const CURSOR: SqlType = SqlType::Int8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_events_fields_are_its_record_then_an_entrys() {
        let names: Vec<&str> = EVENT_FIELDS.iter().map(|(name, _)| *name).collect();
        assert_eq!(&names[..2], ["entity", "record_id"]);
        let entry: Vec<&str> = ENTRY_FIELDS.iter().map(|(name, _)| *name).collect();
        assert_eq!(&names[2..], entry.as_slice());
        assert_eq!(object_fields("AuditEntry").map(<[_]>::len), Some(11));
        assert_eq!(object_fields("FieldChange"), None);
    }
}
