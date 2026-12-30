//! Search on PostgreSQL (area 16, "Search"; chunk B12): what the checker,
//! the plan and the runtime share about an entity's `search:`. The SQL
//! itself is written by `jadpo-sql`'s `search` module.
//!
//! An entity's searchable fields are kept as one `tsvector`, a column
//! PostgreSQL works out from the fields on every write
//! ([`COLUMN`], `GENERATED ALWAYS AS (...) STORED`), each field's words
//! weighted by where it is listed, so its index can never disagree with
//! the record. What a person types, a `SearchText`, is read by PostgreSQL's
//! `websearch_to_tsquery`: words, quoted phrases and `-word`, never raw
//! query syntax. Its one operator besides those, `or`, is made a word here
//! ([`phrase`]), since the page gives search boxes no `or`.

/// The column an entity's searchable words are kept in. A field can't take
/// the name while its entity has `search:`.
pub const COLUMN: &str = "jadpo_search";

/// The most characters a `SearchText` holds (area 2, "Services"): what
/// someone types into a search box.
pub const MOST_CHARACTERS: u64 = 200;

/// The weight the field at `position` (from 0) of `fields:` gives its
/// words: `A` for the first, then `B` and `C`, and `D` for the fourth and
/// every one after, PostgreSQL's four weights. Fields listed first count
/// most when ordering results.
pub fn weight(position: usize) -> char {
    match position {
        0 => 'A',
        1 => 'B',
        2 => 'C',
        _ => 'D',
    }
}

/// `text`, a `SearchText`, as `websearch_to_tsquery` is given it: the
/// same text with each `or` that the function would read as its `OR`
/// operator quoted, so it is a word (a stop word in most languages) and
/// two words either side of it must both match. Inside a quoted phrase
/// nothing changes. Quoting an `or` that wasn't an operator changes
/// nothing either, so the test errs that way.
pub fn phrase(text: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = String::with_capacity(text.len() + 4);
    let mut quoted = false;
    let mut before: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            quoted = !quoted;
            out.push(c);
            before = Some(c);
            continue;
        }
        let starts = before.is_none_or(|b| !word(b));
        if !quoted && starts && c.eq_ignore_ascii_case(&'o') {
            let mut ahead = chars.clone();
            if let Some(r) = ahead.next().filter(|r| r.eq_ignore_ascii_case(&'r'))
                && ahead.peek().is_none_or(|next| !word(*next) && *next != '-')
            {
                chars.next();
                out.push('"');
                out.push(c);
                out.push(r);
                out.push('"');
                before = Some(r);
                continue;
            }
        }
        out.push(c);
        before = Some(c);
    }
    out
}

/// The ASCII letters a code point outside ASCII folds to by Unicode's
/// simple case folding: `k`, from the Kelvin sign `K`, and `s`, from `ſ`.
/// `jadpo-value`'s tests check the list against the pinned Unicode data.
pub const FOLDED_INTO_ASCII: &[char] = &['k', 's'];

/// The escape character of a search pattern ([`substring`]), which the
/// statement names in `ESCAPE`.
pub const ESCAPE: char = '\\';

