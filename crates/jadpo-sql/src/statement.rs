//! The statements the plan runs (area 6, "Named queries", "The operations
//! every entity gets"; area 5, "Lifecycle"): reads with their includes and
//! pages, writes, and a lifecycle's purge, rendered from the columns,
//! conditions and parameters the plan chose. Each statement's text is fixed
//! when the project is compiled, so the same operation always sends the
//! same statement.
//!
//! Clauses come one to a line, an inner statement two spaces in, so
//! `jadpo sql` prints a statement as it is sent.

use crate::{ident, idents, text_literal};

/// `SELECT` of `columns` from `table`, each line led by `indent`.
pub fn select<S: AsRef<str>>(columns: &[S], table: &str, indent: &str) -> String {
    format!(
        "{indent}SELECT {}\n{indent}FROM {}",
        idents(columns),
        ident(table)
    )
}

/// `SELECT` of `columns` and whether `grant` holds for each row, the last
/// column, from `table`: a read that tells a row policy hides from one that
/// isn't there in one statement.
pub fn select_granted<S: AsRef<str>>(columns: &[S], grant: &str, table: &str) -> String {
    format!(
        "SELECT {}, {} IS TRUE AS \"jadpo_permitted\"\nFROM {}",
        idents(columns),
        parenthesised(grant),
        ident(table)
    )
}

/// `condition` in parentheses, unless one pair already holds all of it.
fn parenthesised(condition: &str) -> String {
    let mut depth = 0usize;
    let mut closes_at_end = false;
    for (at, c) in condition.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    closes_at_end = at + 1 == condition.len();
                    if !closes_at_end {
                        break;
                    }
                }
            }
            _ if depth == 0 => break,
            _ => {}
        }
    }
    if condition.starts_with('(') && closes_at_end {
        condition.to_string()
    } else {
        format!("({condition})")
    }
}

/// The column a search's ranked read selects its rank as (area 16,
/// "Search"; chunk B12).
pub const RANK: &str = "jadpo_rank";

/// A search's read with no `order:` (area 16, "Search"; chunk B12):
/// `columns` of `table` and the `rank` expression as [`RANK`], where
/// `conditions` hold, the best matches first, then by `tie` (the `id`),
/// at most `limit`.
pub fn ranked<S: AsRef<str>>(
    columns: &[S],
    table: &str,
    rank: &str,
    conditions: &[String],
    limit: Option<&str>,
    tie: &str,
) -> String {
    let mut sql = format!(
        "SELECT {}, {rank} AS {}\nFROM {}",
        idents(columns),
        ident(RANK),
        ident(table)
    );
    where_clause(&mut sql, conditions, "");
    sql.push_str(&format!(
        "\nORDER BY {} DESC, {} ASC",
        ident(RANK),
        ident(tie)
    ));
    if let Some(limit) = limit {
        self::limit(&mut sql, limit, "");
    }
    sql
}

/// The condition that starts a ranked page after its cursor: the records
/// ranked below the last one's `rank_param`, or ranked the same with a
/// greater `tie`; every record when there is no cursor.
pub fn after_rank(rank: &str, rank_param: &str, tie: &str, tie_param: &str) -> String {
    let tie = ident(tie);
    format!(
        "({rank_param} IS NULL OR {rank} < {rank_param} OR ({rank} = {rank_param} AND {tie} > {tie_param}))"
    )
}

/// The column a nearest-neighbour read selects its distance as.
pub const DISTANCE: &str = "jadpo_distance";

/// A nearest-neighbour read (area 21, chunk 5.5v1b): `columns` of `table`
/// and the `distance` expression as [`DISTANCE`], where `conditions`
/// hold, nearest first by the `order` expression alone and at most
/// `limit`, the one order an HNSW index serves; then the rows it found
/// ordered again by the distance and `tie` (the `id`), outside, since
/// PostgreSQL reads no HNSW index for an order with a second key. `order`
/// is the distance itself, or for a vector indexed at half precision the
/// same distance between `halfvec` casts, as its index holds (chunk
/// 5.5v1c).
pub fn nearest<S: AsRef<str>>(
    columns: &[S],
    table: &str,
    distance: &str,
    order: &str,
    conditions: &[String],
    limit: &str,
    tie: &str,
) -> String {
    let mut inner = format!(
        "  SELECT {}, {distance} AS {}\n  FROM {}",
        idents(columns),
        ident(DISTANCE),
        ident(table)
    );
    where_clause(&mut inner, conditions, "  ");
    inner.push_str(&format!("\n  ORDER BY {order}\n  LIMIT {limit}"));
    format!(
        "SELECT *\nFROM (\n{inner}\n) AS \"nearest\"\nORDER BY {}, {}",
        ident(DISTANCE),
        ident(tie)
    )
}

/// The distance by `metric` from `from` (a parameter) to `column`'s vector
/// of `dimensions` items, both cast to half precision, as an index on a
/// vector of 2,001 to 4,000 dimensions holds it (area 21, chunk 5.5v1c):
/// the parameter is cast to `vector(n)` first, so the server infers
/// `vector` for it, the binary format the runtime sends.
pub fn half_precision_distance(
    column: &str,
    metric: jadpo_std::VectorDistance,
    from: &str,
    dimensions: u64,
) -> String {
    let n = dimensions;
    format!(
        "{}::halfvec({n}) {} {from}::vector({n})::halfvec({n})",
        ident(column),
        metric.operator()
    )
}

/// The settings a nearest-neighbour read runs with first, for the rest of
/// its transaction (area 21, chunks 5.5v1b and 5.8c): `ef_search`
/// candidates, and pgvector's iterative scans in strict order, visiting at
/// most `max_scan_tuples` records, so a filtered search still fills its
/// limit (pgvector 0.8.0 and later).
pub fn search_settings(ef_search: u64, max_scan_tuples: u32) -> Vec<String> {
    vec![
        format!("SET LOCAL hnsw.ef_search = {ef_search}"),
        "SET LOCAL hnsw.iterative_scan = strict_order".to_string(),
        format!("SET LOCAL hnsw.max_scan_tuples = {max_scan_tuples}"),
    ]
}

/// An exact nearest-neighbour read, for a vector too long for an index
/// (area 21, chunk 5.5v1c): every row where `conditions` hold measured,
/// then ordered by the distance and `tie` in one statement, since no
/// index is read.
pub fn nearest_exact<S: AsRef<str>>(
    columns: &[S],
    table: &str,
    distance: &str,
    conditions: &[String],
    limit: &str,
    tie: &str,
) -> String {
    let mut sql = format!(
        "SELECT {}, {distance} AS {}\nFROM {}",
        idents(columns),
        ident(DISTANCE),
        ident(table)
    );
    where_clause(&mut sql, conditions, "");
    sql.push_str(&format!(
        "\nORDER BY {}, {}\nLIMIT {limit}",
        ident(DISTANCE),
        ident(tie)
    ));
    sql
}

/// The column a read ordered by `geo.distance` selects PostGIS's distance
/// as (area 20, chunk 5.5u5).
pub const MEASURED: &str = "jadpo_measured";

/// A read ordered by `geo.distance` (area 20, "Queries", chunk 5.5u5):
/// `columns` of `table` and the `measured` distance as [`MEASURED`], where
/// `conditions` hold, nearest first by it and then `tie` (the `id`), at
/// most `limit`. The runtime orders the rows again by the distance Jadpo
/// works out, which the margin the conditions search keeps in reach.
pub fn by_distance<S: AsRef<str>>(
    columns: &[S],
    table: &str,
    measured: &str,
    conditions: &[String],
    limit: &str,
    tie: &str,
) -> String {
    let mut sql = format!(
        "SELECT {}, {measured} AS {}\nFROM {}",
        idents(columns),
        ident(MEASURED),
        ident(table)
    );
    where_clause(&mut sql, conditions, "");
    sql.push_str(&format!(
        "\nORDER BY {}, {}\nLIMIT {limit}",
        ident(MEASURED),
        ident(tie)
    ));
    sql
}

/// The alias of an aggregate read's grouped rows.
const GROUPED: &str = "grouped";

/// An aggregate read (area 6, "Counts, sums and groups"; chunk 5.6c), one
/// statement however many records it counts: inside, each of `columns`
/// (an expression and the name it is selected as) from `table` where
/// `conditions` hold, `GROUP BY` the `groups` expressions when there are
/// any; outside, each of `rows` (an expression of the inside's names and
/// the name it is selected as), ordered by `order` (an expression of the
/// inside's names and whether it sorts descending) and at most `most`
/// rows. Outside, a value worked out from several totals (an average from
/// its sum and its count) names each of them once.
pub fn grouped(
    columns: &[(String, String)],
    table: &str,
    conditions: &[String],
    groups: &[String],
    rows: &[(String, String)],
    order: &[(String, bool)],
    most: Option<&str>,
) -> String {
    let selected: Vec<String> = columns
        .iter()
        .map(|(expr, name)| format!("    {expr} AS {}", ident(name)))
        .collect();
    let mut inner = format!(
        "  SELECT\n{}\n  FROM {}",
        selected.join(",\n"),
        ident(table)
    );
    where_clause(&mut inner, conditions, "  ");
    if !groups.is_empty() {
        inner.push_str(&format!("\n  GROUP BY {}", groups.join(", ")));
    }
    let outside: Vec<String> = rows
        .iter()
        .map(|(expr, name)| {
            if *expr == ident(name) {
                expr.clone()
            } else {
                format!("{expr} AS {}", ident(name))
            }
        })
        .collect();
    let mut sql = format!(
        "SELECT {}\nFROM (\n{inner}\n) AS {}",
        outside.join(", "),
        ident(GROUPED)
    );
    if !order.is_empty() {
        let terms: Vec<String> = order
            .iter()
            .map(|(expr, descending)| {
                format!("{expr} {}", if *descending { "DESC" } else { "ASC" })
            })
            .collect();
        sql.push_str(&format!("\nORDER BY {}", terms.join(", ")));
    }
    if let Some(n) = most {
        limit(&mut sql, n, "");
    }
    sql
}

/// `SELECT 1` from `table`: whether a row is there.
pub fn select_one(table: &str) -> String {
    format!("SELECT 1\nFROM {}", ident(table))
}

/// `SELECT` of each of `values` from `table`, one to a line: what a row
/// holds, worked out by the database.
pub fn select_values(table: &str, values: &[String]) -> String {
    format!(
        "SELECT {}\nFROM {}",
        values.join(",\n       "),
        ident(table)
    )
}

/// `value` held to a type's lower bound, written into the statement (area
/// 6, "A one-step update that refuses"; chunk Q2b): `("stock" - $1) >=
/// 0`. The bound is a number from the type's rules, never a value from a
/// request.
pub fn at_least(value: &str, bound: &str) -> String {
    format!("{value} >= {bound}")
}

/// `value` held to a type's upper bound, as [`at_least`] holds it to its
/// lower one.
pub fn at_most(value: &str, bound: &str) -> String {
    format!("{value} <= {bound}")
}

/// How many characters `text` holds, as Jadpo counts them, in Unicode
/// characters.
pub fn char_length(text: &str) -> String {
    format!("char_length({text})")
}

