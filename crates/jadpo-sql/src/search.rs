//! Search on PostgreSQL (area 16, "Search"; chunk B12): the column an
//! entity's searchable words are kept in, the query a `SearchText` is
//! read as, and how well a record matches.
//!
//! - The column is a stored generated `tsvector`
//!   ([`jadpo_std::search::COLUMN`]), so PostgreSQL works it out from the
//!   fields on every write and it can't disagree with them: each field's
//!   words under `to_tsvector` in the entity's language, a field that is
//!   `none` giving none, and weighted `A` to `D` by where it is listed.
//! - The query is `websearch_to_tsquery`, which takes words, quoted
//!   phrases and `-word` and never fails on what it is given; the runtime
//!   makes `or` a word first ([`jadpo_std::search::phrase`]).
//! - The rank is `ts_rank`, which reads only the record's own words and
//!   the query, never other records', so a record a caller can't see
//!   never moves one they can (area 9): cast to `float8`, which holds its
//!   `real` exactly, so a page's cursor carries it unchanged.

use jadpo_std::SearchLanguage;
use jadpo_std::search::{COLUMN, PENDING, PENDING_FUNCTION, PENDING_TRIGGER, weight};

use crate::{ident, text_literal};

/// The language as the `regconfig` PostgreSQL names it: `'english'::regconfig`.
pub fn config(language: SearchLanguage) -> String {
    format!("{}::regconfig", text_literal(language.name()))
}

/// The generated column's expression: each of `columns` (a text field's
/// column, in `fields:` order) as words in `language`, weighted by its
/// place, joined into one `tsvector`.
pub fn document<S: AsRef<str>>(language: SearchLanguage, columns: &[S]) -> String {
    columns
        .iter()
        .enumerate()
        .map(|(at, column)| {
            format!(
                "setweight(to_tsvector({}, coalesce({}, '')), '{}')",
                config(language),
                ident(column.as_ref()),
                weight(at)
            )
        })
        .collect::<Vec<_>>()
        .join(" || ")
}

/// The column's type and how it is generated, as a column definition
/// writes it after its name.
pub fn column_type(language: SearchLanguage, columns: &[impl AsRef<str>]) -> String {
    format!(
        "tsvector GENERATED ALWAYS AS ({}) STORED",
        document(language, columns)
    )
}

/// What `phrase` (a parameter holding the phrase) asks for, in `language`.
pub fn query(language: SearchLanguage, phrase: &str) -> String {
    format!("websearch_to_tsquery({}, {phrase})", config(language))
}

/// `matches`: the record's words meet the query.
pub fn matches(query: &str) -> String {
    format!("{} @@ {query}", ident(COLUMN))
}

/// How well the record matches the query, as a `float8`.
pub fn rank(query: &str) -> String {
    format!("ts_rank({}, {query})::float8", ident(COLUMN))
}

// --- an engine instead of PostgreSQL (area 16; chunk C4) ---------------------

