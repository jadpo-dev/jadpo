//! Caches (area 5, "Caches"; area 6, "Where a read comes from"; area 7,
//! "Write revisions"; chunks Q9, Q9b and Q15): what the plan says of a
//! query's `cache:`, of an entity's record cache and of what each
//! committed change clears, and the names an entry, a generation and a
//! list of entries are kept under in a cache's store.
//!
//! A query's results are kept per caller and per arguments under one key
//! each, beside a generation for each entity its statements read and a
//! list, per entity, of the entries that read it. A change to an entity
//! adds one to its generation and deletes every entry its list names, so
//! an entry whose read began before the change is never served after it,
//! and no copy is left behind (area 15, "What erasure reaches"). A record
//! cache keeps each record whole under a key of its own, one copy for
//! every caller, and holds each copy to policy as it is read
//! ([`RecordRead`]).
//!
//! Entries of a query's own entity are kept apart by the values that
//! decide them (area 5, "What a change clears"; chunk Q15, [`Apart`]):
//! the fields its `where:` compares with `==` to an argument, the tenants
//! its caller belongs to, or a record's `id`. Such an entry is listed
//! under a tag for each of its values ([`value_tag`]) and under its
//! entity's whole ([`whole_tag`]), and holds the generation of each value
//! and the difference between its entity's own generation and the
//! entity's [`covered_tag`] for those fields. A change to one record moves
//! the generations of the values it held and holds, its entity's own and
//! the covered tag together, so the difference stays; anything else that
//! changes the entity, such as a cascade, or a build that doesn't keep
//! these fields apart, moves its entity's own alone, and every entry kept
//! apart reads as cleared.

use crate::read::SqlValue;

/// What a route's display read of a query with `cache:` keeps (area 5,
/// "Caches"): where, for how long, and what clears it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RouteCache {
    /// The connection the query's `store:` names: a Redis connection, or
    /// `Driver.memory`.
    pub store: String,
    /// `keep:`, the oldest an entry can be, in milliseconds.
    pub keep_ms: u64,
    /// The entities its statements read, its own, an include's and what
    /// its policy reads, in name order: a change to any of them clears it.
    /// Its own entity is left out when its entries are kept apart
    /// ([`RouteCache::apart`]).
    pub tags: Vec<String>,
    /// The query's identity key and a digest of its read plan, which every
    /// entry's key is worked out from: a build that reads differently
    /// reads none of an earlier build's entries. For a record cache, the
    /// entity's name and a digest of what it keeps of each record.
    pub key: String,
    /// For a route served from its entity's record cache (area 5, "A record
    /// cache"; chunk Q9b): how the one record is found, kept and shown.
    /// An entry is then one record's, every caller's, kept apart by its
    /// `id` ([`By::Record`]).
    #[serde(default)]
    pub records: Option<Box<RecordRead>>,
    /// How the entries of its own entity are kept apart (area 5, "What a
    /// change clears"; chunk Q15); `None` when a change to any of the
    /// entity's records clears every entry.
    #[serde(default)]
    pub apart: Option<Box<Apart>>,
}

/// How a cache's entries are kept apart by the values that decide them
/// (area 5, "What a change clears"; chunk Q15).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Apart {
    /// The entity whose records the values are of: the query's own.
    pub entity: String,
    /// The fields, by the names their columns were born with, in name
    /// order: the columns a write's statement gives back the values of.
    pub fields: Vec<String>,
    /// Where an entry's values come from.
    pub by: By,
}

/// Where the values a cache's entry is kept apart by come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum By {
    /// The read's arguments: one for each of [`Apart::fields`], each as
    /// its statement binds it, so an entry's values are what its rows'
    /// columns equal.
    Arguments(Vec<crate::read::Param>),
    /// The `id` a record cache's read looks up ([`RecordRead::id`]); the
    /// one field is `id`.
    Record,
    /// The tenants the caller belongs to, each a value of the one field,
    /// the entity's tenancy reference: what this read finds, as the
    /// caller's user, before an entry is filled. A read without policy
    /// keeps nothing apart, since it reads every tenant.
    Tenants(Box<crate::read::ReadPlan>),
}

/// A route's display read of one record by `id` through its entity's
/// record cache (area 5, "A record cache"; chunk Q9b). The record is kept
/// whole, but for the fields the cache leaves out, under a key worked out
/// from its `id`, and each time it is read it is held to the entity's
/// `read:` grants in Jadpo's own code, then becomes what the query gives.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct RecordRead {
    /// The entity, as a record's type.
    pub entity: String,
    /// Where the `id` the query looks for comes from.
    pub id: crate::redis::Given,
    /// Each field it keeps, in declared order: what a copy holds.
    pub fields: Vec<KeptField>,
    /// Who may read a record, as a record read whole is tested.
    pub grants: crate::policy::RecordGrants,
    /// What the record becomes: the query's own type.
    pub element: crate::redis::Element,
    /// The record by `id`, its one argument, as the cache keeps it: every
    /// field it keeps, as `visible:` lets reads see, and no policy, which
    /// each read applies to the copy.
    pub fill: Box<crate::read::ReadPlan>,
}

