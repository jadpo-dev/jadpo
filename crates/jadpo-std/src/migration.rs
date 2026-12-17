//! One store's share of a migration (area 5, "Migrations"): what
//! `jadpo-check` reads from a project's migration folders and
//! `jadpo-runtime` applies, as `jadpo migrate apply` and the test database
//! run it, so both read the same three facts the same way.

/// One migration of one store, as its folder holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    /// The folder's name, `20261020T1400_add_priority`: names sort in the
    /// order migrations apply.
    pub name: String,
    /// The digest a store records for it: of what the migration does to
    /// this store.
    pub digest: String,
    /// The store's SQL, run as one batch.
    pub sql: String,
}

/// A stored value of an application's type that `jadpo fix` swapped for
/// a standard type (area 19, "Swap to the standard type"; chunk Q7), kept
/// as that type's JSON in the field's old column: `jadpo migrate apply`
/// converts each by its shape, every part of the standard type read from
/// the member of the stored object the swap renamed, and the value kept
/// and checked by the field's rules, as any backfill in Jadpo is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Swap {
    /// The application's type, as the snapshot before the migration
    /// records it.
    pub from: String,
    /// The standard type it was swapped for.
    pub standard: String,
    /// Each of the standard type's parts, in its entry's order, with the
    /// member of the stored object it is read from: `None` for an
    /// optional part the application's type didn't have. Empty for a
    /// value held as text ([`Held::Text`]).
    pub parts: Vec<(String, Option<String>)>,
    /// Where the old column holds it.
    pub held: Held,
}

/// Where a swapped type's stored values are in the field's old column
/// (chunks Q7 and Q19).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Held {
    /// The field's value is the object, kept as its JSON (chunk Q7): the
    /// field moves to the standard type's columns.
    Object,
    /// The field's value is text in a column of its own (chunk Q19), as a
    /// `type.standard_clash` on a `Text` holds it: each is read whole by
    /// the standard type's own text reader, and the field moves to the
    /// standard type's columns.
    Text,
    /// The objects sit inside a value kept as JSON, at `within` (chunk
    /// Q19), as in a `List<Slot>`: each is converted where it is, and the
    /// whole value is read by the field's type now and written back in
    /// place. `number` is the standard type's codec in the plan's JSON
    /// table, which writes each converted object; the plan sets it.
    Inside { within: Within, number: u32 },
}

/// The places inside a value kept as JSON where a swapped object sits
/// (chunk Q19), from the shape the snapshot before the migration records:
/// only the branches that reach one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Within {
    /// The value here is the swapped object.
    Here,
    /// JSON's `null`, or the value within.
    Optional(Box<Within>),
    /// Each item of a list or a set.
    Items(Box<Within>),
    /// Each value of a map.
    Values(Box<Within>),
    /// These members of an object, each by the name it is stored under.
    Members(Vec<(String, Within)>),
    /// These variants of an enum with data, each by the name it is stored
    /// under (its `tag`), with the members of it that reach one.
    Variants(Vec<(String, Vec<(String, Within)>)>),
}

/// A rule across an entity's fields that a backfill worked out in Jadpo
/// holds each record it would write to, before it writes (area 5, "Rules
/// across an entity's fields"; chunk Q18), as a write is held: the record
/// as it would be once filled, each field from where the batch has it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeldRule {
    /// `Course.enough_seats`.
    pub name: String,
    pub rule: crate::across::CrossRule,
    /// Each of the entity's fields, in the order it declares them, as the
    /// rule's locals number them.
    pub fields: Vec<RuleField>,
}

/// Where a field of the record a backfill would write comes from, for a
/// [`HeldRule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleField {
    /// The value the backfill works out.
    Written,
    /// The stored field read at `at` among the fields the batch reads.
    /// `filled` when this migration fills it too: a row still without a
    /// value waits for that backfill, which holds the record to the rule
    /// once it has one. `refit` when this migration refits it: a stored
    /// value its rules now refuse waits for the refit the same way.
    Read { at: u32, filled: bool, refit: bool },
    /// A field the rule doesn't read.
    Unread,
}