/// The row version (PostgreSQL's `xmin`, as text) of each of `table`'s
/// rows whose `id` is among the array `$1`, with its `id`: what a snapshot
/// read before an outside call loaded, read again in that snapshot before
/// it closes (area 6, "Outside calls hold no transaction"; chunk 7.4).
pub fn row_versions(table: &str) -> String {
    format!(
        "SELECT {}, {}::text\nFROM {}\nWHERE {} = ANY($1)",
        ident("id"),
        ident("xmin"),
        ident(table),
        ident("id")
    )
}

/// The row version of `table`'s row whose `id` is `$1`, locked as an
/// update locks it: what a write after an outside call compares with the
/// version loaded before it (chunk 7.4).
pub fn row_version(table: &str) -> String {
    format!(
        "SELECT {}::text\nFROM {}\nWHERE {} = $1\nFOR NO KEY UPDATE",
        ident("xmin"),
        ident(table),
        ident("id")
    )
}

/// A mutation's expected pre-call version, or typed NULL when it needs
/// no check. The UPDATE or DELETE both checks and locks its matching row.
pub fn holds_row_version(expected: &str) -> String {
    format!("({expected}::text IS NULL OR \"xmin\"::text = {expected})")
}

/// Adds `conditions` to `sql` as its `WHERE`, one to a line.
pub fn where_clause(sql: &mut String, conditions: &[String], indent: &str) {
    for (i, condition) in conditions.iter().enumerate() {
        let word = if i == 0 { "WHERE" } else { "  AND" };
        sql.push_str(&format!("\n{indent}{word} {condition}"));
    }
}

/// One field of an order: its column, whether it sorts text by code point
/// (`COLLATE "C"`, as Jadpo compares text), and its direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order<'a> {
    pub column: &'a str,
    pub collate: bool,
    pub descending: bool,
    /// Whether the column may be `NULL`: it then sorts `NULLS LAST`, in
    /// either direction (area 6, "What can be sorted").
    pub nullable: bool,
    /// An enum's codes in its declared order, which it sorts by (chunk
    /// 10.13); `None` for any other column.
    pub codes: Option<&'a [String]>,
}

