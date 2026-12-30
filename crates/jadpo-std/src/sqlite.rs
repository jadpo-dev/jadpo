//! SQLite, as a D1 store speaks it (area 5, "Actions on D1"; chunk Q20):
//! the PostgreSQL text Jadpo writes, translated, the columns a D1 store's
//! tables hold and the type each is read as, and how a value is written to
//! SQLite and read back.
//!
//! Every statement Jadpo sends has one author, `jadpo-sql` or the
//! runtime's own system statements, and is written in a small part of
//! PostgreSQL's language. A D1 store runs the same text translated here,
//! in one place, so a query reads and writes the same on PostgreSQL and on
//! D1, and `jadpo sql` prints what D1 is sent. What the translation can't
//! write for SQLite is refused ([`Untranslatable`]): `jadpo check` refuses
//! a query or a write of an entity in a D1 store whose statement is, and
//! the D1 driver refuses a system statement that is, before it is sent.
//!
//! - [`translate`]: a statement, its parameters as SQLite numbers them
//!   (`$3` is `?3`), and the type of each column it gives back, which
//!   SQLite's rows don't say.
//! - [`Tables`]: a D1 store's tables, each column with the type it is
//!   read as, its unique constraints and its foreign keys, which the D1
//!   driver names a refusal by.
//! - [`column_type`] and [`declared`]: a column type as PostgreSQL writes
//!   it, the type it is read as, and the type SQLite declares it with.
//! - [`value`]: a value as SQLite holds it, and back.

use serde::Serialize;

use crate::SqlType;

mod columns;
mod lex;
pub mod preview;
mod translate;
pub mod value;

pub use preview::Preview;
pub use translate::translate;

/// The column each entity's table on D1 keeps its row version in (area 5,
/// "Actions on D1"): SQLite has no `xmin`, so every write to the row moves
/// it on, and a statement that compares PostgreSQL's `xmin` compares it.
pub const VERSION: &str = "jadpo_version";

/// A statement the translation can't write for SQLite, saying what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Untranslatable(pub String);

impl std::fmt::Display for Untranslatable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A statement as SQLite runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    /// Its SQLite text, its parameters numbered as PostgreSQL's were:
    /// empty for one SQLite has no need of, such as `LOCK TABLE`.
    pub sql: String,
    /// The type of each column it gives back, in order.
    pub columns: Vec<Source>,
    /// The table it writes, for an `INSERT`, `UPDATE` or `DELETE`.
    pub writes: Option<String>,
    /// For a write, what it would do, read before it is sent in an
    /// action's batch ([`preview`]), or why that can't be read yet.
    pub preview: Option<Result<Preview, Untranslatable>>,
    /// For a delete PostgreSQL runs as one statement that writes inside a
    /// `WITH`, removing what goes with the records it deletes, the steps
    /// after the delete itself, which `sql` is.
    pub apart: Option<Apart>,
}

/// What goes with the records a delete removes, taken apart from it
/// (chunk Q20e): a person's sign-in state, their grants, and those of the
/// records the delete reaches through its references (area 15,
/// "Retention"). PostgreSQL removes them in the delete's own statement,
/// inside a `WITH`, which SQLite can't run, so on D1 each is a statement
/// of its own, sent after the delete in the same batch and reading the
/// records' `id`s from a JSON array parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apart {
    /// The parameter the deleted records' `id`s are bound to, after the
    /// statement's own: those of the records reached as entity `n` are
    /// bound to `first + n`.
    pub first: usize,
    /// How many entities' `id`s are bound: the deleted one's and each
    /// reached.
    pub entities: usize,
    /// The read that finds the records the delete reaches, from the
    /// deleted `id`s bound to `first`: rows of entity number and `id`.
    pub reached: Option<String>,
    /// Each step after the delete, in the order it runs.
    pub then: Vec<String>,
}

/// Where a column's type comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Type(SqlType),
    /// The parameter it gives back, numbered from 1: its type is the
    /// value's.
    Param(usize),
    /// An item of the array parameter `json_each` reads, numbered from 1:
    /// its type is the array's items'.
    Element(usize),
    /// Not known: read as the value SQLite gives (an integer, a real,
    /// text, a blob).
    Unknown,
}