/// The line that opens a backfill filled in batches (area 5, "Computed
/// backfills"; chunk 5.6b), as `jadpo migrate new` writes it: the field
/// and how each batch is worked out, then two statements, one counting
/// the rows left and one filling the next batch.
pub const BACKFILL_MARKER: &str = "-- backfill ";

/// How a backfill with an operation that has no SQL form is worked out,
/// in its marker's words (area 5, "Computed backfills"; chunk 5.6b2):
/// `jadpo migrate apply` reads each batch, works the values out in the
/// runtime and writes them back. Its marker is followed by three
/// statements: the count, the read and the write.
pub const IN_JADPO: &str = "in Jadpo";

/// The line that opens the last step's fill of a backfill worked out in
/// Jadpo (chunk 5.6b2): the rows servers still on the old build wrote
/// meanwhile, read and written back with the table locked against
/// writes, in the transaction that makes the column required.
pub const FILL_MARKER: &str = "-- fill ";

/// After a [`FILL_MARKER`]'s field, a D1 store's check of every value
/// stored (area 5, "Actions on D1"; chunk Q20e): its one statement reads
/// each row's key, its version and the value, and `jadpo migrate apply`
/// refuses the migration while one doesn't read with the field's type
/// now, changing nothing.
pub const CHECKED_IN_JADPO: &str = "checked in Jadpo";

/// After a [`FILL_MARKER`]'s field, a D1 store's rewrite of the stored
/// values its field no longer reads or allows (chunk Q20e): its read gives
/// each row's key, its version, the value and the columns the backfill
/// reads, and only the rows whose value the field's type or rules now
/// refuse are worked out in Jadpo and written back.
pub const REWRITTEN_IN_JADPO: &str = "rewritten in Jadpo";

/// The line that opens the check of a structured field's stored values
/// (area 5, "Storage types"; chunk 5.9c), when its type may no longer
/// read them: `jadpo migrate apply` reads each batch's values with the
/// field's type now and refuses the migration while one doesn't read.
/// Its marker is followed by two statements: the count and the read.
pub const CHECK_MARKER: &str = "-- check ";

/// The line that opens the rewrite of the stored values a structured
/// field's type no longer reads (chunk 5.9c), with a backfill worked out
/// in Jadpo: followed by the count, the read and the write, as a backfill
/// in Jadpo's marker is.
pub const REWRITE_MARKER: &str = "-- rewrite ";

/// The line that opens the search for stored records a new unique rule
/// would refuse (area 5, "Unique rules"): the rule, then one statement
/// giving each set of records holding the same value, the `id`s of its
/// first few and how many there are. `jadpo migrate apply` runs it where
/// it stands and refuses the migration, naming them, while it finds any.
pub const DUPLICATES_MARKER: &str = "-- duplicates ";

/// The line that opens the count of stored values a field's rules refuse
/// (area 5, "A field's rules in the database"; chunk Q3c), before the
/// check holding them is proved: the field and its rules as written, then
/// one statement giving how many. `jadpo migrate apply` runs it where it
/// stands and refuses the migration, naming the count, while it finds
/// any.
pub const BREAKS_MARKER: &str = "-- breaks ";

/// The line that opens a step of statements of its own (chunk 5.8b),
/// followed by what it does: a backfill's last steps, each its own
/// transaction, so the one that reads every row holds no lock that keeps
/// reads out, and the one that takes such a lock reads no row.
pub const STEP_MARKER: &str = "-- step: ";

/// What a store's section of a migration does, step by step: statements
/// run together in one transaction, and backfills filled in batches,
/// each batch in its own transaction (chunk 5.6b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Statements run as one batch, in one transaction.
    Once(String),
    Batches(Batches),
    /// Statements and fills worked out in Jadpo, run in order in one
    /// transaction: a backfill's last step when Jadpo works it out
    /// (chunk 5.6b2).
    Mixed(Vec<Part>),
}