/// An order's fields, `qualifier.`-prefixed when one is given.
fn order_terms(order: &[Order<'_>], qualifier: Option<&str>) -> String {
    order
        .iter()
        .map(|field| {
            let prefix = qualifier.map_or_else(String::new, |q| format!("{}.", ident(q)));
            let column = format!("{prefix}{}", ident(field.column));
            format!(
                "{} {}{}",
                sorted_by(&column, field.collate, field.codes),
                if field.descending { "DESC" } else { "ASC" },
                if field.nullable { " NULLS LAST" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What `value` (a column or a parameter) sorts as: an enum's place among
/// its codes in declared order, text by code point, or itself.
fn sorted_by(value: &str, text: bool, codes: Option<&[String]>) -> String {
    match codes {
        Some(codes) => enum_position(value, codes),
        None => format!("{value}{}", collate(text)),
    }
}

/// An enum's place in its declared order: `array_position` of the codes
/// it is stored as, as a group of one sorts (area 6, "Aggregates").
pub fn enum_position(value: &str, codes: &[String]) -> String {
    let codes: Vec<String> = codes.iter().map(|code| text_literal(code)).collect();
    format!(
        "array_position(ARRAY[{}]::text[], ({value})::text)",
        codes.join(", ")
    )
}

/// ` COLLATE "C"` when `text` sorts by code point.
fn collate(text: bool) -> &'static str {
    if text { " COLLATE \"C\"" } else { "" }
}

/// Adds `ORDER BY` of `order` to `sql`.
pub fn order_by(sql: &mut String, order: &[Order<'_>], indent: &str) {
    sql.push_str(&format!("\n{indent}ORDER BY {}", order_terms(order, None)));
}

/// Adds `LIMIT` of `n` (a number or a parameter) to `sql`.
pub fn limit(sql: &mut String, n: &str, indent: &str) {
    sql.push_str(&format!("\n{indent}LIMIT {n}"));
}

/// `column = value`, a value as SQL: a condition, or a `SET` assignment.
pub fn equal(column: &str, value: &str) -> String {
    format!("{} = {value}", ident(column))
}

/// `column <> value`: a record's version other than the one a change was
/// made from (area 6, "A change made from an old copy"; chunk Q16).
pub fn not_equal(column: &str, value: &str) -> String {
    format!("{} <> {value}", ident(column))
}

/// `column < value`.
pub fn less_than(column: &str, value: &str) -> String {
    format!("{} < {value}", ident(column))
}

/// `column = ANY(keys)`: the rows an include's keys match.
pub fn any(column: &str, keys: &str) -> String {
    format!("{} = ANY({keys})", ident(column))
}

/// One field of the cursor a page continues after: its column, its
/// parameter, whether it sorts text by code point, and its direction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct After<'a> {
    pub column: &'a str,
    pub param: String,
    pub collate: bool,
    pub descending: bool,
    /// Whether the column may be `NULL`, which sorts last either way.
    pub nullable: bool,
    /// An enum's codes in declared order, as [`Order::codes`].
    pub codes: Option<&'a [String]>,
}

/// The condition that starts a page after its cursor: the rows past the
/// cursor's values of the order's fields, or every row when there is no
/// cursor (its first parameter `NULL`); `None` for an order of no fields.
pub fn after(parts: &[After<'_>]) -> Option<String> {
    if parts.iter().any(|part| part.nullable) {
        return after_nullable(parts);
    }
    let first = parts.first()?;
    let column = |part: &After<'_>| sorted_by(&ident(part.column), part.collate, part.codes);
    let param = |part: &After<'_>| sorted_by(&part.param, part.collate, part.codes);
    let past_op = |part: &After<'_>| if part.descending { "<" } else { ">" };
    let same = parts.iter().all(|p| p.descending == first.descending);
    let past = if same {
        let op = past_op(first);
        if parts.len() == 1 {
            format!("{} {op} {}", column(first), param(first))
        } else {
            format!(
                "({}) {op} ({})",
                parts.iter().map(column).collect::<Vec<_>>().join(", "),
                parts.iter().map(param).collect::<Vec<_>>().join(", ")
            )
        }
    } else {
        // Mixed directions: past on the first field, or equal on it and
        // past on the next, and so on.
        let mut alternatives = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let mut terms: Vec<String> = parts
                .iter()
                .take(i)
                .map(|p| format!("{} = {}", column(p), param(p)))
                .collect();
            terms.push(format!(
                "{} {} {}",
                column(part),
                past_op(part),
                param(part)
            ));
            alternatives.push(if terms.len() == 1 {
                terms.remove(0)
            } else {
                format!("({})", terms.join(" AND "))
            });
        }
        format!("({})", alternatives.join(" OR "))
    };
    Some(format!("({} IS NULL OR {past})", first.param))
}

/// [`after`] for an order with a column that may be `NULL`, sorted last
/// in either direction: past on the first column, or equal on it and past
/// on the next, and so on, where a `NULL` equals a `NULL` and every value
/// comes before one. The order's last column is its tie-break, never
/// `NULL` in a row, so its parameter says whether there is a cursor.
fn after_nullable(parts: &[After<'_>]) -> Option<String> {
    let last = parts.last()?;
    let column = |part: &After<'_>| sorted_by(&ident(part.column), part.collate, part.codes);
    let param = |part: &After<'_>| sorted_by(&part.param, part.collate, part.codes);
    let equal = |part: &After<'_>| {
        if part.nullable {
            format!("{} IS NOT DISTINCT FROM {}", column(part), param(part))
        } else {
            format!("{} = {}", column(part), param(part))
        }
    };
    let past = |part: &After<'_>| {
        let op = if part.descending { "<" } else { ">" };
        if part.nullable {
            // After a value come the greater (or lesser) values and every
            // `NULL`; after a `NULL`, nothing is past on this column.
            format!(
                "({} IS NOT NULL AND ({} {op} {} OR {} IS NULL))",
                part.param,
                column(part),
                param(part),
                ident(part.column)
            )
        } else {
            format!("{} {op} {}", column(part), param(part))
        }
    };
    let mut alternatives = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let mut terms: Vec<String> = parts.iter().take(i).map(equal).collect();
        terms.push(past(part));
        alternatives.push(if terms.len() == 1 {
            terms.remove(0)
        } else {
            format!("({})", terms.join(" AND "))
        });
    }
    Some(format!(
        "({} IS NULL OR ({}))",
        last.param,
        alternatives.join(" OR ")
    ))
}

/// The alias of an include's keys and of each one's rows.
const KEY: &str = "key";
const ROW: &str = "row";

/// `column` matching the key a children include's row is read for.
pub fn matches_key(column: &str) -> String {
    format!("{} = {}.{}", ident(column), ident(KEY), ident("id"))
}

/// A children include: for each of `keys`, the rows of `inner` (which
/// orders and limits each record's list on its own, its first column the
/// key), as the key then each of `columns`, ordered by key, then `order`.
pub fn children(keys: &str, columns: &[&str], inner: &str, order: &[Order<'_>]) -> String {
    let key = format!("{}.{}", ident(KEY), ident("id"));
    let outer: Vec<String> = std::iter::once(key.clone())
        .chain(
            columns
                .iter()
                .map(|column| format!("{}.{}", ident(ROW), ident(column))),
        )
        .collect();
    format!(
        "SELECT {}\nFROM unnest({keys}) AS {}({})\nCROSS JOIN LATERAL (\n{inner}\n) AS {}\nORDER BY {key}, {}",
        outer.join(", "),
        ident(KEY),
        ident("id"),
        ident(ROW),
        order_terms(order, Some(ROW))
    )
}

/// `INSERT` of `values` into `columns` of `table`, returning `returning`.
pub fn insert<S: AsRef<str>>(
    table: &str,
    columns: &[&str],
    values: &[String],
    returning: &[S],
) -> String {
    format!(
        "INSERT INTO {} ({})\nVALUES ({})\nRETURNING {}",
        ident(table),
        idents(columns),
        values.join(", "),
        idents(returning)
    )
}

/// `UPDATE` of `table` with `assignments` ([`equal`], [`set_when`]), one
/// to a line.
pub fn update(table: &str, assignments: &[String]) -> String {
    format!(
        "UPDATE {}\nSET {}",
        ident(table),
        assignments.join(",\n    ")
    )
}

/// `DELETE` from `table`.
pub fn delete(table: &str) -> String {
    format!("DELETE FROM {}", ident(table))
}

/// Adds `RETURNING` of `columns` to `sql`.
pub fn returning<S: AsRef<str>>(sql: &mut String, columns: &[S]) {
    sql.push_str(&format!("\nRETURNING {}", idents(columns)));
}

/// The tenants a caller belongs to, `$1` their user's `id` (chunk Q15):
/// each membership's table, the column naming its tenant and the one
/// naming its member, every tenant any of them names the caller in, each
/// once.
pub fn tenants_of(memberships: &[(&str, &str, &str)]) -> String {
    memberships
        .iter()
        .map(|(table, scope, member)| {
            format!(
                "SELECT {} FROM {} WHERE {} = $1",
                ident(scope),
                ident(table),
                ident(member)
            )
        })
        .collect::<Vec<_>>()
        .join("\nUNION\n")
}

/// What an update calls the row as it was before it, in its own statement
/// (area 5, "What a change clears"; chunk Q15): a name no field can take.
pub const BEFORE: &str = "jadpo before";

/// Adds to `sql`, an `UPDATE` of `table` before its `WHERE`, a `FROM` of
/// the row whose `id` is `id` holding `columns` as they are before the
/// update, locked as the update locks it (chunk Q15). The lock is taken
/// as the row is read, so at read committed a row another transaction
/// changed meanwhile is read as that one left it, and the values the
/// update gives back as before ([`before`]) are those it replaced. Each
/// column is renamed, so a column the statement names bare is still the
/// updated row's.
pub fn from_before(sql: &mut String, table: &str, columns: &[String], id: &str) {
    let held: Vec<String> = columns
        .iter()
        .map(|column| format!("{} AS {}", ident(column), ident(&before_name(column))))
        .collect();
    sql.push_str(&format!(
        "\nFROM (SELECT {} FROM {} WHERE {} = {id} FOR NO KEY UPDATE) AS {}",
        held.join(", "),
        ident(table),
        ident("id"),
        ident(BEFORE)
    ));
}

/// The name [`from_before`] gives `column`.
fn before_name(column: &str) -> String {
    format!("{BEFORE} {column}")
}

/// `column`'s value before the update [`from_before`] reads it for, as
/// its `RETURNING` names it.
pub fn before(column: &str) -> String {
    format!("{}.{}", ident(BEFORE), ident(&before_name(column)))
}

/// Adds `RETURNING` of `columns`, then of `also`, each already SQL, to
/// `sql`.
pub fn returning_also<S: AsRef<str>>(sql: &mut String, columns: &[S], also: &[String]) {
    let mut listed: Vec<String> = columns
        .iter()
        .map(|column| ident(column.as_ref()))
        .collect();
    listed.extend(also.iter().cloned());
    sql.push_str(&format!("\nRETURNING {}", listed.join(", ")));
}

/// `column = CASE WHEN when THEN value ELSE column END`: `column` set to
/// `value` only when `when` holds, as a patch sets a field it supplied.
pub fn set_when(column: &str, when: &str, value: &str) -> String {
    let column = ident(column);
    format!("{column} = CASE WHEN {when} THEN {value} ELSE {column} END")
}

/// A column's own value, as a `SET` that changes nothing assigns it.
pub fn column(name: &str) -> String {
    ident(name)
}

/// `lhs + rhs`, or `lhs || rhs` joining text, worked out by the database.
pub fn plus(lhs: &str, rhs: &str, text: bool) -> String {
    format!("({lhs} {} {rhs})", if text { "||" } else { "+" })
}

/// `lhs - rhs`.
pub fn minus(lhs: &str, rhs: &str) -> String {
    format!("({lhs} - {rhs})")
}

/// `-operand`.
pub fn negate(operand: &str) -> String {
    format!("(-{operand})")
}

/// `minor`, minor units of money the database worked out, held to what
/// an amount holds (area 19, "Money and payments"; chunk Q2): past 2^53 - 1
/// either side the statement fails as `numeric_value_out_of_range`, as
/// `+` on an `Int` past 64 bits does, since past that working one out in
/// code is overflow. Within it, `minor` times 1; past it, times
/// `i64::MAX`, which overflows, with no branch for the planner to work
/// out ahead.
pub fn money_minor(minor: &str) -> String {
    let limit = jadpo_std::http::SAFE_INTEGER + 1;
    let past = i64::MAX - 1;
    format!("({minor} * (1 + LEAST(abs({minor}) / {limit}, 1) * {past}))")
}

/// `change`, a `DELETE` or an `UPDATE` up to its `WHERE <key> IN (`, of
/// the rows whose `key` is one `batch` picks, returning `returning`.
/// `batch` has a `LIMIT` and locks what it picks, so it is in a `WITH`,
/// which Postgres runs once. Written inside the `IN` it could run again for
/// each row of the table, when Postgres takes the table to be empty, and
/// pick more each time, as a row this statement has changed is passed over.
/// The `WITH`'s name starts as only Jadpo's own do, since an entity's table
/// of the same name couldn't be changed.
fn picked_once(batch: &str, change: &str, key: &str, returning: &str) -> String {
    format!(
        "WITH {due} AS (\n{batch}\n)\n{change}SELECT {key} FROM {due})\nRETURNING {returning}",
        due = ident("jadpo_due"),
    )
}

/// One purge batch: `DELETE` from `table` of at most `batch` rows meeting
/// `conditions`, oldest `since` first, locked without waiting on any
/// another transaction holds, returning their `id`s.
pub fn purge(table: &str, conditions: &[String], since: &str, batch: u32) -> String {
    let mut inner = format!("  SELECT {}\n  FROM {}", ident("id"), ident(table));
    where_clause(&mut inner, conditions, "  ");
    inner.push_str(&format!(
        "\n  ORDER BY {} ASC, {} ASC\n  LIMIT {batch}\n  FOR UPDATE SKIP LOCKED",
        ident(since),
        ident("id")
    ));
    let id = ident("id");
    picked_once(
        &inner,
        &format!("DELETE FROM {}\nWHERE {id} IN (", ident(table)),
        &id,
        &id,
    )
}

/// A time-series entity's retention (area 15, "On a time-series entity";
/// chunk TS2): TimescaleDB's `drop_chunks` of each partition of `table`'s
/// hypertable whose span ends at or before `cutoff`, a row for each it
/// drops.
pub fn drop_partitions(table: &str, cutoff: &str) -> String {
    format!(
        "SELECT drop_chunks({}::regclass, older_than => ({cutoff})::timestamptz)",
        crate::text_literal(&ident(table))
    )
}

/// The records the partitions [`drop_partitions`] would drop at `cutoff`
/// hold: those whose partition is one `show_chunks` names for the same
/// cutoff. `time` before the cutoff lets the database read only the
/// partitions that may be among them.
pub fn partition_records(table: &str, time: &str, cutoff: &str) -> String {
    let relation = crate::text_literal(&ident(table));
    format!(
        "SELECT count(*)\nFROM {}\nWHERE {} < ({cutoff})::timestamptz\n  AND tableoid = ANY (ARRAY(SELECT show_chunks({relation}::regclass, older_than => ({cutoff})::timestamptz)::oid))",
        ident(table),
        ident(time)
    )
}

/// One retention batch's clearing (area 15, "Retention"): an `UPDATE` of
/// `table` setting each of `cleared` to `NULL` and each of `set`, a
/// column, to the SQL beside it, on at most `batch` rows meeting
/// `conditions`, oldest `since` first, locked without waiting on any
/// another transaction holds, returning their `id`s.
pub fn clear(
    table: &str,
    cleared: &[String],
    set: &[(String, String)],
    conditions: &[String],
    since: &str,
    batch: u32,
) -> String {
    let mut inner = format!("  SELECT {}\n  FROM {}", ident("id"), ident(table));
    where_clause(&mut inner, conditions, "  ");
    inner.push_str(&format!(
        "\n  ORDER BY {} ASC, {} ASC\n  LIMIT {batch}\n  FOR UPDATE SKIP LOCKED",
        ident(since),
        ident("id")
    ));
    let set: Vec<String> = cleared
        .iter()
        .map(|column| format!("{} = NULL", ident(column)))
        .chain(
            set.iter()
                .map(|(column, value)| format!("{} = {value}", ident(column))),
        )
        .collect();
    let id = ident("id");
    picked_once(
        &inner,
        &format!(
            "UPDATE {}\nSET {}\nWHERE {id} IN (",
            ident(table),
            set.join(",\n  ")
        ),
        &id,
        &id,
    )
}

/// Any of `columns` holding a value: a field stored in several columns,
/// such as `Money`, holds one when any of them does.
pub fn any_present(columns: &[&str]) -> String {
    let each: Vec<String> = columns
        .iter()
        .map(|column| format!("{} IS NOT NULL", ident(column)))
        .collect();
    match each.as_slice() {
        [one] => one.clone(),
        _ => format!("({})", each.join(" OR ")),
    }
}

/// `delete`, a `DELETE ... RETURNING "id"`, with the rows of each of
/// `removed`, a table and the column holding the `id` of a record of the
/// entity numbered beside it, deleted in the same statement: a person's
/// sign-in state deleted with them (area 15, "Retention"). Entity 0 is
/// the one `delete` deletes; any other is reached from it through
/// `cascades`, which a recursive query follows from the records deleted,
/// as the statement's snapshot still shows them, each record once
/// (chunk P4). It returns the deleted records' `id`s, as `delete` does.
pub fn with_removed(
    delete: &str,
    cascades: &[Cascade<'_>],
    removed: &[(usize, &str, &str)],
) -> String {
    with_removed_giving(delete, cascades, removed, &[])
}

/// [`with_removed`] of a `delete` that also returns `giving` after `id`,
/// which the statement gives back after each `id` too: the values a
/// cache's entries are kept apart by (chunk Q15).
pub fn with_removed_giving(
    delete: &str,
    cascades: &[Cascade<'_>],
    removed: &[(usize, &str, &str)],
    giving: &[String],
) -> String {
    with_removed_granted(delete, cascades, removed, giving, &[])
}

/// [`with_removed_giving`] that also takes the OAuth grants of each record
/// of `granted` it deletes or reaches through `cascades` (area 11, "A
/// grant follows its owner's record"; chunk K12c): deleted from
/// `jadpo_grants` in the same statement, and those of a connection whose
/// provider takes a revocation moved, still sealed, to
/// `jadpo_grant_revocations` for the tick, as an erasure's are
/// ([`erase`]), so no sealed token outlives its owner's record.
pub fn with_removed_granted(
    delete: &str,
    cascades: &[Cascade<'_>],
    removed: &[(usize, &str, &str)],
    giving: &[String],
    granted: &[Granted<'_>],
) -> String {
    let mut parts = vec![format!(
        "{} AS (\n{}\n)",
        ident("expired"),
        indented(delete, "  ")
    )];
    let reaching = (removed.iter().any(|(entity, ..)| *entity > 0)
        || granted.iter().any(|granted| granted.entity > 0))
        && !cascades.is_empty();
    if reaching {
        let edges: Vec<String> = cascades
            .iter()
            .enumerate()
            .map(|(i, cascade)| {
                let alias = ident(&format!("edge{}", i + 1));
                format!(
                    "SELECT {} AS \"parent\", {alias}.{} AS \"parent_id\", {} AS \"entity\", {alias}.\"id\" AS \"id\" FROM {} AS {alias}",
                    cascade.from,
                    ident(cascade.column),
                    cascade.to,
                    ident(cascade.table)
                )
            })
            .collect();
        parts.push(format!(
            "{} ({}, {}) AS (\n  SELECT 0, {}.{} FROM {}\n  UNION\n  SELECT \"edge\".\"entity\", \"edge\".\"id\"\n  FROM \"reached\"\n  JOIN (\n    {}\n  ) AS \"edge\" ON \"edge\".\"parent\" = \"reached\".\"entity\" AND \"edge\".\"parent_id\" = \"reached\".\"id\"\n)",
            ident("reached"),
            ident("entity"),
            ident("id"),
            ident("expired"),
            ident("id"),
            ident("expired"),
            edges.join("\n    UNION ALL\n    ")
        ));
    }
    let whose = |entity: usize| {
        if reaching {
            format!(
                "SELECT {} FROM {} WHERE {} = {entity}",
                ident("id"),
                ident("reached"),
                ident("entity")
            )
        } else {
            format!("SELECT {} FROM {}", ident("id"), ident("expired"))
        }
    };
    for (i, (entity, table, column)) in removed.iter().enumerate() {
        parts.push(format!(
            "{} AS (\n  DELETE FROM {}\n  WHERE {} IN ({})\n)",
            ident(&format!("removed{}", i + 1)),
            ident(table),
            ident(column),
            whose(*entity),
        ));
    }
    for (i, granted) in granted.iter().enumerate() {
        parts.extend(grants_ended(i, granted, &whose(granted.entity)));
    }
    let mut given = vec![ident("id")];
    given.extend(giving.iter().map(|column| ident(column)));
    format!(
        "WITH{} {}\nSELECT {} FROM {}",
        if reaching { " RECURSIVE" } else { "" },
        parts.join(", "),
        given.join(", "),
        ident("expired")
    )
}

/// `text` with every line indented by `by`.
fn indented(text: &str, by: &str) -> String {
    text.lines()
        .map(|line| format!("{by}{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `NOT EXISTS` a record holding a row of `table` through `path`: each
/// step a table and its column referring to the step before, the first to
/// `table`.
pub fn not_held(table: &str, path: &[(&str, &str)]) -> String {
    let mut from = Vec::new();
    let mut first_link = String::new();
    for (i, (holder, column)) in path.iter().enumerate() {
        let alias = ident(&format!("held{}", i + 1));
        let column = ident(column);
        if i == 0 {
            from.push(format!("{} AS {alias}", ident(holder)));
            first_link = format!("{alias}.{column} = {}.{}", ident(table), ident("id"));
        } else {
            from.push(format!(
                "JOIN {} AS {alias} ON {alias}.{column} = {}.{}",
                ident(holder),
                ident(&format!("held{i}")),
                ident("id")
            ));
        }
    }
    format!(
        "NOT EXISTS (\n      SELECT 1\n      FROM {}\n      WHERE {first_link}\n    )",
        from.join("\n      ")
    )
}

/// A cascading reference a purge follows: the entity it leaves from and
/// the one it reaches, by their numbers among those reached, and the
/// reaching table and its column naming the record it leaves from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cascade<'a> {
    pub from: usize,
    pub to: usize,
    pub table: &'a str,
    pub column: &'a str,
}

/// A restricting reference that holds a record of the entity numbered
/// `entity` among those reached: the holding table and its column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold<'a> {
    pub entity: usize,
    pub table: &'a str,
    pub column: &'a str,
}

/// `NOT EXISTS` a record a restricting reference holds among those
/// deleting a row of `table` (entity 0) would cascade to, however deep and
/// wherever the cascades lead back: a recursive query walks `cascades`
/// from the row, each record once, so a loop in the data ends too, then
/// asks whether any of `holds` holds one. `TRUE` when nothing can.
pub fn not_held_anywhere(table: &str, cascades: &[Cascade<'_>], holds: &[Hold<'_>]) -> String {
    if holds.is_empty() {
        return "TRUE".to_string();
    }
    let edges: Vec<String> = cascades
        .iter()
        .enumerate()
        .map(|(i, cascade)| {
            let alias = ident(&format!("edge{}", i + 1));
            format!(
                "SELECT {} AS \"parent\", {alias}.{} AS \"parent_id\", {} AS \"entity\", {alias}.\"id\" AS \"id\" FROM {} AS {alias}",
                cascade.from,
                ident(cascade.column),
                cascade.to,
                ident(cascade.table)
            )
        })
        .collect();
    let held: Vec<String> = holds
        .iter()
        .enumerate()
        .map(|(i, hold)| {
            let alias = ident(&format!("held{}", i + 1));
            format!(
                "(\"reach\".\"entity\" = {} AND EXISTS (SELECT 1 FROM {} AS {alias} WHERE {alias}.{} = \"reach\".\"id\"))",
                hold.entity,
                ident(hold.table),
                ident(hold.column)
            )
        })
        .collect();
    format!(
        "NOT EXISTS (\n      WITH RECURSIVE \"reach\" (\"entity\", \"id\") AS (\n        SELECT 0, {}.\"id\"\n        UNION\n        SELECT \"edge\".\"entity\", \"edge\".\"id\"\n        FROM \"reach\"\n        JOIN (\n          {}\n        ) AS \"edge\" ON \"edge\".\"parent\" = \"reach\".\"entity\" AND \"edge\".\"parent_id\" = \"reach\".\"id\"\n      )\n      SELECT 1\n      FROM \"reach\"\n      WHERE {}\n    )",
        ident(table),
        edges.join("\n          UNION ALL\n          "),
        held.join("\n        OR "),
    )
}

/// A reference a person's erasure follows (area 15, "Erasure"; chunk P3):
/// from the records of the entity numbered `from` among those it deletes
/// to the records of the entity numbered `to` that refer to one through
/// `table`'s `column`, which it deletes too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Followed<'a> {
    pub from: usize,
    pub to: usize,
    pub table: &'a str,
    pub column: &'a str,
}

/// A table whose records a person's erasure keeps while they refer to
/// one it deletes, and what it clears on them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keeps<'a> {
    pub table: &'a str,
    /// Its entity's number among those erasure deletes records of, when it
    /// is one: those records are deleted, not kept.
    pub deleted: Option<usize>,
    /// Each reference column it clears where it refers to a record of the
    /// entity numbered beside it, and whether that anonymises the record.
    pub references: Vec<(&'a str, usize, bool)>,
    /// The columns of the marked fields it clears on a record an
    /// anonymising reference keeps.
    pub clears: Vec<String>,
    /// Each column set on every record it changes, to the SQL beside it:
    /// a `Generated.on_change` field, to the operation's time.
    pub set: Vec<(String, String)>,
    /// When a record may belong to another person too, its own references
    /// to a person: its marked fields are cleared only on a record none of
    /// these holds one the erasure keeps (chunks P4 and P4b).
    pub others: Vec<Other<'a>>,
    /// For an audited entity, what it rewrites in the history of each
    /// record it keeps (chunk B16).
    pub history: Option<KeptHistory>,
}

/// One of a kept record's own references to a person (area 15, "Records
/// that belong to several people"): its column, and, when the erasure
/// deletes records of that person's entity, the entity's number among
/// them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Other<'a> {
    pub column: &'a str,
    pub erased: Option<usize>,
}

/// A person entity whose records a person's erasure keeps field by field
/// rather than deleting (area 15, "The person's own record"; chunk P4b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own<'a> {
    /// Its number among those erasure deletes records of.
    pub entity: usize,
    /// The columns of the marked fields it clears.
    pub clears: Vec<String>,
    /// Each reference it clears where it refers to a record of the entity
    /// numbered beside it, as it does on a record it keeps of anyone else,
    /// since the record stays and what it refers to may not.
    pub references: Vec<(&'a str, usize)>,
    /// The operation's time, as SQL: when they were erased, the first time.
    pub now: String,
    /// Each column set on the record, to the SQL beside it: a
    /// `Generated.on_change` field, to the operation's time.
    pub set: Vec<(String, String)>,
    /// For an audited entity, what it rewrites in the history of each
    /// record it keeps (chunk B16): every marked field it clears is erased.
    pub history: Option<KeptHistory>,
}

/// The condition, on a record of `table`, that none of `others` holds a
/// person the erasure keeps.
fn no_other_person(table: &str, others: &[Other<'_>]) -> String {
    others
        .iter()
        .map(|other| {
            let at = format!("{}.{}", ident(table), ident(other.column));
            match other.erased {
                Some(entity) => format!("({at} IS NULL OR {at} IN ({}))", erased(entity)),
                None => format!("{at} IS NULL"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n    AND ")
}

/// The condition that hides a person's record erasure kept (area 15, "The
/// person's own record"; chunk P4b), as a lifecycle hides one.
pub fn not_erased() -> String {
    format!("{} IS NULL", ident(jadpo_std::ERASED_AT))
}

/// The record an audited write starts from (area 16, "Audit trail"; chunk
/// B11): every column of `table`'s row whose `id` is `$1`, locked as the
/// write will lock it, `FOR UPDATE` before a delete and `FOR NO KEY
/// UPDATE` before an update, so no other change comes between.
pub fn audit_before(columns: &[String], table: &str, deleting: bool) -> String {
    format!(
        "SELECT {}\nFROM {}\nWHERE {} = $1\nFOR {}UPDATE",
        idents(columns),
        ident(table),
        ident("id"),
        if deleting { "" } else { "NO KEY " }
    )
}

/// Whether a caller may read an audited record's history: one row when
/// `table` holds the record its conditions find and the caller may read
/// it, with whether they may read each field `grants` gives a condition
/// for, in order.
pub fn history_access(table: &str, grants: &[String]) -> String {
    let mut columns = vec!["TRUE".to_string()];
    columns.extend(
        grants
            .iter()
            .map(|grant| format!("{} IS TRUE", parenthesised(grant))),
    );
    format!("SELECT {}\nFROM {}", columns.join(", "), ident(table))
}

/// One batch of an audit retention (area 16; chunk B11): the entries of
/// the entity whose born name is `entity`, a parameter, written before
/// `cutoff`, oldest first, at most `batch` of them, each returning its
/// `seq`.
pub fn audit_purge(entity: &str, cutoff: &str, batch: u32) -> String {
    let key = idents(&["entity", "record_id", "seq"]);
    let table = ident("jadpo_audit");
    let due = format!(
        "  SELECT {key}\n  FROM {table}\n  WHERE {} = {entity} AND {} < {cutoff}\n  ORDER BY {}, {}, {}\n  LIMIT {batch}\n  FOR UPDATE SKIP LOCKED",
        ident("entity"),
        ident("at"),
        ident("at"),
        ident("record_id"),
        ident("seq"),
    );
    picked_once(
        &due,
        &format!("DELETE FROM {table}\nWHERE ({key}) IN ("),
        &key,
        &ident("seq"),
    )
}

/// Which records of an audited entity a delete's cascade reaches (area
/// 16, "Changes a delete's cascade makes"; chunk B16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CascadeRead<'a> {
    /// Those of the entity numbered `entity` among those reached that the
    /// cascade deletes; of the deleted record's own entity, 0, every one
    /// but the record itself.
    Deleted { entity: usize },
    /// Those one of whose `references`, each a column and the number of
    /// the entity it refers to, refers to a record the cascade deletes,
    /// which it keeps with that reference cleared, leaving out those it
    /// deletes when their entity is numbered `entity` among those reached.
    Cleared {
        references: &'a [(String, usize)],
        entity: Option<usize>,
    },
}

/// `columns` of the records of `table` a delete of the record whose `id`
/// is `$1` reaches as `read` says, through `cascades`, each numbered as a
/// purge numbers them, however deep they go (a recursive walk, each record
/// once): read before the delete runs, locked as it will change them, `FOR
/// UPDATE` where it deletes them and `FOR NO KEY UPDATE` where it clears a
/// reference.
pub fn cascade_reach<S: AsRef<str>>(
    table: &str,
    columns: &[S],
    cascades: &[Cascade<'_>],
    read: CascadeRead<'_>,
) -> String {
    let reached = |entity: usize| {
        format!(
            "SELECT {} FROM {} WHERE {} = {entity}",
            ident("id"),
            ident("reached"),
            ident("entity")
        )
    };
    let (condition, lock) = match read {
        CascadeRead::Deleted { entity } => {
            let mut condition = format!("{} IN ({})", ident("id"), reached(entity));
            if entity == 0 {
                condition.push_str(&format!(" AND {} <> $1::uuid", ident("id")));
            }
            (condition, "")
        }
        CascadeRead::Cleared { references, entity } => {
            let any: Vec<String> = references
                .iter()
                .map(|(column, target)| format!("{} IN ({})", ident(column), reached(*target)))
                .collect();
            let mut condition = match any.as_slice() {
                [one] => one.clone(),
                _ => format!("({})", any.join(" OR ")),
            };
            if let Some(entity) = entity {
                condition.push_str(&format!(
                    " AND {} NOT IN ({})",
                    ident("id"),
                    reached(entity)
                ));
            }
            (condition, "NO KEY ")
        }
    };
    let walk = if cascades.is_empty() {
        format!(
            "{} ({}, {}) AS (\n  SELECT 0, $1::uuid\n)",
            ident("reached"),
            ident("entity"),
            ident("id")
        )
    } else {
        let edges: Vec<String> = cascades
            .iter()
            .enumerate()
            .map(|(i, cascade)| {
                let alias = ident(&format!("edge{}", i + 1));
                format!(
                    "SELECT {} AS \"parent\", {alias}.{} AS \"parent_id\", {} AS \"entity\", {alias}.\"id\" AS \"id\" FROM {} AS {alias}",
                    cascade.from,
                    ident(cascade.column),
                    cascade.to,
                    ident(cascade.table)
                )
            })
            .collect();
        format!(
            "{} ({}, {}) AS (\n  SELECT 0, $1::uuid\n  UNION\n  SELECT \"edge\".\"entity\", \"edge\".\"id\"\n  FROM \"reached\"\n  JOIN (\n    {}\n  ) AS \"edge\" ON \"edge\".\"parent\" = \"reached\".\"entity\" AND \"edge\".\"parent_id\" = \"reached\".\"id\"\n)",
            ident("reached"),
            ident("entity"),
            ident("id"),
            edges.join("\n    UNION ALL\n    ")
        )
    };
    format!(
        "WITH RECURSIVE {walk}\nSELECT {}\nFROM {}\nWHERE {condition}\nORDER BY {}\nFOR {lock}UPDATE",
        idents(columns),
        ident(table),
        ident("id"),
    )
}

/// `changes`, a `jsonb` array of an entry's changed fields, with each
/// change `when` holds for (a condition on the change, `"c"`) rewritten as
/// `rewrite` (an expression of it), in order.
fn rewritten_changes(changes: &str, cases: &[(String, String)]) -> String {
    let mut case = String::from("CASE");
    for (when, rewrite) in cases {
        case.push_str(&format!("\n      WHEN {when} THEN {rewrite}"));
    }
    case.push_str("\n      ELSE \"c\"\n    END");
    format!(
        "(\n    SELECT COALESCE(jsonb_agg(\n    {case}\n    ORDER BY \"n\"), '[]'::jsonb)\n    FROM jsonb_array_elements({changes}) WITH ORDINALITY AS \"e\"(\"c\", \"n\")\n  )"
    )
}

/// A change of the field called `field`.
fn change_of(field: &str) -> String {
    format!("\"c\"->>'field' = {}", crate::text_literal(field))
}

/// A field's change blanked: its name alone, so its value before and after
/// read as `none` and nothing counts its copy's time again.
const BLANKED: &str = "jsonb_build_object('field', \"c\"->'field')";

/// `json ->> since`, the time at `since` (a parameter naming a field) in
/// the JSON object `json`, before `cutoff`: a value that doesn't read as a
/// time is never before it, so its row stays as it is.
fn json_time_before(json: &str, since: &str, cutoff: &str) -> String {
    format!(
        "(CASE WHEN pg_input_is_valid({json} ->> {since}::text, 'timestamptz') THEN ({json} ->> {since}::text)::timestamptz END) < {cutoff}"
    )
}

/// One batch of an event's or an email's field retention in the outbox
/// `outbox` (area 15, "On an event's or an email's field"; chunk P13):
/// each row of the event `event`, a parameter, whose payload holds a
/// value at `field` and whose `since` reads as a time before `cutoff`, at
/// most `batch` of them, oldest first, with the value replaced by JSON
/// `null`, each returning its `id`.
pub fn outbox_field_expiry(
    outbox: &str,
    event: &str,
    field: &str,
    since: &str,
    cutoff: &str,
    batch: u32,
) -> String {
    let payload = ident("payload");
    let (table, id) = (ident(outbox), ident("id"));
    let due = format!(
        "  SELECT {id}\n  FROM {table}\n  WHERE {event_column} = {event} AND jsonb_typeof({payload} -> {field}::text) <> 'null' AND {due}\n  ORDER BY {emitted}, {id}\n  LIMIT {batch}\n  FOR UPDATE SKIP LOCKED",
        event_column = ident("event"),
        emitted = ident("emitted_at"),
        due = json_time_before(&payload, since, cutoff),
    );
    picked_once(
        &due,
        &format!(
            "UPDATE {table}\nSET {payload} = jsonb_set({payload}, ARRAY[{field}::text], 'null'::jsonb)\nWHERE {id} IN ("
        ),
        &id,
        &id,
    )
}

/// `outbox_field_expiry` over the parked queue messages `parked`: each
/// parked as the event `event` whose body reads as a JSON object holding
/// a value at `field`, with the value replaced by JSON `null` in its
/// body's text; a body that isn't JSON stays as it is.
pub fn parked_field_expiry(
    parked: &str,
    event: &str,
    field: &str,
    since: &str,
    cutoff: &str,
    batch: u32,
) -> String {
    let body = ident("body");
    let json = format!("{}.{}", ident("b"), ident("j"));
    let id = format!("{}.{}", ident("m"), ident("id"));
    let (table, plain_id) = (ident(parked), ident("id"));
    let due = format!(
        "  SELECT {id}\n  FROM {table} AS {m}\n  CROSS JOIN LATERAL (SELECT CASE WHEN pg_input_is_valid({m}.{body}, 'jsonb') THEN {m}.{body}::jsonb END AS {j}) AS {b}\n  WHERE {m}.{event_column} = {event} AND jsonb_typeof({json}) = 'object' AND jsonb_typeof({json} -> {field}::text) <> 'null' AND {due}\n  ORDER BY {m}.{parked_at}, {id}\n  LIMIT {batch}\n  FOR UPDATE OF {m} SKIP LOCKED",
        m = ident("m"),
        b = ident("b"),
        j = ident("j"),
        event_column = ident("event"),
        parked_at = ident("parked_at"),
        due = json_time_before(&json, since, cutoff),
    );
    picked_once(
        &due,
        &format!(
            "UPDATE {table}\nSET {body} = jsonb_set({body}::jsonb, ARRAY[{field}::text], 'null'::jsonb)::text\nWHERE {plain_id} IN ("
        ),
        &plain_id,
        &plain_id,
    )
}

/// One batch of a field's retention in an audited entity's history (area
/// 16, "A field with its own retention"; chunk B16): each entry of the
/// entity whose born name is `entity`, a parameter, holding a copy of
/// `field` kept since before `cutoff`, at most `batch` of them, oldest
/// first, with each such copy blanked, each returning its `seq`.
pub fn audit_field_expiry(entity: &str, field: &str, cutoff: &str, batch: u32) -> String {
    let key = idents(&["entity", "record_id", "seq"]);
    let due = format!(
        "{} AND (\"c\"->>'since')::timestamptz < {cutoff}",
        change_of(field)
    );
    let table = ident("jadpo_audit");
    let entries = format!(
        "  SELECT {key}\n  FROM {table}\n  WHERE {} = {entity} AND EXISTS (\n    SELECT 1 FROM jsonb_array_elements({}) AS \"e\"(\"c\") WHERE {due}\n  )\n  ORDER BY {}, {}, {}\n  LIMIT {batch}\n  FOR UPDATE SKIP LOCKED",
        ident("entity"),
        ident("changes"),
        ident("at"),
        ident("record_id"),
        ident("seq"),
    );
    picked_once(
        &entries,
        &format!(
            "UPDATE {table}\nSET {} = {}\nWHERE ({key}) IN (",
            ident("changes"),
            rewritten_changes(&ident("changes"), &[(due.clone(), BLANKED.to_string())]),
        ),
        &key,
        &ident("seq"),
    )
}

/// `clear`, a field retention's batch returning the `id`s of the records
/// it cleared the field on, with every copy of `field` the entries of
/// those records hold blanked in the same statement (chunk B16): the
/// history of the entity whose born name is `entity`, a parameter.
pub fn with_history_copies_blanked(clear: &str, entity: &str, field: &str) -> String {
    format!(
        "WITH {} AS (\n{}\n), {} AS (\n  UPDATE {}\n  SET {} = {}\n  WHERE {} = {entity} AND {} IN (SELECT {} FROM {}) AND {} @> jsonb_build_array(jsonb_build_object('field', {}::text))\n)\nSELECT {} FROM {}",
        ident("cleared"),
        indented(clear, "  "),
        ident("copies"),
        ident("jadpo_audit"),
        ident("changes"),
        rewritten_changes(
            &ident("changes"),
            &[(change_of(field), BLANKED.to_string())]
        ),
        ident("entity"),
        ident("record_id"),
        ident("id"),
        ident("cleared"),
        ident("changes"),
        crate::text_literal(field),
        ident("id"),
        ident("cleared"),
    )
}

/// What an erasure rewrites in the history of each audited record it keeps
/// (area 16, "Erasure and the records it keeps"; chunk B16): every value of
/// a reference that names a record it deletes, and every value of the
/// marked fields it clears, become [`jadpo_std::audit::ERASED`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptHistory {
    /// The entity's born name, as a parameter.
    pub born: String,
    /// Each reference field, by name, with the number of the entity whose
    /// erased records' `id`s its values are erased where they name.
    pub references: Vec<(String, usize)>,
    /// The marked fields it clears, by name.
    pub clears: Vec<String>,
}

/// The common table expression called `name` rewriting the entries of the
/// records `kept` finds (a query giving each one's `"id"` and whether its
/// marked fields are cleared, `"cleared"`) as `history` says.
fn kept_history(name: &str, history: &KeptHistory, kept: &str) -> String {
    let erased_text = crate::text_literal(jadpo_std::audit::ERASED);
    let naming = |side: &str, entity: usize| {
        format!(
            "CASE WHEN \"c\"->>'{side}' IN (SELECT {}::text FROM {} WHERE {} = {entity}) THEN to_jsonb({erased_text}::text) ELSE \"c\"->'{side}' END",
            ident("id"),
            ident("erased"),
            ident("entity")
        )
    };
    let any = |side: &str| {
        format!(
            "CASE WHEN jsonb_typeof(\"c\"->'{side}') = 'string' THEN to_jsonb({erased_text}::text) ELSE \"c\"->'{side}' END"
        )
    };
    let mut cases = Vec::new();
    for (field, entity) in &history.references {
        cases.push((
            change_of(field),
            format!(
                "\"c\" || jsonb_build_object('before', {}, 'after', {})",
                naming("before", *entity),
                naming("after", *entity)
            ),
        ));
    }
    if !history.clears.is_empty() {
        let names: Vec<String> = history
            .clears
            .iter()
            .map(|field| crate::text_literal(field))
            .collect();
        cases.push((
            format!(
                "{}.{} AND \"c\"->>'field' IN ({})",
                ident("kept"),
                ident("cleared"),
                names.join(", ")
            ),
            format!(
                "\"c\" || jsonb_build_object('before', {}, 'after', {})",
                any("before"),
                any("after")
            ),
        ));
    }
    format!(
        "{} AS (\n  UPDATE {} AS {}\n  SET {} = {}\n  FROM (\n{}\n  ) AS {}\n  WHERE {}.{} = {} AND {}.{} = {}.{}\n)",
        ident(name),
        ident("jadpo_audit"),
        ident("entry"),
        ident("changes"),
        rewritten_changes(&format!("{}.{}", ident("entry"), ident("changes")), &cases),
        indented(kept, "    "),
        ident("kept"),
        ident("entry"),
        ident("entity"),
        history.born,
        ident("entry"),
        ident("record_id"),
        ident("kept"),
        ident("id"),
    )
}

/// The `id`s of the records of the entity numbered `entity` that a
/// person's erasure deletes, or an export reaches.
pub fn erased(entity: usize) -> String {
    format!(
        "SELECT {} FROM {} WHERE {} = {entity}",
        ident("id"),
        ident("erased"),
        ident("entity")
    )
}

/// Who an erasure starts from (chunk P4c).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EraseRoot<'a> {
    /// The person's record, in `tables[0]` meeting these conditions (the
    /// `id` and the policy that lets the caller delete it, hidden or not):
    /// the erasure in their own store.
    Found(&'a [String]),
    /// A person whose table is in another store, whose `id` is this
    /// parameter: the erasure in a store whose records refer to them.
    /// `tables[0]` names nothing.
    Given(&'a str),
}

/// The common table expression `"erased"`, `("entity", "id")`: the person
/// `root` names and every record `follows` leads to from one already found,
/// each tagged with its entity's number in `tables`, each once. What an
/// erasure deletes, and what an export of the same person reads.
fn walk(root: EraseRoot<'_>, tables: &[&str], follows: &[Followed<'_>]) -> String {
    let base = match root {
        EraseRoot::Found(person) => {
            let mut base = format!(
                "  SELECT 0, {}.{}\n  FROM {}",
                ident(tables[0]),
                ident("id"),
                ident(tables[0])
            );
            where_clause(&mut base, person, "  ");
            base
        }
        EraseRoot::Given(id) => format!("  SELECT 0, {id}::uuid"),
    };
    let found = if follows.is_empty() {
        base
    } else {
        let edges: Vec<String> = follows
            .iter()
            .enumerate()
            .map(|(i, follow)| {
                let alias = ident(&format!("edge{}", i + 1));
                format!(
                    "SELECT {} AS \"parent\", {alias}.{} AS \"parent_id\", {} AS \"entity\", {alias}.\"id\" AS \"id\" FROM {} AS {alias}",
                    follow.from,
                    ident(follow.column),
                    follow.to,
                    ident(follow.table)
                )
            })
            .collect();
        format!(
            "{base}\n  UNION\n  SELECT \"edge\".\"entity\", \"edge\".\"id\"\n  FROM \"erased\"\n  JOIN (\n    {}\n  ) AS \"edge\" ON \"edge\".\"parent\" = \"erased\".\"entity\" AND \"edge\".\"parent_id\" = \"erased\".\"id\"",
            edges.join("\n    UNION ALL\n    ")
        )
    };
    format!(
        "{} ({}, {}) AS (\n{found}\n)",
        ident("erased"),
        ident("entity"),
        ident("id")
    )
}

/// `columns` of the records of `table` a person's export holds: those
/// `conditions` pick among [`erased`]'s `"entity"`-numbered `"id"`s, the
/// walk from `root` over `follows` being the one erasure takes, every
/// record of theirs, hidden or not (area 15, "Export").
pub fn export_records<S: AsRef<str>>(
    root: EraseRoot<'_>,
    tables: &[&str],
    follows: &[Followed<'_>],
    columns: &[S],
    table: &str,
    conditions: &[String],
) -> String {
    let mut sql = format!(
        "WITH RECURSIVE {}\nSELECT {}\nFROM {}",
        walk(root, tables, follows),
        idents(columns),
        ident(table)
    );
    where_clause(&mut sql, conditions, "");
    sql.push_str(&format!("\nORDER BY {}", ident("id")));
    sql
}

/// `column` is among the `id`s the walk found of the entity numbered
/// `entity`.
pub fn found_in(column: &str, entity: usize) -> String {
    format!("{} IN ({})", ident(column), erased(entity))
}

/// One condition out of `found`: any of them, and with `unerased` that the
/// record hasn't been erased and kept, a person's whose time is noted in
/// that column.
pub fn export_pick(found: &[String], unerased: Option<&str>) -> String {
    let any = if let [one] = found {
        one.clone()
    } else {
        format!("({})", found.join(" OR "))
    };
    match unerased {
        Some(column) => format!("{any}\n  AND {} IS NULL", ident(column)),
        None => any,
    }
}

/// `column` holds nothing: a person who hasn't been erased and kept.
pub fn is_null(column: &str) -> String {
    format!("{} IS NULL", ident(column))
}

/// What [`erase`] writes.
#[derive(Clone, Copy, Debug)]
pub struct Erase<'a> {
    pub root: EraseRoot<'a>,
    pub tables: &'a [&'a str],
    pub follows: &'a [Followed<'a>],
    pub keeps: &'a [Keeps<'a>],
    pub signed_in: &'a [(usize, &'a str, &'a str)],
    pub audited: &'a [(usize, String)],
    pub own: &'a [Own<'a>],
    /// The numbers in `tables` of the entities that are people, whose
    /// records it returns.
    pub people: &'a [usize],
    /// For each of `people` with keys at providers: its number and, for
    /// each connection that names one on it, the connection's name and the
    /// column holding the key (area 15, "Erasure at providers").
    pub keys: &'a [(usize, Vec<(&'a str, &'a str)>)],
    /// The parameter holding the operation's time, when the feature flags'
    /// two tables are in this store: each person it erases leaves them
    /// (area 16, "The log").
    pub flags: Option<&'a str>,
    /// Whether the store holds the Matter command log, where the person's
    /// id becomes [`jadpo_std::audit::ERASED`] in the entries they made
    /// (area 11, "Every command is kept"; chunk MT5).
    pub commanded: bool,
    /// The records it deletes that own OAuth grants (area 11, "OAuth
    /// grants"; chunk K12), whose grants go with them.
    pub grants: &'a [Granted<'a>],
}

/// The records of the entity numbered `entity` own grants through
/// `connections` (chunk K12): an erasure deletes them, and moves those of
/// `revocable`, whose provider takes a revocation, to
/// `jadpo_grant_revocations` at `now`, their tokens as they were sealed, for
/// the runtime to revoke once it commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Granted<'a> {
    pub entity: usize,
    pub connections: &'a [String],
    pub revocable: &'a [String],
    pub now: &'a str,
}

/// The parts of a statement that end the OAuth grants of the records
/// `whose` selects, the `i`th such: each grant of `granted`'s connections
/// deleted, and those of its revocable ones moved, as they were sealed, to
/// `jadpo_grant_revocations` from `now` (chunks K12 and K12c).
fn grants_ended(i: usize, granted: &Granted<'_>, whose: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let ended = format!("grants_ended{}", i + 1);
    parts.push(format!(
        "{} AS (\n  DELETE FROM {}\n  WHERE {} IN ({}) AND {} IN ({})\n  RETURNING {}, {}, {}, {}, {}\n)",
        ident(&ended),
        ident(jadpo_std::system::GRANTS.table),
        ident("owner"),
        whose,
        ident("connection"),
        text_list(granted.connections),
        ident("id"),
        ident("connection"),
        ident("owner"),
        ident("access_token"),
        ident("refresh_token"),
    ));
    if !granted.revocable.is_empty() {
        let now = granted.now;
        parts.push(format!(
            "{} AS (\n  INSERT INTO {} ({}, {}, {}, {}, {}, {}, {}, {})\n  SELECT {}, {}, {}, {}, {}, {now}, 0, {now} FROM {}\n  WHERE {} IN ({})\n)",
            ident(&format!("grants_revoking{}", i + 1)),
            ident(jadpo_std::system::GRANT_REVOCATIONS.table),
            ident("id"),
            ident("connection"),
            ident("owner"),
            ident("access_token"),
            ident("refresh_token"),
            ident("since"),
            ident("attempts"),
            ident("next_at"),
            ident("id"),
            ident("connection"),
            ident("owner"),
            ident("access_token"),
            ident("refresh_token"),
            ident(&ended),
            ident("connection"),
            text_list(granted.revocable),
        ));
    }
    parts
}

/// `values` as a list of SQL text literals, each escaped: `'a', 'b'`.
fn text_list(values: &[String]) -> String {
    values
        .iter()
        .map(|value| format!("'{}'", value.replace('\'', "''")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One person's erasure in one store (area 15, "Erasure"; chunks P3 and
/// P4c), as one statement, so it is all or nothing. A recursive query finds
/// the person (see [`EraseRoot`]) and every record each of `follows` leads
/// to from one already found, tagging each with its entity's number in
/// `tables`, each record once, so a loop in the data ends too. Then each of
/// `keeps` clears its references to them, and its marked fields where an
/// anonymising reference matched and, for a record that may belong to
/// someone else too, none of its own references holds a person the erasure
/// keeps (`"last"`); every record found is deleted, whether a lifecycle
/// hides it or not, or, of an entity `own` names, kept with its marked
/// fields cleared and the time noted; and each of `signed_in`, a table and
/// the column holding the `id` of a record of the entity numbered beside
/// it, loses its rows for the records found. Every part sees the same
/// snapshot, and the foreign keys are checked once at its end, when nothing
/// refers to a deleted record. It returns a row for each person it erased
/// here, whose first column is their entity's number and whose second is
/// their `id`; none when the person isn't there or policy refuses the
/// caller, or, in another store, when no other person was reached. With
/// `keys`, a third column is their keys at providers, the JSON object of
/// the ones they have, read as their record was before it changed.
pub fn erase(erasure: Erase<'_>) -> String {
    let Erase {
        root,
        tables,
        follows,
        keeps,
        signed_in,
        audited,
        own,
        people,
        keys,
        flags,
        commanded,
        grants,
    } = erasure;
    let mut parts = vec![walk(root, tables, follows)];
    for (i, keep) in keeps.iter().enumerate() {
        let matched =
            |column: &str, entity: usize| format!("{} IN ({})", ident(column), erased(entity));
        let one = keep.references.len() == 1;
        let mut set: Vec<String> = keep
            .references
            .iter()
            .map(|(column, entity, _)| {
                if one {
                    format!("{} = NULL", ident(column))
                } else {
                    set_when(column, &matched(column, *entity), "NULL")
                }
            })
            .collect();
        let anonymising: Vec<String> = keep
            .references
            .iter()
            .filter(|(_, _, anonymises)| *anonymises)
            .map(|(column, entity, _)| matched(column, *entity))
            .collect();
        let every = anonymising.len() == keep.references.len();
        // A record that may belong to someone else too: the records
        // whose marked fields go, those whose last person this is.
        let last = match keep.others.as_slice() {
            others if !others.is_empty() && !keep.clears.is_empty() => {
                let name = format!("last{}", i + 1);
                let mut found = format!(
                    "  SELECT {}.{}\n  FROM {}",
                    ident(keep.table),
                    ident("id"),
                    ident(keep.table)
                );
                let anonymised = if anonymising.len() == 1 {
                    anonymising.join("")
                } else {
                    format!("({})", anonymising.join(" OR "))
                };
                where_clause(
                    &mut found,
                    &[anonymised, no_other_person(keep.table, others)],
                    "  ",
                );
                parts.push(format!(
                    "{} ({}) AS (\n{found}\n)",
                    ident(&name),
                    ident("id")
                ));
                Some(format!(
                    "{} IN (SELECT {} FROM {})",
                    ident("id"),
                    ident("id"),
                    ident(&name)
                ))
            }
            _ => None,
        };
        for column in &keep.clears {
            match &last {
                Some(last) => set.push(set_when(column, last, "NULL")),
                None if every => set.push(format!("{} = NULL", ident(column))),
                None => set.push(set_when(column, &anonymising.join(" OR "), "NULL")),
            }
        }
        // Whether a record it keeps has its marked fields cleared, as the
        // history's rewrite asks it.
        let cleared_when = match &last {
            _ if keep.clears.is_empty() => "FALSE".to_string(),
            Some(last) => last.clone(),
            None if every => "TRUE".to_string(),
            None => format!("({})", anonymising.join(" OR ")),
        };
        set.extend(
            keep.set
                .iter()
                .map(|(column, value)| format!("{} = {value}", ident(column))),
        );
        let any: Vec<String> = keep
            .references
            .iter()
            .map(|(column, entity, _)| matched(column, *entity))
            .collect();
        let mut condition = if one {
            any.join("")
        } else {
            format!("({})", any.join(" OR "))
        };
        if let Some(entity) = keep.deleted {
            condition.push_str(&format!(
                "\n    AND {} NOT IN ({})",
                ident("id"),
                erased(entity)
            ));
        }
        // The history of each record it keeps, read from the same
        // snapshot as the change.
        if let Some(history) = &keep.history {
            let kept = format!(
                "SELECT {}, {cleared_when} AS {}\nFROM {}\nWHERE {condition}",
                ident("id"),
                ident("cleared"),
                ident(keep.table)
            );
            parts.push(kept_history(
                &format!("kept_history{}", i + 1),
                history,
                &kept,
            ));
        }
        parts.push(format!(
            "{} AS (\n  UPDATE {}\n  SET {}\n  WHERE {condition}\n)",
            ident(&format!("kept{}", i + 1)),
            ident(keep.table),
            set.join(",\n    ")
        ));
    }
    // A person's own record kept field by field keeps its history, every
    // marked field it clears erased in it.
    for own in own {
        if let Some(history) = &own.history {
            let kept = format!(
                "SELECT {}, TRUE AS {}\nFROM {}\nWHERE {} IN ({})",
                ident("id"),
                ident("cleared"),
                ident(tables[own.entity]),
                ident("id"),
                erased(own.entity)
            );
            parts.push(kept_history(
                &format!("own_history{}", own.entity),
                history,
                &kept,
            ));
        }
    }
    for (i, (entity, table, column)) in signed_in.iter().enumerate() {
        parts.push(format!(
            "{} AS (\n  DELETE FROM {}\n  WHERE {} IN ({})\n)",
            ident(&format!("signed_out{}", i + 1)),
            ident(table),
            ident(column),
            erased(*entity)
        ));
    }
    if commanded {
        parts.push(format!(
            "{} AS (\n  UPDATE {}\n  SET {} = {}\n  WHERE {} IN (SELECT 'user ' || {}::text FROM {} WHERE {} = 0)\n)",
            ident("commanded"),
            ident(jadpo_std::system::MATTER_LOG.table),
            ident("principal"),
            crate::text_literal(jadpo_std::audit::ERASED),
            ident("principal"),
            ident("id"),
            ident("erased"),
            ident("entity"),
        ));
    }
    // Each record's OAuth grants go with it, those a provider revokes
    // kept to be revoked once it commits (area 15, "What erasure reaches";
    // chunk K12).
    for (i, granted) in grants.iter().enumerate() {
        parts.extend(grants_ended(i, granted, &erased(granted.entity)));
    }
    // An audited record's history goes with it (area 16, "Audit trail";
    // chunk B11): each of `audited`, the number of an entity and its born
    // name as a parameter.
    for (i, (entity, born)) in audited.iter().enumerate() {
        parts.push(format!(
            "{} AS (\n  DELETE FROM {}\n  WHERE {} = {born} AND {} IN ({})\n)",
            ident(&format!("history{}", i + 1)),
            ident("jadpo_audit"),
            ident("entity"),
            ident("record_id"),
            erased(*entity)
        ));
    }
    if let Some(now) = flags {
        parts.extend(out_of_the_flags(people, now));
    }
    // Every record found goes, or stays with its marked fields cleared,
    // the person's own last, and those of a person say so.
    let kept = |entity: usize| own.iter().find(|own| own.entity == entity);
    let part = |entity: usize| {
        ident(&format!(
            "{}{entity}",
            if kept(entity).is_some() {
                "own"
            } else {
                "deleted"
            }
        ))
    };
    let end = |entity: usize, table: &str| {
        let returning = if people.contains(&entity) {
            format!("\n  RETURNING {}", ident("id"))
        } else {
            String::new()
        };
        match kept(entity) {
            Some(own) => {
                let mut set: Vec<String> = own
                    .clears
                    .iter()
                    .map(|column| format!("{} = NULL", ident(column)))
                    .collect();
                set.extend(own.references.iter().map(|(column, entity)| {
                    let matched = format!("{} IN ({})", ident(column), erased(*entity));
                    set_when(column, &matched, "NULL")
                }));
                let at = ident(jadpo_std::ERASED_AT);
                set.push(format!("{at} = COALESCE({at}, {})", own.now));
                set.extend(
                    own.set
                        .iter()
                        .map(|(column, value)| format!("{} = {value}", ident(column))),
                );
                format!(
                    "{} AS (\n  UPDATE {}\n  SET {}\n  WHERE {} IN ({}){returning}\n)",
                    part(entity),
                    ident(table),
                    set.join(",\n    "),
                    ident("id"),
                    erased(entity)
                )
            }
            None => format!(
                "{} AS (\n  DELETE FROM {}\n  WHERE {} IN ({}){returning}\n)",
                part(entity),
                ident(table),
                ident("id"),
                erased(entity)
            ),
        }
    };
    for (entity, table) in tables.iter().enumerate().skip(1) {
        parts.push(end(entity, table));
    }
    if matches!(root, EraseRoot::Found(_)) {
        parts.push(end(0, tables[0]));
    }
    let rows: Vec<String> = people
        .iter()
        .map(|entity| {
            let from = part(*entity);
            let column = if keys.is_empty() {
                String::new()
            } else {
                match keys.iter().find(|(at, _)| at == entity) {
                    Some((_, held)) => {
                        // Every part of the statement sees the same
                        // snapshot, so this reads the record as it was.
                        let pairs: Vec<String> = held
                            .iter()
                            .map(|(connection, column)| {
                                format!(
                                    "'{}', {}.{}",
                                    connection.replace('\'', "''"),
                                    ident("key"),
                                    ident(column)
                                )
                            })
                            .collect();
                        format!(
                            ", (SELECT jsonb_strip_nulls(jsonb_build_object({}))::text FROM {} AS {} WHERE {}.{} = {from}.{})",
                            pairs.join(", "),
                            ident(tables[*entity]),
                            ident("key"),
                            ident("key"),
                            ident("id"),
                            ident("id")
                        )
                    }
                    None => ", NULL::text".to_string(),
                }
            };
            format!("SELECT {entity}, {}{column} FROM {from}", ident("id"))
        })
        .collect();
    format!(
        "WITH{} {}\n{}",
        if follows.is_empty() { "" } else { " RECURSIVE" },
        parts.join(", "),
        if rows.is_empty() {
            "SELECT 0, NULL::uuid WHERE FALSE".to_string()
        } else {
            rows.join("\nUNION ALL\n")
        }
    )
}

/// The parts of a person's erasure that take everyone it erased out of the
/// feature flags' two tables (area 16, "The log"), by the key they are named
/// under: the person it starts from, entity 0, with every other of `people`
/// it reached, as `jadpo flags` writes an `id`, in lowercase. A flag's row
/// stays, and `set_at` moves on so a change an operator read before this
/// can't put them back; a change logged stays, without them.
fn out_of_the_flags(people: &[usize], now: &str) -> [String; 2] {
    let mut entities = vec![0];
    entities.extend(people.iter().copied().filter(|entity| *entity != 0));
    let list: Vec<String> = entities.iter().map(ToString::to_string).collect();
    let ids = format!(
        "ARRAY(SELECT {}::text FROM {} WHERE {} IN ({}))",
        ident("id"),
        ident("erased"),
        ident("entity"),
        list.join(", ")
    );
    let (flags, users) = (ident("jadpo_flags"), ident("users"));
    let set_at = ident("set_at");
    let state = format!(
        "{} AS (\n  UPDATE {flags}\n  SET {users} = NULLIF({users} - {ids}, '{{}}'::jsonb),\n    {set_at} = GREATEST({set_at}, {now})\n  WHERE {users} ?| {ids}\n)",
        ident("flags_state")
    );
    let named = |column: &str| format!("{}->'users' ?| {ids}", ident(column));
    let without = |column: &str| {
        format!(
            "{name} = CASE WHEN {held} THEN jsonb_set({name}, '{{users}}', ({name}->'users') - {ids}) ELSE {name} END",
            name = ident(column),
            held = named(column)
        )
    };
    let log = format!(
        "{} AS (\n  UPDATE {}\n  SET {},\n    {}\n  WHERE {} OR {}\n)",
        ident("flags_log"),
        ident("jadpo_flag_changes"),
        without("was"),
        without("now"),
        named("was"),
        named("now")
    );
    [state, log]
}

/// Which of `$1`'s `id`s either of the feature flags' two tables names: what
/// an erasure's replay asks of the store they are in (area 16, "The log").
/// Which of `$1`'s `id`s the Matter command log still names as who sent
/// a command: the `present` of an erasure's share in its store.
pub fn commands_naming() -> String {
    let asked = ident("asked");
    format!(
        "SELECT {asked}.{asked} FROM unnest($1::uuid[]) AS {asked} WHERE EXISTS (SELECT 1 FROM {} WHERE {} = 'user ' || {asked}.{asked}::text)",
        ident(jadpo_std::system::MATTER_LOG.table),
        ident("principal"),
    )
}

pub fn flags_naming() -> String {
    let asked = ident("asked");
    let among = |users: &str| format!("{users} ? {asked}.{asked}::text");
    format!(
        "SELECT {asked}.{asked} FROM unnest($1::uuid[]) AS {asked} WHERE EXISTS (SELECT 1 FROM {} WHERE {}) OR EXISTS (SELECT 1 FROM {} WHERE {} OR {})",
        ident("jadpo_flags"),
        among(&ident("users")),
        ident("jadpo_flag_changes"),
        among(&format!("{}->'users'", ident("was"))),
        among(&format!("{}->'users'", ident("now")))
    )
}

/// Which of `$1`'s `id`s are in `table` (chunk P4c): a person's record, not
/// yet erased when `kept` says their records stay field by field. What an
/// erasure's replay asks of their own store.
pub fn erase_present(table: &str, kept: bool) -> String {
    let (table, id) = (ident(table), ident("id"));
    let not_erased = if kept {
        format!(" AND {}", not_erased())
    } else {
        String::new()
    };
    format!("SELECT {id} FROM {table} WHERE {id} = ANY($1::uuid[]){not_erased}")
}

/// Which of `$1`'s `id`s each of `references`, a table and a column, holds
/// (chunk P4c): what an erasure's replay asks of a store whose records
/// refer to a person across stores. No row when they hold none.
pub fn erase_referring(references: &[(&str, &str)]) -> String {
    if references.is_empty() {
        return "SELECT NULL::uuid WHERE FALSE".to_string();
    }
    references
        .iter()
        .map(|(table, column)| {
            let column = ident(column);
            format!(
                "SELECT {column} FROM {} WHERE {column} = ANY($1::uuid[])",
                ident(table)
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ")
}

/// One batch of a sealed column's rows sealed with the key whose identity
/// is `$1` (area 15, "Rotating the key"; chunk P9): each row's `id` and
/// bytes, in `id` order. A sealed value's identity is its third to sixth
/// bytes (area 19, "The sealed format").
pub fn reseal_select(table: &str, column: &str, batch: u32) -> String {
    let (table, column) = (crate::ident(table), crate::ident(column));
    format!(
        "SELECT \"id\", {column} FROM {table} WHERE substring({column} FROM 3 FOR 4) = $1 ORDER BY \"id\" LIMIT {batch}"
    )
}

/// Writes a batch of a sealed column back: `$1` the rows' `id`s, `$2` the
/// bytes each held and `$3` what each now holds, leaving a row anything
/// else has changed since. It returns each row it rewrote.
pub fn reseal_update(table: &str, column: &str) -> String {
    let (table, column) = (crate::ident(table), crate::ident(column));
    format!(
        "UPDATE {table} SET {column} = \"resealed\".\"now\" FROM unnest($1::uuid[], $2::bytea[], $3::bytea[]) AS \"resealed\"(\"id\", \"was\", \"now\") WHERE {table}.\"id\" = \"resealed\".\"id\" AND {table}.{column} = \"resealed\".\"was\" RETURNING {table}.\"id\""
    )
}

/// How a sealed column's rows stand: `$1` the current key's identity and
/// `$2` the previous key's or `NULL`, giving how many rows hold a value and
/// how many of them each key sealed.
pub fn reseal_count(table: &str, column: &str) -> String {
    let (table, column) = (crate::ident(table), crate::ident(column));
    format!(
        "SELECT count(*), count(*) FILTER (WHERE substring({column} FROM 3 FOR 4) = $1), count(*) FILTER (WHERE substring({column} FROM 3 FOR 4) = $2) FROM {table} WHERE {column} IS NOT NULL"
    )
}

/// Whether a value of a sealed column sealed with neither `$1`'s key nor
/// `$2`'s is among its first and last `sample` values by `id`: a row if so.
/// Each end reads the primary key's index, so the statement stays quick
/// however large the table.
pub fn reseal_probe(table: &str, column: &str, sample: u32) -> String {
    let (table, column) = (crate::ident(table), crate::ident(column));
    format!(
        "SELECT 1 FROM ((SELECT {column} AS \"sealed\" FROM {table} WHERE {column} IS NOT NULL ORDER BY \"id\" LIMIT {sample}) UNION ALL (SELECT {column} FROM {table} WHERE {column} IS NOT NULL ORDER BY \"id\" DESC LIMIT {sample})) AS \"sampled\" WHERE substring(\"sealed\" FROM 3 FOR 4) IS DISTINCT FROM $1 AND substring(\"sealed\" FROM 3 FOR 4) IS DISTINCT FROM $2 LIMIT 1"
    )
}

/// `EXISTS (SELECT 1 FROM <table> WHERE <table>.<column> =
/// <outer>.<outer_column> AND <tests>)`, `NOT EXISTS` when `negated`: the
/// related records a condition asks for (area 6, "Filtering by a related
/// record"; chunk 10.11c), linked to the row the statement reads, each
/// test holding.
pub fn related(
    table: &str,
    column: &str,
    outer: (&str, &str),
    tests: &[String],
    negated: bool,
) -> String {
    let mut all = vec![format!(
        "{}.{} = {}.{}",
        ident(table),
        ident(column),
        ident(outer.0),
        ident(outer.1)
    )];
    all.extend(tests.iter().cloned());
    format!(
        "{}EXISTS (SELECT 1 FROM {} WHERE {})",
        if negated { "NOT " } else { "" },
        ident(table),
        all.join(" AND ")
    )
}

/// Conditions joined by `AND`, or by `OR`, in brackets.
pub fn joined(parts: &[String], and: bool) -> String {
    format!("({})", parts.join(if and { " AND " } else { " OR " }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An update reads, in its own statement and locked, the values it
    /// replaces under names no field takes, and gives them back after
    /// what it gives of the row (area 5, "What a change clears"; chunk
    /// Q15).
    #[test]
    fn an_update_reads_the_values_it_replaces_in_its_own_statement() {
        let mut sql = update("product", &[equal("category_id", "$2")]);
        from_before(
            &mut sql,
            "product",
            &["category_id".to_string(), "id".to_string()],
            "$1",
        );
        where_clause(&mut sql, &[equal("id", "$1")], "");
        returning_also(
            &mut sql,
            &["id", "category_id"],
            &[before("category_id"), before("id")],
        );
        assert_eq!(
            sql,
            "UPDATE \"product\"\nSET \"category_id\" = $2\nFROM (SELECT \"category_id\" AS \"jadpo before category_id\", \"id\" AS \"jadpo before id\" FROM \"product\" WHERE \"id\" = $1 FOR NO KEY UPDATE) AS \"jadpo before\"\nWHERE \"id\" = $1\nRETURNING \"id\", \"category_id\", \"jadpo before\".\"jadpo before category_id\", \"jadpo before\".\"jadpo before id\""
        );
    }

    /// The tenants a caller belongs to, through each membership.
    #[test]
    fn the_tenants_a_caller_belongs_to_are_each_memberships() {
        assert_eq!(
            tenants_of(&[
                ("seat", "company_id", "user_id"),
                ("guest", "company_id", "member_id")
            ]),
            "SELECT \"company_id\" FROM \"seat\" WHERE \"user_id\" = $1\nUNION\nSELECT \"company_id\" FROM \"guest\" WHERE \"member_id\" = $1"
        );
    }

    /// A delete taking someone's sign-in state gives back what else its
    /// delete returns after each `id`.
    #[test]
    fn a_delete_with_its_sign_in_state_gives_back_what_it_removed() {
        let sql = with_removed_giving(
            "DELETE FROM \"member\" WHERE \"id\" = $1 RETURNING \"id\", \"team_id\"",
            &[],
            &[(0, "session", "member_id")],
            &["team_id".to_string()],
        );
        assert!(
            sql.ends_with("\nSELECT \"id\", \"team_id\" FROM \"expired\""),
            "{sql}"
        );
    }

    /// What a delete's cascade reads of an audited entity (chunk B16): the
    /// records the walk from `$1` reaches, locked as the delete changes
    /// them, the deleted record's own entity's but the record itself.
    #[test]
    fn a_cascade_reads_what_it_reaches_however_deep() {
        let cascades = [
            Cascade {
                from: 0,
                to: 1,
                table: "folder",
                column: "owner_id",
            },
            Cascade {
                from: 1,
                to: 1,
                table: "folder",
                column: "parent_id",
            },
        ];
        let deleted = cascade_reach(
            "folder",
            &["id", "title"],
            &cascades,
            CascadeRead::Deleted { entity: 1 },
        );
        assert!(
            deleted.starts_with("WITH RECURSIVE \"reached\""),
            "{deleted}"
        );
        assert!(
            deleted.ends_with("WHERE \"id\" IN (SELECT \"id\" FROM \"reached\" WHERE \"entity\" = 1)\nORDER BY \"id\"\nFOR UPDATE"),
            "{deleted}"
        );
        let own = cascade_reach("owner", &["id"], &[], CascadeRead::Deleted { entity: 0 });
        assert!(own.contains("AND \"id\" <> $1::uuid"), "{own}");
        let references = [("owner_id".to_string(), 0), ("folder_id".to_string(), 1)];
        let cleared = cascade_reach(
            "review",
            &["id"],
            &cascades,
            CascadeRead::Cleared {
                references: &references,
                entity: None,
            },
        );
        assert!(
            cleared.ends_with("WHERE (\"owner_id\" IN (SELECT \"id\" FROM \"reached\" WHERE \"entity\" = 0) OR \"folder_id\" IN (SELECT \"id\" FROM \"reached\" WHERE \"entity\" = 1))\nORDER BY \"id\"\nFOR NO KEY UPDATE"),
            "{cleared}"
        );
    }

    #[test]
    fn a_page_starts_after_its_cursor_in_each_direction() {
        let part = |column, param: &str, descending| After {
            column,
            param: param.to_string(),
            collate: false,
            descending,
            nullable: false,
            codes: None,
        };
        assert_eq!(after(&[]), None);
        let optional = |column, param: &str, descending| After {
            nullable: true,
            ..part(column, param, descending)
        };
        assert_eq!(
            after(&[optional("due", "$2", false), part("id", "$3", false)]).as_deref(),
            Some(
                "($3 IS NULL OR (($2 IS NOT NULL AND (\"due\" > $2 OR \"due\" IS NULL)) OR (\"due\" IS NOT DISTINCT FROM $2 AND \"id\" > $3)))"
            )
        );
        assert_eq!(
            after(&[optional("due", "$2", true), part("id", "$3", false)]).as_deref(),
            Some(
                "($3 IS NULL OR (($2 IS NOT NULL AND (\"due\" < $2 OR \"due\" IS NULL)) OR (\"due\" IS NOT DISTINCT FROM $2 AND \"id\" > $3)))"
            )
        );
        assert_eq!(
            after(&[part("due", "$2", false)]).as_deref(),
            Some("($2 IS NULL OR \"due\" > $2)")
        );
        assert_eq!(
            after(&[part("due", "$2", false), part("id", "$3", false)]).as_deref(),
            Some("($2 IS NULL OR (\"due\", \"id\") > ($2, $3))")
        );
        assert_eq!(
            after(&[part("due", "$2", true), part("id", "$3", false)]).as_deref(),
            Some("($2 IS NULL OR (\"due\" < $2 OR (\"due\" = $2 AND \"id\" > $3)))")
        );
    }

    /// Everyone a statement erases leaves the flags: the person it starts
    /// from and each other person its walk reached, not just the first.
    #[test]
    fn an_erasure_takes_each_person_it_reaches_out_of_the_flags() {
        let [state, log] = out_of_the_flags(&[2, 0, 3], "$2");
        let among = "ARRAY(SELECT \"id\"::text FROM \"erased\" WHERE \"entity\" IN (0, 2, 3))";
        assert!(state.contains(among), "{state}");
        assert!(log.contains(among), "{log}");
        assert!(state.contains("GREATEST(\"set_at\", $2)"), "{state}");
    }
}