/// Creates the function each table searched in an engine runs after a row
/// changes: it notes the row's entity, by the born name the trigger gives
/// first, and its `id`, read from the column the trigger gives second, in
/// [`PENDING`], once however often the row changes before the commit's end
/// takes it. Its `RETURN NULL` changes no row.
pub fn create_pending_function() -> String {
    format!(
        "CREATE OR REPLACE FUNCTION {}() RETURNS trigger LANGUAGE plpgsql AS $jadpo$
BEGIN
    IF TG_OP = 'DELETE' THEN
        INSERT INTO {pending} (\"entity\", \"id\") VALUES (TG_ARGV[0], (to_jsonb(OLD) ->> TG_ARGV[1])::uuid) ON CONFLICT DO NOTHING;
    ELSE
        INSERT INTO {pending} (\"entity\", \"id\") VALUES (TG_ARGV[0], (to_jsonb(NEW) ->> TG_ARGV[1])::uuid) ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END
$jadpo$",
        ident(PENDING_FUNCTION),
        pending = ident(PENDING),
    )
}

/// Notes each row of `table` whose `columns` an engine keeps as it is
/// added, changed in one of them or deleted, cascades included: the
/// entity by its born name `born` and the row by its `id` column `id`.
pub fn create_pending_trigger(table: &str, columns: &[String], born: &str, id: &str) -> String {
    format!(
        "CREATE TRIGGER {} AFTER INSERT OR UPDATE OF {} OR DELETE ON {} FOR EACH ROW EXECUTE FUNCTION {}({}, {})",
        ident(PENDING_TRIGGER),
        crate::idents(columns),
        ident(table),
        ident(PENDING_FUNCTION),
        text_literal(born),
        text_literal(id),
    )
}

/// Drops `table`'s trigger, so one naming other columns can take its
/// place, or none.
pub fn drop_pending_trigger(table: &str) -> String {
    format!(
        "DROP TRIGGER IF EXISTS {} ON {}",
        ident(PENDING_TRIGGER),
        ident(table)
    )
}

/// One record of `table` as an engine is given it, by its `id` column
/// `id`, `$1`: each of `columns` as text, in turn; no row once it is gone.
pub fn read_document(table: &str, id: &str, columns: &[String]) -> String {
    let selected: Vec<String> = columns
        .iter()
        .map(|column| format!("{}::text", ident(column)))
        .collect();
    format!(
        "SELECT {} FROM {} WHERE {} = $1",
        selected.join(", "),
        ident(table),
        ident(id)
    )
}

/// How many records of `table` there are: what `jadpo search reindex`
/// sends (chunk C4b).
pub fn count_records(table: &str) -> String {
    format!("SELECT count(*) FROM {}", ident(table))
}

/// The `id`s, as text, of at most `$2` records of `table` after `$1`, a
/// `uuid` (or `NULL` for the first), in `id` order, by its `id` column
/// `id`: the records `jadpo search reindex` sends, a page at a time
/// (chunk C4b).
pub fn ids_after(table: &str, id: &str) -> String {
    let id = ident(id);
    format!(
        "SELECT {id}::text FROM {} WHERE $1::uuid IS NULL OR {id} > $1::uuid ORDER BY {id} LIMIT $2",
        ident(table)
    )
}

/// PostgreSQL's search of `table` in an engine's place, as `jadpo dev` and
/// tests ask it (area 16, "Development and tests use PostgreSQL search"):
/// the `id`s, as text, of the records whose words in `language` meet `$1`,
/// each of `filters` (a column) holding the text given after `$3` in turn,
/// best first, then by `id`, `$2` of them after passing over `$3`. Like an
/// engine's index, it holds every record, whatever policy or a lifecycle
/// says: the query reads those it finds again under both.
pub fn on_postgres(table: &str, id: &str, language: SearchLanguage, filters: &[String]) -> String {
    let asked = query(language, "$1");
    let mut conditions = vec![matches(&asked)];
    for (at, column) in filters.iter().enumerate() {
        let n = at + 4;
        conditions.push(format!(
            "(${n}::text IS NULL OR {}::text = ${n})",
            ident(column)
        ));
    }
    format!(
        "SELECT {id}::text FROM {} WHERE {} ORDER BY {} DESC, {id} LIMIT $2 OFFSET $3",
        ident(table),
        conditions.join(" AND "),
        rank(&asked),
        id = ident(id),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_listed_first_weigh_most() {
        assert_eq!(
            column_type(SearchLanguage::English, &["title", "notes"]),
            "tsvector GENERATED ALWAYS AS (setweight(to_tsvector('english'::regconfig, coalesce(\"title\", '')), 'A') || setweight(to_tsvector('english'::regconfig, coalesce(\"notes\", '')), 'B')) STORED"
        );
        let query = query(SearchLanguage::Simple, "$2");
        assert_eq!(query, "websearch_to_tsquery('simple'::regconfig, $2)");
        assert_eq!(
            matches(&query),
            "\"jadpo_search\" @@ websearch_to_tsquery('simple'::regconfig, $2)"
        );
        assert_eq!(
            rank(&query),
            "ts_rank(\"jadpo_search\", websearch_to_tsquery('simple'::regconfig, $2))::float8"
        );
    }
}