/// One part of a [`Step::Mixed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Statements run as one batch.
    Sql(String),
    Fill(Fill),
}

/// The rows still without a value, worked out in Jadpo and written back
/// (chunk 5.6b2); on D1, also a field's stored values checked, or those
/// it no longer reads or allows rewritten (chunk Q20e).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fill {
    /// The field it fills, `Todo.priority`.
    pub field: String,
    /// What it does with the rows it reads: [`Work::Fill`] but for a D1
    /// store's [`CHECKED_IN_JADPO`] and [`REWRITTEN_IN_JADPO`].
    pub work: Work,
    /// A statement giving each row still without a value: its key, then
    /// the columns the backfill reads.
    pub read: String,
    /// A statement taking the keys as `$1` and their values as `$2`, two
    /// arrays in the same order, and filling the rows still without one.
    /// Empty for a check.
    pub write: String,
}

/// What a step in batches does with each batch's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Fills the rows still without a value (chunks 5.6b and 5.6b2).
    Fill,
    /// Reads every stored value with the field's type now, changing
    /// nothing, and refuses the migration while one doesn't read (chunk
    /// 5.9c).
    Check,
    /// Rewrites the stored values the field's type no longer reads with
    /// its backfill (chunk 5.9c).
    Rewrite,
}

/// A backfill filled in batches until a batch finds no row left, or a
/// structured field's stored values checked or rewritten so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batches {
    /// The field it fills, `Todo.priority`.
    pub field: String,
    pub work: Work,
    /// How each batch is worked out, in the marker's words: `by UPDATE`,
    /// or [`IN_JADPO`].
    pub how: String,
    /// One statement giving how many rows are left to fill.
    pub count: String,
    /// One batch: a statement taking the key the last batch ended at as
    /// `$1` (a `uuid`, the nil UUID before the first). By `UPDATE`, it
    /// gives the key this batch ended at, `NULL` when no row is left past
    /// it, and how many rows it filled. In Jadpo, it gives the batch's
    /// rows still without a value, locked, each its key and then the
    /// columns the backfill reads, and [`Batches::write`] writes their
    /// values back.
    pub batch: String,
    /// In Jadpo: the statement writing a batch's values back, as
    /// [`Fill::write`] does.
    pub write: Option<String>,
}

/// A piece of a step's statements, as [`split_at_searches`] splits
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchPiece {
    /// Statements run as one batch.
    Sql(String),
    /// The search for the stored records `rule` would refuse: `query`
    /// gives each set of them.
    Duplicates { rule: String, query: String },
    /// The count of the stored values of `field` that break `rules`, as
    /// written (`` `max: 5` ``): `query` gives how many (chunk Q3c).
    Breaks {
        field: String,
        rules: String,
        query: String,
    },
}

/// `sql`, a step's statements, split at each search for the records a
/// new unique rule would refuse and each count of the stored values a
/// field's rules refuse, in order.
pub fn split_at_searches(sql: &str) -> Vec<SearchPiece> {
    let mut out = Vec::new();
    let mut once = String::new();
    let mut lines = sql.lines();
    while let Some(line) = lines.next() {
        let duplicates = line.strip_prefix(DUPLICATES_MARKER);
        let breaks = line.strip_prefix(BREAKS_MARKER);
        if duplicates.is_none() && breaks.is_none() {
            once.push_str(line);
            once.push('\n');
            continue;
        }
        if !once.trim().is_empty() {
            out.push(SearchPiece::Sql(once.trim().to_string()));
        }
        once.clear();
        let mut query = String::new();
        for line in lines.by_ref() {
            query.push_str(line);
            if let Some(done) = query.strip_suffix(';') {
                query = done.to_string();
                break;
            }
            query.push('\n');
        }
        let query = query.trim().to_string();
        match (duplicates, breaks) {
            (Some(rest), _) => out.push(SearchPiece::Duplicates {
                rule: rest
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                query,
            }),
            (_, Some(rest)) => {
                let (field, rules) = rest.split_once(": ").unwrap_or((rest, ""));
                out.push(SearchPiece::Breaks {
                    field: field.trim().to_string(),
                    rules: rules.trim().to_string(),
                    query,
                });
            }
            _ => {}
        }
    }
    if !once.trim().is_empty() {
        out.push(SearchPiece::Sql(once.trim().to_string()));
    }
    out
}