/// A field a record cache keeps of each record.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct KeptField {
    /// Its name, as the record holds it.
    pub field: String,
    /// The name it was born with, which a copy keeps it under, as a record
    /// in Redis does.
    pub born: String,
    /// Its type's codec, by its number in the plan's JSON table, with the
    /// names it was born with.
    pub codec: u32,
}

/// What one committed change clears (area 5, "The running app keeps
/// caches current"): in the cache `store`, every entry listed under any
/// of `tags`, each an entity's name or a tag this module names.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Clear {
    pub store: String,
    pub tags: Vec<String>,
    /// For a write of one record whose entity's entries are kept apart
    /// (chunk Q15): each set of fields they are kept apart by in this
    /// cache, whose values before and after the write its statement gives
    /// back ([`crate::write::WritePlan::apart`]). The write clears each
    /// value's entries and moves the set's [`covered_tag`]; one whose
    /// statement didn't give the values back clears its entity's whole
    /// ([`whole_tag`]) instead. Empty once the runtime has worked the
    /// values out into `tags`.
    #[serde(default)]
    pub apart: Vec<ClearApart>,
}

/// One set of fields a write's clear works its values out for.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ClearApart {
    pub entity: String,
    /// By the names their columns were born with, in name order.
    pub fields: Vec<String>,
}

/// What every key a cache keeps starts with, so a database shared with
/// rate limits keeps the two apart.
pub const PREFIX: &str = "jadpo:cache:";

/// The shortest `keep:` a cache takes: a second, the finest a store's
/// expiry is counted in that every service keeps.
pub const LEAST_KEEP_MS: u64 = 1_000;

/// The longest `keep:` a cache takes: a day (area 5's design notes).
pub const MOST_KEEP_MS: u64 = 86_400_000;

/// The header every write's response carries its revision in, and a
/// request sends it back in (area 7, "Write revisions").
pub const REVISION_HEADER: &str = "jadpo-revision";

/// The cookie a browser is given the same revision in.
pub const REVISION_COOKIE: &str = "jadpo_revision";

/// The key tag `tag`'s generation is kept under: an entity's, or one this
/// module names.
pub fn generation_key(tag: &str) -> String {
    format!("{PREFIX}generation:{tag}")
}

/// The key of the list of entries listed under tag `tag`.
pub fn listing_key(tag: &str) -> String {
    format!("{PREFIX}entries:{tag}")
}

/// The key one entry is kept under, from the digest of what it was read
/// with, as 32 hex digits: never an argument or a caller as written.
pub fn entry_key(digest: &str) -> String {
    format!("{PREFIX}entry:{digest}")
}

/// The tag every entry of `entity` kept apart by values is listed under
/// (chunk Q15): what a change the runtime can't see record by record,
/// such as a cascade, a purge or an erasure, clears with the entity's own.
pub fn whole_tag(entity: &str) -> String {
    format!("{entity}:*")
}

/// The tag a change to one of `entity`'s records moves with the entity's
/// own when it works out the values of `fields` (chunk Q15): an entry kept
/// apart by them holds the difference between the two, so a change made
/// without working them out, by a cascade or by a build that keeps
/// nothing apart by them, clears it.
pub fn covered_tag(entity: &str, fields: &[String]) -> String {
    format!("{entity}:{}", fields.join(","))
}

/// The tag of the entries of `entity` kept apart by `fields` whose values
/// are `values`, as the database compares them (chunk Q15): 32 hex digits
/// of BLAKE3 of them, never a value as written. `None` for a value no
/// entry is kept apart by.
pub fn value_tag(entity: &str, fields: &[String], values: &[SqlValue]) -> Option<String> {
    let mut hasher = blake3::Hasher::new();
    for value in values {
        held(&mut hasher, value)?;
    }
    let digest = hasher.finalize().to_hex();
    Some(format!(
        "{}={}",
        covered_tag(entity, fields),
        digest.get(..32).unwrap_or(digest.as_str())
    ))
}