/// What `text.contains_ignoring_case` searches a field for (area 6,
/// "Searching inside text"; chunk 10.3), as a `LIKE` pattern on the
/// field's text with its ASCII letters lowered: `text` anywhere, read
/// literally, so `%`, `_` and the escape are escaped; each ASCII letter
/// lowered; and every other code point, and the letters in
/// [`FOLDED_INTO_ASCII`], matched by `_`, any one code point. So a record
/// the code keeps, its text holding `text` when both are simply
/// case-folded, one code point for one, always matches, whatever the
/// database's collation; a record that only matches is left out by the
/// code, which decides each.
pub fn substring(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        match c {
            '%' | '_' | ESCAPE => {
                out.push(ESCAPE);
                out.push(c);
            }
            c if c.is_ascii() && !FOLDED_INTO_ASCII.contains(&c.to_ascii_lowercase()) => {
                out.push(c.to_ascii_lowercase())
            }
            _ => out.push('_'),
        }
    }
    out.push('%');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_substring_is_literal_and_wider_than_its_folding() {
        assert_eq!(substring("Milk"), "%mil_%");
        assert_eq!(substring("50%"), "%50\\%%");
        assert_eq!(substring("a_b\\c"), "%a\\_b\\\\c%");
        assert_eq!(substring("éclair"), "%_clair%");
        assert_eq!(substring("SKY"), "%__y%");
        assert_eq!(substring(""), "%%");
    }

    #[test]
    fn an_or_between_words_becomes_a_word() {
        assert_eq!(phrase("cats or dogs"), "cats \"or\" dogs");
        assert_eq!(phrase("cats OR dogs"), "cats \"OR\" dogs");
        assert_eq!(phrase("cats or, dogs"), "cats \"or\", dogs");
        assert_eq!(phrase("or dogs"), "\"or\" dogs");
        assert_eq!(phrase("cats or"), "cats \"or\"");
        // Inside a phrase, and inside a word, nothing changes.
        assert_eq!(phrase("\"cats or dogs\""), "\"cats or dogs\"");
        assert_eq!(phrase("for oregano orb"), "for oregano orb");
        assert_eq!(phrase("or-ange oré"), "or-ange oré");
        assert_eq!(phrase("-cats \"red"), "-cats \"red");
    }

    #[test]
    fn weights_fall_with_each_field_then_stay() {
        assert_eq!((0..6).map(weight).collect::<String>(), "ABCDDD".to_string());
    }
}

// --- an engine instead of PostgreSQL (area 16; chunk C4) ---------------------

/// The capability an engine's package fills (area 11, "Capabilities").
pub const CAPABILITY: &str = "search";

/// The event a committed change to a record searched in an engine leaves
/// in the outbox (area 16, "An engine instead of PostgreSQL"; chunk C4):
/// its payload is `{"entity": <born name>, "id": <uuid>}`, and its
/// subscriber, [`subscriber`], keeps the record in the engine as it now
/// is, or takes it out once it is gone.
pub const CHANGED: &str = "jadpo.SearchChanged";

/// The generated subscriber that keeps entity `entity`'s records in its
/// engine: `search Product`.
pub fn subscriber(entity: &str) -> String {
    format!("search {entity}")
}

/// The table a store keeps each record changed since its last commit's
/// end in, by its entity's born name and its `id`, which a trigger on each
/// table searched in an engine fills as rows change, cascades and every
/// other statement included; the commit's end, or the tick's sweep, turns
/// each into a [`CHANGED`] event.
pub const PENDING: &str = "jadpo_search_pending";

/// The function each table searched in an engine runs after a row changes.
pub const PENDING_FUNCTION: &str = "jadpo_search_changed";

/// The trigger's name on each table searched in an engine.
pub const PENDING_TRIGGER: &str = "jadpo_search";

/// How many records the tick's sweep turns into events at a time in each
/// store, and how many a commit's end takes.
pub const SWEEP: u32 = 100;

/// Takes at most [`SWEEP`] noted records out of [`PENDING`], each once
/// whoever else takes them at the same time, giving each one's entity and
/// `id` as text (in no order: the runtime sorts them).
pub const TAKE_PENDING: &str = "WITH \"due\" AS (SELECT \"entity\", \"id\" FROM \"jadpo_search_pending\" ORDER BY \"entity\", \"id\" LIMIT 100 FOR UPDATE SKIP LOCKED) DELETE FROM \"jadpo_search_pending\" WHERE (\"entity\", \"id\") IN (SELECT \"entity\", \"id\" FROM \"due\") RETURNING \"entity\", \"id\"::text";

/// How many records an engine is asked for at a time beyond what a page
/// still needs, as those it finds are read through the query and its
/// policy may hide some.
pub const ASK_AT_LEAST: i64 = 20;

/// The most of an engine's best matches a search reads through, however
/// many policy hides: one asked past this finds no more.
pub const MOST_HITS: i64 = 1000;

/// Each entity searched in an engine, in name order.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EnginesPlan {
    pub engines: Vec<EnginePlan>,
}

impl EnginesPlan {
    /// The engine entity `entity` is searched in.
    pub fn of(&self, entity: &str) -> Option<&EnginePlan> {
        self.engines.iter().find(|engine| engine.entity == entity)
    }