/// A D1 store's tables, as the D1 driver reads and names them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Tables {
    pub tables: Vec<Table>,
}

/// One table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Table {
    pub name: String,
    /// Its columns, in the order they are declared.
    pub columns: Vec<Column>,
    /// Whether it keeps a row version ([`VERSION`]): an entity's table.
    pub versioned: bool,
    /// Its primary key and unique constraints, by name, with their columns.
    pub unique: Vec<Constraint>,
    /// Its foreign keys, by name, with their columns.
    pub references: Vec<Constraint>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Column {
    pub name: String,
    pub ty: SqlType,
    /// The value a row written without it starts with, as SQLite writes
    /// it.
    #[serde(default)]
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Constraint {
    pub name: String,
    pub columns: Vec<String>,
    /// For a foreign key, the table it refers to.
    pub table: Option<String>,
    /// For a foreign key, whether a row it refers to can't be deleted
    /// while it does (`ON DELETE RESTRICT`).
    #[serde(default)]
    pub restricts: bool,
}

impl Constraint {
    /// A primary key or unique constraint `name` on `columns`.
    pub fn unique(name: &str, columns: &[&str]) -> Constraint {
        Constraint {
            name: name.to_string(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            table: None,
            restricts: false,
        }
    }
}

impl Tables {
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }

    /// These tables, with the runtime's own bookkeeping, which no
    /// migration holds: `jadpo_migrations` and `jadpo_migration_steps`.
    pub fn with_runtime(mut self) -> Tables {
        let column = |name: &str, ty: SqlType| Column {
            name: name.into(),
            ty,
            default: None,
        };
        for (name, columns) in [
            (
                "jadpo_migrations",
                vec![
                    column("name", SqlType::Text),
                    column("digest", SqlType::Text),
                    column("applied_at", SqlType::Timestamp),
                ],
            ),
            (
                "jadpo_migration_steps",
                vec![
                    column("name", SqlType::Text),
                    column("digest", SqlType::Text),
                    column("step", SqlType::Int4),
                    column("after", SqlType::Uuid),
                ],
            ),
        ] {
            if self.table(name).is_none() {
                self.tables.push(Table {
                    name: name.into(),
                    columns,
                    versioned: false,
                    unique: vec![Constraint::unique(&format!("{name}_pkey"), &["name"])],
                    references: Vec::new(),
                });
            }
        }
        self
    }
}

impl Table {
    /// The type column `name` is read as.
    pub fn column(&self, name: &str) -> Option<SqlType> {
        if self.versioned && name == VERSION {
            return Some(SqlType::Int8);
        }
        self.columns
            .iter()
            .find(|column| column.name == name)
            .map(|column| column.ty)
    }
}

/// The type a column PostgreSQL declares as `sql_type` (`uuid`,
/// `timestamptz(3)`, `numeric(10, 2)`, `uuid[]`) is read as on D1; `None`
/// for one D1 doesn't hold yet: a range, a vector, a geography, an array
/// of floats.
pub fn column_type(sql_type: &str) -> Option<SqlType> {
    let base = sql_type
        .split('(')
        .next()
        .unwrap_or(sql_type)
        .trim()
        .to_ascii_lowercase();
    if let Some(element) = base.strip_suffix("[]") {
        return match column_type(element)? {
            SqlType::Float8 => None,
            element => Some(element.array()),
        };
    }
    Some(match base.as_str() {
        "uuid" => SqlType::Uuid,
        "text" | "varchar" | "character varying" | "char" | "character" | "citext" => SqlType::Text,
        "boolean" | "bool" => SqlType::Bool,
        "smallint" | "int2" => SqlType::Int2,
        "integer" | "int" | "int4" => SqlType::Int4,
        "bigint" | "int8" => SqlType::Int8,
        "numeric" | "decimal" => SqlType::Numeric,
        "bytea" => SqlType::Bytes,
        "timestamptz" | "timestamp with time zone" => SqlType::Timestamp,
        "timestamp" | "timestamp without time zone" => SqlType::LocalTimestamp,
        "date" => SqlType::Date,
        "time" | "time without time zone" => SqlType::Time,
        "jsonb" | "json" => SqlType::Json,
        "double precision" | "float8" => SqlType::Float8,
        _ => return None,
    })
}

/// The type SQLite declares a column read as `ty` with, which gives the
/// column the affinity its values keep: a number `INTEGER` (a `Bool` too,
/// as 0 or 1), raw bytes `BLOB`, a double `REAL`, and everything else
/// `TEXT`, an instant as UTC text to the millisecond
/// (`2026-01-15T12:00:00.000Z`), which sorts as it compares.
pub fn declared(ty: SqlType) -> &'static str {
    match ty {
        SqlType::Bool | SqlType::Int2 | SqlType::Int4 | SqlType::Int8 => "INTEGER",
        SqlType::Bytes => "BLOB",
        SqlType::Float8 => "REAL",
        _ => "TEXT",
    }
}