/// Feeds `value` into `hasher` as the database compares it with `=`: the
/// same bytes for two values a column holds as equal, so a whole number
/// is the same whichever width its column is. Only the values an entry is
/// kept apart by have a form: an id, text, a whole number, `Bool` and
/// `NULL`.
fn held(hasher: &mut blake3::Hasher, value: &SqlValue) -> Option<()> {
    let (tag, bytes): (u8, Vec<u8>) = match value {
        SqlValue::Null(_) => (0, Vec::new()),
        SqlValue::Bool(value) => (1, vec![u8::from(*value)]),
        SqlValue::Int2(n) => (2, i64::from(*n).to_le_bytes().to_vec()),
        SqlValue::Int4(n) => (2, i64::from(*n).to_le_bytes().to_vec()),
        SqlValue::Int8(n) => (2, n.to_le_bytes().to_vec()),
        SqlValue::Text(text) => (3, text.as_bytes().to_vec()),
        SqlValue::Uuid(bytes) => (4, bytes.to_vec()),
        _ => return None,
    };
    hasher.update(&[tag]);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(&bytes);
    Some(())
}

/// How long a list of entries is kept after its latest entry was added: a
/// day and a minute, longer than any entry it names, so a list outlives
/// what it lists and a clear always finds each one.
pub const LISTING_KEEP_MS: u64 = MOST_KEEP_MS + 60_000;

/// `keep:` written as Jadpo writes a duration: `10m`, `1h`, `90s`.
pub fn keep_text(keep_ms: u64) -> String {
    const UNITS: [(u64, &str); 4] = [
        (86_400_000, "d"),
        (3_600_000, "h"),
        (60_000, "m"),
        (1_000, "s"),
    ];
    for (size, unit) in UNITS {
        if keep_ms >= size && keep_ms.is_multiple_of(size) {
            return format!("{}{unit}", keep_ms / size);
        }
    }
    format!("{keep_ms}ms")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::SqlType;

    #[test]
    fn keys_name_what_they_hold() {
        assert_eq!(generation_key("Product"), "jadpo:cache:generation:Product");
        assert_eq!(listing_key("Product"), "jadpo:cache:entries:Product");
        assert_eq!(entry_key("ab"), "jadpo:cache:entry:ab");
    }

    #[test]
    fn keep_is_written_in_its_largest_whole_unit() {
        assert_eq!(keep_text(600_000), "10m");
        assert_eq!(keep_text(3_600_000), "1h");
        assert_eq!(keep_text(86_400_000), "1d");
        assert_eq!(keep_text(90_000), "90s");
    }

    fn fields(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    /// The tags an entry kept apart is listed under name its entity, its
    /// fields and a digest of its values, never a value as written, and
    /// can't be mistaken for an entity's own tag or for each other.
    #[test]
    fn tags_kept_apart_name_their_entity_fields_and_a_digest() {
        let category = fields(&["category_id"]);
        assert_eq!(whole_tag("Product"), "Product:*");
        assert_eq!(covered_tag("Product", &category), "Product:category_id");
        assert_eq!(
            covered_tag("Order", &fields(&["customer_id", "store_id"])),
            "Order:customer_id,store_id"
        );
        let id = [0x01; 16];
        let tag = value_tag("Product", &category, &[SqlValue::Uuid(id)]).expect("a tag");
        let (named, digest) = tag.split_once('=').expect("a digest");
        assert_eq!(named, "Product:category_id");
        assert_eq!(digest.len(), 32);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()), "{digest}");
        assert!(!tag.contains("0101"), "never the value as written: {tag}");
    }

    /// Two values a column holds as equal give one tag, whatever width a
    /// whole number's column is; different values, or the same bytes of a
    /// different kind, give different tags; and a value nothing is kept
    /// apart by gives none.
    #[test]
    fn a_value_tag_is_the_value_as_the_database_compares_it() {
        let stock = fields(&["stock"]);
        let tag = |value: SqlValue| value_tag("Product", &stock, &[value]);
        assert_eq!(tag(SqlValue::Int2(7)), tag(SqlValue::Int8(7)));
        assert_eq!(tag(SqlValue::Int4(7)), tag(SqlValue::Int8(7)));
        assert_ne!(tag(SqlValue::Int8(7)), tag(SqlValue::Int8(8)));
        assert_ne!(
            tag(SqlValue::Text("a".into())),
            tag(SqlValue::Text("A".into()))
        );
        assert_ne!(
            tag(SqlValue::Null(SqlType::Uuid)),
            tag(SqlValue::Text(String::new()))
        );
        assert_eq!(
            tag(SqlValue::Null(SqlType::Uuid)),
            tag(SqlValue::Null(SqlType::Text))
        );
        assert_eq!(tag(SqlValue::Numeric("1.0".into())), None);
        assert_eq!(tag(SqlValue::Timestamp(0)), None);
        // Two fields' values together are one tag, in the fields' order.
        let both = fields(&["a", "b"]);
        let pair = |a: &str, b: &str| {
            value_tag(
                "Order",
                &both,
                &[SqlValue::Text(a.into()), SqlValue::Text(b.into())],
            )
        };
        assert_ne!(pair("ab", "c"), pair("a", "bc"));
        assert_ne!(pair("x", "y"), pair("y", "x"));
    }
}
