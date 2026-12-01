//! PostgreSQL text (docs/compiler-runtime.md §2.1): every condition,
//! statement and table definition the compiler writes is rendered here,
//! from parts the checker, the graph's migrations and the plan decide, so
//! the SQL has one author and reads the same wherever it lands.
//!
//! - [`aggregate`]: an aggregate query's groups, totals and their order.
//! - [`condition`]: the model of a condition on one entity's fields (a
//!   query's `where:` lines, a lifecycle's `visible:` and `when:`) and its
//!   renderer, which the plan's statements and the checker's partial
//!   indexes both use, through a [`Bind`] that says where a parameter goes.
//! - [`form`]: the SQL form of each standard operation that has one
//!   (area 19, "SQL forms"), written from its arguments' SQL, for computed
//!   backfills, aggregate queries and a query's conditions, which
//!   [`condition`] lowers one way for every operation (chunk 6.3b).
//! - [`identity`]: how callers are looked up and their credentials kept.
//! - [`literal`]: a value written into a statement's text where it takes
//!   no parameters, as the storage codec made it (chunk 5.5w3b).
//! - [`search`]: an entity's searchable words, what a search asks for and
//!   how well a record matches (area 16, "Search"; chunk B12).
//! - [`statement`]: the reads, writes and purges the plan runs.
//! - [`table`]: what a migration does to a store's tables.
//!
//! It depends only on `jadpo-std`, so the graph, the checker and the plan
//! may all depend on it. Nothing here decides what a statement does: a
//! function takes the columns, conditions and values its caller chose, and
//! writes them as PostgreSQL does. Identifiers are always quoted, so a
//! table called `user` or `order` is a name, not a keyword.

pub mod aggregate;
pub mod condition;
pub mod form;
pub mod identity;
pub mod literal;
pub mod outgoing;
pub mod policy;
pub mod search;
pub mod statement;
pub mod table;
pub mod totals;

pub use condition::{
    Bind, Call, CallArg, Column, Columns, Compare, Condition, Fixed, Kept, Lowering, Part, Related,
    Search, Test, Value, compares_parts, condition, lowering, ordered_parts, orders_by_parts,
    value,
};

/// An identifier, always quoted: a table called `user` or `order` is a
/// keyword unquoted.
pub fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Identifiers, quoted, joined by `, `.
pub fn idents<S: AsRef<str>>(names: &[S]) -> String {
    names
        .iter()
        .map(|name| ident(name.as_ref()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Text the compiler holds, not a program's value, as a literal: a
/// column's comment, a code a check constraint names. Escaped as
/// [`literal::text_value`] escapes a value (`'it''s'`, `E'a\\b'`); the NUL
/// character, which none of these holds and PostgreSQL text can't, is left
/// out.
pub fn text_literal(text: &str) -> String {
    literal::text_value(&text.replace('\0', "")).unwrap_or_default()
}

/// The parameter at `position` among a statement's, counted from 0:
/// `$1` for the first.
pub fn placeholder(position: usize) -> String {
    format!("${}", position + 1)
}

/// `NULL`: a field left without a value.
pub const NULL: &str = "NULL";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_quoted_and_text_escaped() {
        assert_eq!(ident("order"), "\"order\"");
        assert_eq!(ident("a\"b"), "\"a\"\"b\"");
        assert_eq!(idents(&["id", "title"]), "\"id\", \"title\"");
        assert_eq!(text_literal("it's"), "'it''s'");
        assert_eq!(text_literal("a\\b"), "E'a\\\\b'");
        assert_eq!(placeholder(0), "$1");
    }

    #[test]
    fn a_vector_s_index_is_hnsw_with_its_operator_class() {
        let column = [table::IndexColumn {
            name: "body_meaning",
            collate: false,
            digest: false,
        }];
        assert_eq!(
            table::create_index(
                "help_article",
                "help_article_body_meaning_idx",
                &column,
                None,
                Some(table::IndexMethod {
                    name: "hnsw",
                    operator_class: "vector_cosine_ops",
                    cast: None,
                    with: &[],
                })
            ),
            "CREATE INDEX \"help_article_body_meaning_idx\" ON \"help_article\" USING hnsw (\"body_meaning\" vector_cosine_ops)"
        );
        // A longer vector's, at half precision and tuned (chunk 5.5v1c).
        assert_eq!(
            table::create_index(
                "help_article",
                "help_article_body_meaning_idx",
                &column,
                Some("\"deleted_at\" IS NULL"),
                Some(table::IndexMethod {
                    name: "hnsw",
                    operator_class: "halfvec_cosine_ops",
                    cast: Some("halfvec(3072)"),
                    with: &[("m".to_string(), 24), ("ef_construction".to_string(), 128)],
                })
            ),
            "CREATE INDEX \"help_article_body_meaning_idx\" ON \"help_article\" USING hnsw ((\"body_meaning\"::halfvec(3072)) halfvec_cosine_ops) WITH (m = 24, ef_construction = 128) WHERE \"deleted_at\" IS NULL"
        );
        assert_eq!(
            table::create_index(
                "help_article",
                "help_article_title_idx",
                &column,
                None,
                None
            ),
            "CREATE INDEX \"help_article_title_idx\" ON \"help_article\" (\"body_meaning\")"
        );
    }

    #[test]
    fn a_box_filter_s_index_holds_the_point_cast_to_geometry() {
        let column = [table::IndexColumn {
            name: "spot",
            collate: false,
            digest: false,
        }];
        assert_eq!(
            table::create_index(
                "bakery",
                "bakery_spot_box_idx",
                &column,
                None,
                Some(table::IndexMethod {
                    name: "gist",
                    operator_class: "",
                    cast: Some("geometry"),
                    with: &[],
                })
            ),
            "CREATE INDEX \"bakery_spot_box_idx\" ON \"bakery\" USING gist ((\"spot\"::geometry))"
        );
    }
}