/// How a migration creates an extension, as `jadpo migrate new` writes it.
const CREATE_EXTENSION: &str = "CREATE EXTENSION IF NOT EXISTS ";

/// How a migration builds an HNSW index, as `jadpo migrate new` writes it.
const USING_HNSW: &str = " USING hnsw ";

/// The pgvector a store needs once it has an HNSW index: 0.8.0, whose
/// iterative scans a `nearest` query turns on (area 21, chunk 5.5v1b).
pub const ITERATIVE_SCANS: (&str, [u32; 3]) = ("vector", [0, 8, 0]);

impl Migration {
    /// The PostgreSQL extensions it creates, in the order it creates them:
    /// pgvector's `vector` in the first migration with a vector column
    /// (area 21, chunk 5.5v1), which `jadpo migrate apply` checks the
    /// database offers before running anything, and the start-up check
    /// that it has.
    pub fn extensions(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for line in self.sql.lines() {
            let Some(rest) = line.trim().strip_prefix(CREATE_EXTENSION) else {
                continue;
            };
            let name = rest.trim_end_matches(';').trim();
            let name = match name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
                Some(quoted) => quoted.replace("\"\"", "\""),
                None => name.to_string(),
            };
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    /// Its steps, in order: everything up to a backfill's marker is one
    /// step, the backfill's statements another, and so on; a step's
    /// marker starts another. A fill worked out in Jadpo joins the
    /// statements around it in one step.
    pub fn steps(&self) -> Vec<Step> {
        let mut out = Vec::new();
        let mut once = String::new();
        let mut parts: Vec<Part> = Vec::new();
        let mut lines = self.sql.lines();
        let close = |once: &mut String, parts: &mut Vec<Part>, out: &mut Vec<Step>| {
            let sql = once.trim();
            if !sql.is_empty() {
                parts.push(Part::Sql(sql.to_string()));
            }
            once.clear();
            match parts.as_slice() {
                [] => {}
                [Part::Sql(sql)] => {
                    out.push(Step::Once(sql.clone()));
                    parts.clear();
                }
                _ => out.push(Step::Mixed(std::mem::take(parts))),
            }
        };
        fn statement<'l>(lines: &mut impl Iterator<Item = &'l str>) -> String {
            let mut text = String::new();
            for line in lines.by_ref() {
                text.push_str(line);
                if let Some(done) = text.strip_suffix(';') {
                    return done.to_string();
                }
                text.push('\n');
            }
            text
        }
        while let Some(line) = lines.next() {
            if line.starts_with(STEP_MARKER) {
                close(&mut once, &mut parts, &mut out);
                continue;
            }
            if let Some(rest) = line.strip_prefix(FILL_MARKER) {
                let sql = once.trim();
                if !sql.is_empty() {
                    parts.push(Part::Sql(sql.to_string()));
                }
                once.clear();
                let (field, how) = rest.split_once(' ').unwrap_or((rest, ""));
                let work = if how.starts_with(CHECKED_IN_JADPO) {
                    Work::Check
                } else if how.starts_with(REWRITTEN_IN_JADPO) {
                    Work::Rewrite
                } else {
                    Work::Fill
                };
                let read = statement(&mut lines);
                let write = match work {
                    Work::Check => String::new(),
                    Work::Fill | Work::Rewrite => statement(&mut lines),
                };
                parts.push(Part::Fill(Fill {
                    field: field.to_string(),
                    work,
                    read,
                    write,
                }));
                continue;
            }
            let marked = [
                (BACKFILL_MARKER, Work::Fill),
                (CHECK_MARKER, Work::Check),
                (REWRITE_MARKER, Work::Rewrite),
            ]
            .into_iter()
            .find_map(|(marker, work)| line.strip_prefix(marker).map(|rest| (rest, work)));
            let Some((rest, work)) = marked else {
                once.push_str(line);
                once.push('\n');
                continue;
            };
            close(&mut once, &mut parts, &mut out);
            let (field, how) = rest.split_once(": ").unwrap_or((rest, ""));
            let how = how.split(',').next().unwrap_or_default().trim();
            let count = statement(&mut lines);
            let batch = statement(&mut lines);
            let write = (how == IN_JADPO && work != Work::Check).then(|| statement(&mut lines));
            out.push(Step::Batches(Batches {
                field: field.to_string(),
                work,
                how: how.to_string(),
                count,
                batch,
                write,
            }));
        }
        close(&mut once, &mut parts, &mut out);
        out
    }