    /// The engine whose pending records are kept under born name `born`.
    pub fn born(&self, born: &str) -> Option<&EnginePlan> {
        self.engines.iter().find(|engine| engine.born == born)
    }

    /// Whether database store `store` keeps records searched in an engine.
    pub fn keeps(&self, store: &str) -> bool {
        self.engines.iter().any(|engine| engine.store == store)
    }

    /// Every database store keeping records searched in an engine, once
    /// each, in name order.
    pub fn stores(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.engines.iter().map(|e| e.store.as_str()).collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// One entity searched in an engine, and how its package's mapping calls
/// the engine.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EnginePlan {
    /// The entity's name, `Product`.
    pub entity: String,
    /// Its born name, which its pending records are kept under.
    pub born: String,
    /// The connection to the engine's package.
    pub connection: String,
    /// The database store its records are kept in.
    pub store: String,
    pub table: String,
    /// Its `id`'s column.
    pub id: String,
    /// Each field a document holds, by its name and its column: the
    /// searched fields in `fields:` order, then the tenancy reference.
    pub fields: Vec<(String, String)>,
    /// The language PostgreSQL's search reads its words in, in
    /// development and tests.
    pub language: crate::SearchLanguage,
    /// The statement reading one record's document by its `id`, `$1`:
    /// each of `fields`' columns as text, in turn; no row once it is gone.
    pub read: String,
    pub upsert: EngineCall,
    pub remove: EngineCall,
    /// The remove's failure codes that say the engine held no such record.
    pub gone: Vec<String>,
    pub query: EngineCall,
    /// Where the list of what the query found is in its answer, and each
    /// one's id, by field names.
    pub hits: Vec<String>,
    pub hit_id: Vec<String>,
}

/// One of the capability's operations as the package's mapping calls it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EngineCall {
    /// `documents.search`.
    pub operation: String,
    /// Its number in the plan's provider operations.
    pub called: u32,
    /// Its input type's name, which its value is made as.
    pub ty: String,
    /// Each member of its input, by its field's name.
    pub input: Vec<(String, EngineInput)>,
}

/// A value a mapping gives an operation's input: data, never code.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum EngineInput {
    /// The value of the setting numbered here, from the connection's
    /// setting of the package.
    Setting(u32),
    Text(String),
    Int(i64),
    Bool(bool),
    /// `record.id`.
    Id,
    /// `record.document`: each field's text by its name.
    Document,
    /// `search.phrase`.
    Phrase,
    /// `search.filters`: each equality filter's field and text.
    Filters,
    /// `search.limit`.
    Limit,
    /// `search.offset`.
    Offset,
    /// An object of type `ty`, each of its fields by name.
    Object {
        ty: String,
        members: Vec<(String, EngineInput)>,
    },
}

/// What a query of a record searched in an engine asks the engine, beside
/// the read of the records it finds by their ids (area 16, "Ids from the
/// engine, records through policy"; chunk C4).
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct EngineRead {
    /// The entity whose engine is asked.
    pub entity: String,
    /// Where what was typed is: a parameter, or a field inside one.
    pub phrase: (u32, Vec<String>),
    /// Each equality filter: the field's name, and where the text it must
    /// equal is, a parameter's or written out; a filter whose parameter is
    /// `none` (a `where_present:` line's) is left out.
    pub filters: Vec<(String, FilterValue)>,
    /// The column of the read's rows that holds each record's `id`.
    pub id_column: u32,
    /// How many records a list holds, or a page: its `limit:`, or its
    /// page's `size:`.
    pub limit: Option<crate::read::Size>,
    /// The statement `jadpo dev` and tests ask in the engine's place,
    /// PostgreSQL's search of the same records: `$1` the phrase, `$2` how
    /// many, `$3` how many to pass over, then each filter's text in turn,
    /// `NULL` for one left out; it gives each record's `id` as text, best
    /// first.
    pub on_postgres: String,
}

/// Where an equality filter's text comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum FilterValue {
    /// A parameter, or a field inside one.
    Param(u32, Vec<String>),
    /// Text written out.
    Text(String),
}