/// The statements of `sql`, SQL written for SQLite such as a migration's,
/// each without its `;`: split where a `;` ends one, outside strings,
/// quoted names and comments.
pub fn split(sql: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                current.push(c);
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    current.push(c);
                }
                '-' if chars.peek() == Some(&'-') => {
                    for c in chars.by_ref() {
                        if c == '\n' {
                            current.push('\n');
                            break;
                        }
                    }
                }
                ';' => {
                    let statement = current.trim();
                    if !statement.is_empty() {
                        out.push(statement.to_string());
                    }
                    current.clear();
                }
                _ => current.push(c),
            },
        }
    }
    let statement = current.trim();
    if !statement.is_empty() {
        out.push(statement.to_string());
    }
    out
}

/// `name` quoted as an identifier.
pub fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_splits_where_a_statement_ends() {
        assert_eq!(
            split(
                "-- a comment; not a statement\nCREATE TABLE \"a;b\" (\"x\" TEXT CHECK (\"x\" <> ';'));\nCREATE INDEX \"i\" ON \"a;b\" (\"x\");\n"
            ),
            vec![
                "CREATE TABLE \"a;b\" (\"x\" TEXT CHECK (\"x\" <> ';'))".to_string(),
                "CREATE INDEX \"i\" ON \"a;b\" (\"x\")".to_string(),
            ]
        );
    }

    #[test]
    fn a_column_is_read_as_its_postgresql_type_says() {
        assert_eq!(column_type("uuid"), Some(SqlType::Uuid));
        assert_eq!(column_type("timestamptz(3)"), Some(SqlType::Timestamp));
        assert_eq!(column_type("numeric(10, 2)"), Some(SqlType::Numeric));
        assert_eq!(column_type("bigint"), Some(SqlType::Int8));
        assert_eq!(column_type("uuid[]"), Some(SqlType::Uuid.array()));
        assert_eq!(column_type("float8[]"), None);
        assert_eq!(column_type("geography(Point, 4326)"), None);
        assert_eq!(declared(SqlType::Bool), "INTEGER");
        assert_eq!(declared(SqlType::Timestamp), "TEXT");
    }

    /// A D1 store's tables are in the plan, whose canonical bytes leave no
    /// field out, so a column without a default and a reference that
    /// doesn't restrict are written too.
    #[test]
    fn tables_have_canonical_bytes() {
        let tables = Tables {
            tables: vec![Table {
                name: "todo".to_string(),
                columns: vec![Column {
                    name: "id".to_string(),
                    ty: SqlType::Uuid,
                    default: None,
                }],
                versioned: true,
                unique: vec![Constraint::unique("todo_pkey", &["id"])],
                references: vec![Constraint {
                    name: "todo_list_id_fkey".to_string(),
                    columns: vec!["list_id".to_string()],
                    table: Some("list".to_string()),
                    restricts: false,
                }],
            }],
        };
        let bytes = crate::canonical::to_bytes(&tables).expect("canonical bytes");
        let back: Tables = crate::canonical::from_bytes(&bytes).expect("read back");
        assert_eq!(back, tables);
    }
}