    /// Whether it runs in steps, each in a transaction of its own: it
    /// fills a backfill in batches, checks or rewrites a structured
    /// field's stored values so, or proves a check holding a field's
    /// rules in a step of its own (chunk Q3c).
    pub fn has_steps(&self) -> bool {
        self.sql.lines().any(|line| {
            line.starts_with(BACKFILL_MARKER)
                || line.starts_with(CHECK_MARKER)
                || line.starts_with(REWRITE_MARKER)
                || line.starts_with(STEP_MARKER)
        })
    }
    /// The least version of each extension it needs, beyond having it:
    /// pgvector 0.8.0 for a migration that builds an HNSW index, which only
    /// a `nearest` query asks for, since its queries run with pgvector's
    /// iterative scans (area 21, chunk 5.5v1b).
    pub fn least_versions(&self) -> Vec<(String, [u32; 3])> {
        if self
            .sql
            .lines()
            .any(|line| line.starts_with("CREATE INDEX ") && line.contains(USING_HNSW))
        {
            let (extension, least) = ITERATIVE_SCANS;
            return vec![(extension.to_string(), least)];
        }
        Vec::new()
    }
}

/// An extension's version as PostgreSQL gives it (`0.8.7`, `0.7.0`), as
/// three numbers, a missing part 0; `None` when it doesn't start with a
/// number.
pub fn version(text: &str) -> Option<[u32; 3]> {
    let mut out = [0u32; 3];
    let mut parts = text.split('.');
    for (at, slot) in out.iter_mut().enumerate() {
        let Some(part) = parts.next() else {
            break;
        };
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return if at == 0 { None } else { Some(out) };
        }
        *slot = digits.parse().ok()?;
        if digits.len() < part.len() {
            break;
        }
    }
    Some(out)
}

/// A version as PostgreSQL writes it: `0.8.0`.
pub fn version_text(version: [u32; 3]) -> String {
    format!("{}.{}.{}", version[0], version[1], version[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extensions_a_migration_creates_are_read_from_its_sql() {
        let migration = Migration {
            name: "20261020T1400_initial".into(),
            digest: "0".into(),
            sql: "CREATE EXTENSION IF NOT EXISTS \"vector\";\nCREATE TABLE \"article\" (\n    \"id\" uuid NOT NULL\n);\n".into(),
        };
        assert_eq!(migration.extensions(), ["vector"]);
        let none = Migration {
            sql: "CREATE TABLE \"article\" ();".into(),
            ..migration
        };
        assert!(none.extensions().is_empty());
        assert!(none.least_versions().is_empty());
    }

    #[test]
    fn an_hnsw_index_needs_pgvector_0_8() {
        let migration = Migration {
            name: "20261020T1500_closest_articles".into(),
            digest: "0".into(),
            sql: "CREATE INDEX \"help_article_body_meaning_idx\" ON \"help_article\" USING hnsw (\"body_meaning\" vector_cosine_ops);\n".into(),
        };
        assert_eq!(
            migration.least_versions(),
            [("vector".to_string(), [0, 8, 0])]
        );
        assert_eq!(version("0.8.7"), Some([0, 8, 7]));
        assert_eq!(version("0.7.0"), Some([0, 7, 0]));
        assert_eq!(version("0.10"), Some([0, 10, 0]));
        assert_eq!(version("1.0.0-dev"), Some([1, 0, 0]));
        assert_eq!(version("unknown"), None);
        assert!(version("0.7.4").unwrap() < [0, 8, 0]);
        assert!(version("0.10.0").unwrap() > [0, 8, 0]);
        assert_eq!(version_text([0, 8, 0]), "0.8.0");
    }

    #[test]
    fn a_backfill_in_batches_is_a_step_of_its_own() {
        let migration = Migration {
            name: "20261101T0900_priority".into(),
            digest: "0".into(),
            sql: "ALTER TABLE \"todo\" ADD COLUMN \"priority\" text;\n-- backfill Todo.priority: by UPDATE, 1000 rows a batch\nSELECT count(*) FROM \"todo\";\nWITH batch AS (\nSELECT 1\n) SELECT 2;\nALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into(),
        };
        assert!(migration.has_steps());
        assert_eq!(
            migration.steps(),
            vec![
                Step::Once("ALTER TABLE \"todo\" ADD COLUMN \"priority\" text;".into()),
                Step::Batches(Batches {
                    field: "Todo.priority".into(),
                    work: Work::Fill,
                    how: "by UPDATE".into(),
                    count: "SELECT count(*) FROM \"todo\"".into(),
                    batch: "WITH batch AS (\nSELECT 1\n) SELECT 2".into(),
                    write: None,
                }),
                Step::Once("ALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into()),
            ]
        );
    }

    #[test]
    fn a_step_marker_starts_a_step_of_its_own() {
        let migration = Migration {
            name: "20261101T0900_priority".into(),
            digest: "0".into(),
            sql: "LOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;\nALTER TABLE \"todo\" ADD CONSTRAINT \"todo_priority_filled\" CHECK (\"priority\" IS NOT NULL) NOT VALID;\n-- step: check every row has a value\nALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_priority_filled\";\n-- step: require a value\nALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into(),
        };
        assert_eq!(
            migration.steps(),
            vec![
                Step::Once("LOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;\nALTER TABLE \"todo\" ADD CONSTRAINT \"todo_priority_filled\" CHECK (\"priority\" IS NOT NULL) NOT VALID;".into()),
                Step::Once("ALTER TABLE \"todo\" VALIDATE CONSTRAINT \"todo_priority_filled\";".into()),
                Step::Once("ALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into()),
            ]
        );
    }

    #[test]
    fn a_backfill_in_jadpo_reads_and_writes_each_batch_and_fills_the_rest_in_its_last_step() {
        let migration = Migration {
            name: "20261101T0900_priority".into(),
            digest: "0".into(),
            sql: "ALTER TABLE \"todo\" ADD COLUMN \"priority\" text;\n-- backfill Todo.priority: in Jadpo, 1000 rows a batch\nSELECT count(*) FROM \"todo\";\nSELECT \"id\" FROM \"todo\";\nUPDATE \"todo\" SET x;\nLOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;\n-- fill Todo.priority in Jadpo: the rows written meanwhile\nSELECT \"id\" FROM \"todo\" WHERE y;\nUPDATE \"todo\" SET z;\nALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into(),
        };
        assert_eq!(
            migration.steps(),
            vec![
                Step::Once("ALTER TABLE \"todo\" ADD COLUMN \"priority\" text;".into()),
                Step::Batches(Batches {
                    field: "Todo.priority".into(),
                    work: Work::Fill,
                    how: IN_JADPO.into(),
                    count: "SELECT count(*) FROM \"todo\"".into(),
                    batch: "SELECT \"id\" FROM \"todo\"".into(),
                    write: Some("UPDATE \"todo\" SET x".into()),
                }),
                Step::Mixed(vec![
                    Part::Sql("LOCK TABLE \"todo\" IN SHARE ROW EXCLUSIVE MODE;".into()),
                    Part::Fill(Fill {
                        field: "Todo.priority".into(),
                        work: Work::Fill,
                        read: "SELECT \"id\" FROM \"todo\" WHERE y".into(),
                        write: "UPDATE \"todo\" SET z".into(),
                    }),
                    Part::Sql(
                        "ALTER TABLE \"todo\" ALTER COLUMN \"priority\" SET NOT NULL;".into()
                    ),
                ]),
            ]
        );
    }

    #[test]
    fn a_check_reads_its_batches_and_a_rewrite_writes_them_back() {
        let migration = Migration {
            name: "20261101T0900_shorten_tags".into(),
            digest: "0".into(),
            sql: "-- check Parcel.label: in Jadpo, 1000 rows a batch\nSELECT count(*) FROM \"parcel\";\nSELECT \"id\", \"label\" FROM \"parcel\";\n-- rewrite Parcel.delivery: in Jadpo, 1000 rows a batch\nSELECT count(*) FROM \"parcel\";\nSELECT \"id\", \"delivery\" FROM \"parcel\";\nUPDATE \"parcel\" SET x;".into(),
        };
        assert!(migration.has_steps());
        assert_eq!(
            migration.steps(),
            vec![
                Step::Batches(Batches {
                    field: "Parcel.label".into(),
                    work: Work::Check,
                    how: IN_JADPO.into(),
                    count: "SELECT count(*) FROM \"parcel\"".into(),
                    batch: "SELECT \"id\", \"label\" FROM \"parcel\"".into(),
                    write: None,
                }),
                Step::Batches(Batches {
                    field: "Parcel.delivery".into(),
                    work: Work::Rewrite,
                    how: IN_JADPO.into(),
                    count: "SELECT count(*) FROM \"parcel\"".into(),
                    batch: "SELECT \"id\", \"delivery\" FROM \"parcel\"".into(),
                    write: Some("UPDATE \"parcel\" SET x".into()),
                }),
            ]
        );
    }

    #[test]
    fn a_count_of_values_a_fields_rules_refuse_is_a_search_and_its_proof_a_step() {
        // Chunk Q3c.
        let migration = Migration {
            name: "20261101T0900_longer_names".into(),
            digest: "0".into(),
            sql: "ALTER TABLE \"tool\" ADD CONSTRAINT \"tool_stars_rules\" CHECK (\"stars\" <= 5) NOT VALID;\n-- step: check every stored value keeps its field's rules\n-- breaks Tool.stars: `max: 5`\nSELECT count(*) FROM \"tool\" WHERE NOT (\"stars\" <= 5);\nALTER TABLE \"tool\" VALIDATE CONSTRAINT \"tool_stars_rules\";".into(),
        };
        assert!(migration.has_steps());
        let steps = migration.steps();
        assert_eq!(steps.len(), 2);
        let Step::Once(proof) = &steps[1] else {
            panic!("{steps:?}");
        };
        assert_eq!(
            split_at_searches(proof),
            vec![
                SearchPiece::Breaks {
                    field: "Tool.stars".into(),
                    rules: "`max: 5`".into(),
                    query: "SELECT count(*) FROM \"tool\" WHERE NOT (\"stars\" <= 5)".into(),
                },
                SearchPiece::Sql(
                    "ALTER TABLE \"tool\" VALIDATE CONSTRAINT \"tool_stars_rules\";".into()
                ),
            ]
        );
    }
}
