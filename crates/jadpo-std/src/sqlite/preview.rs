//! What a write would do on D1, read before it is sent (area 5, "Actions
//! on D1"; chunk Q20b).
//!
//! An action on D1 sends all its writes at the end, as one batch, so a
//! write's `RETURNING` and the rows it changes are read first by a
//! `SELECT` this module writes from the write's own text: its preview. An
//! `UPDATE`'s preview selects the rows its `WHERE` finds, each returned
//! column worked out from the values its `SET` gives; a `DELETE`'s the rows
//! it finds; an `INSERT`'s the rows it would write, numbered as its columns
//! in a common table expression. Each preview row also says what the write
//! would break: a unique constraint another row already holds, a reference
//! to a row that isn't there, a row a restricted reference still points to
//! (each a flag, 1 when broken), and, for `ON CONFLICT DO NOTHING`, whether
//! the row is skipped. A row an insert earlier in the same batch adds
//! counts as there, since the batch adds it before the write runs, as an
//! action's delivery records refer to its events' (chunk Q20c): the
//! preview takes those rows' ids ([`Preview::held`]).
//!
//! Its last column is a fingerprint of all its rows, SQLite's
//! `json_group_array` of each column's `quote`, so the batch can hold the
//! write to the preview: each write goes after a guard that works out the
//! fingerprint again and fails the batch, by naming a JSON path that isn't
//! one, unless it is the same ([`Preview::guard`]). A write that would find
//! other rows, other values, or a refusal it didn't have when it was read
//! then fails the whole batch, which rolls back.

use std::collections::BTreeSet;

use super::lex::{self, Node, Tok};
use super::{Table, Tables, Untranslatable, VERSION, quoted};

/// The name every guard's failure carries, with the write's number:
/// `jadpo_concurrent_change_3`. SQLite names a path that isn't one in its
/// refusal (`bad JSON path: 'jadpo_concurrent_change_3'`).
pub const GUARD: &str = "jadpo_concurrent_change_";

/// A write's preview: what it would give back and change, and what it
/// would break, read before the batch it goes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The `WITH` an insert's rows are numbered in, or empty.
    with: String,
    /// The select of its rows, each column named `jadpo_<n>`.
    inner: String,
    /// How many columns it selects, all of them in the fingerprint.
    width: usize,
    /// The highest parameter the write takes, which the preview takes too.
    pub params: usize,
    /// How many of its first columns are the write's `RETURNING`, given
    /// back as the write would give them.
    pub returning: usize,
    /// Whether each row's `id` follows them.
    pub id: bool,
    /// Whether each row's version follows: an `UPDATE` or `DELETE` of an
    /// entity's table.
    pub version: bool,
    /// The constraint each flag after them checks, in order.
    pub refusals: Vec<String>,
    /// Whether a last flag says the row is skipped, an `ON CONFLICT DO
    /// NOTHING` insert's row another already holds.
    pub skips: bool,
    /// Whether it takes, as the parameter after the write's own, the ids
    /// of the rows the batch's earlier inserts add, a JSON object of each
    /// table's: a reference it checks counts them as there.
    pub held: bool,
    /// Whether it is an insert's, whose rows' ids a later write's
    /// preview takes as held.
    pub inserts: bool,
}

impl Preview {
    /// The preview with its fingerprint as its last column.
    pub fn sql(&self) -> String {
        format!(
            "{}SELECT {}, json_group_array(json_array({})) OVER () FROM ({})",
            self.with,
            self.names(),
            self.quoted_names(),
            self.inner
        )
    }

    /// The fingerprint of no rows.
    pub const NONE: &'static str = "[]";

    /// The guard sent before the write in its batch, numbered `marker`: it
    /// works out the fingerprint again and fails unless it is the one the
    /// preview gave, which it takes as the parameter after the write's own
    /// and the held rows' ids, when it takes them.
    pub fn guard(&self, marker: usize) -> String {
        format!(
            "SELECT json_extract('{{}}', CASE WHEN ({}SELECT json_group_array(json_array({})) FROM ({})) IS ?{} THEN '$' ELSE '{GUARD}{marker}' END)",
            self.with,
            self.quoted_names(),
            self.inner,
            self.params + 1 + usize::from(self.held)
        )
    }

    fn names(&self) -> String {
        (1..=self.width)
            .map(|n| format!("\"jadpo_{n}\""))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn quoted_names(&self) -> String {
        (1..=self.width)
            .map(|n| format!("quote(\"jadpo_{n}\")"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The marker of the guard SQLite's refusal `message` names, if it names
/// one.
pub fn guard_failed(message: &str) -> Option<usize> {
    let (_, rest) = message.split_once(GUARD)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn refused(what: &str) -> Untranslatable {
    Untranslatable(format!(
        "{what} can't be read before it is written on D1 yet"
    ))
}

/// Where a reference's check names the held rows' parameter, numbered once
/// the write's own are counted.
const HELD: &str = "?jadpo_held";

/// The flag of a reference to `to` set to `value`, 1 when no row of `to`
/// has that `id` and no earlier insert in the batch adds one.
fn missing(value: &str, to: &str) -> String {
    format!(
        "({value} IS NOT NULL AND NOT EXISTS (SELECT 1 FROM {} WHERE \"id\" = {value}) AND {value} NOT IN (SELECT \"value\" FROM json_each({HELD}, '$.{}')))",
        quoted(to),
        quoted(to)
    )
}

/// The preview of `nodes`, a translated write to `table`.
pub(crate) fn preview(
    nodes: &[Node],
    tables: &Tables,
    table: &str,
) -> Result<Preview, Untranslatable> {
    let nodes: Vec<Node> = nodes
        .iter()
        .filter(|n| !matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty() || op == ";"))
        .cloned()
        .collect();
    let params = highest_param(&nodes);
    let first = nodes.first().ok_or_else(|| refused("an empty statement"))?;
    let mut preview = if first.is("UPDATE") {
        update(&nodes, tables, table)?
    } else if first.is("DELETE") {
        delete(&nodes, tables, table)?
    } else if first.is("INSERT") {
        insert(&nodes, tables, table)?
    } else {
        return Err(refused("a write that doesn't start with its verb"));
    };
    preview.params = params;
    preview.held = preview.inner.contains(HELD);
    preview.inner = preview.inner.replace(HELD, &format!("?{}", params + 1));
    // SQLite counts a statement's parameters to its highest, and D1 takes
    // exactly that many: one the preview has no use for is still read.
    let text = format!("{} {}", preview.with, preview.inner);
    if (1..=params).any(|n| !mentions(&text, n)) {
        let all: Vec<String> = (1..=params).map(|n| format!("typeof(?{n})")).collect();
        preview.inner = format!(
            "SELECT * FROM ({}) WHERE ({}) IS NOT NULL",
            preview.inner,
            all.join(" || ")
        );
    }
    Ok(preview)
}

fn collect_params(node: &Node, used: &mut BTreeSet<usize>) {
    match node {
        Node::Tok {
            tok: Tok::Param(n), ..
        } => {
            used.insert(*n);
        }
        Node::Group { inner, .. } => {
            for node in inner {
                collect_params(node, used);
            }
        }
        Node::Tok { .. } => {}
    }
}

/// Whether `text`, SQLite's, names parameter `?n`.
fn mentions(text: &str, n: usize) -> bool {
    let name = format!("?{n}");
    text.match_indices(&name).any(|(at, _)| {
        !text[at + name.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    })
}

fn highest_param(nodes: &[Node]) -> usize {
    let mut used = BTreeSet::new();
    for node in nodes {
        collect_params(node, &mut used);
    }
    used.last().copied().unwrap_or(0)
}

/// Where the first of `words` is at the top of `nodes`, from `from`.
fn top(nodes: &[Node], from: usize, words: &[&str]) -> Option<usize> {
    nodes
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, n)| words.iter().any(|w| n.is(w)))
        .map(|(at, _)| at)
}

/// `nodes` split where a comma at the top separates them.
fn split_commas(nodes: &[Node]) -> Vec<Vec<Node>> {
    let mut out = vec![Vec::new()];
    for node in nodes {
        if node.is_op(",") {
            out.push(Vec::new());
        } else if let Some(last) = out.last_mut() {
            last.push(node.clone());
        }
    }
    out.retain(|part| !part.is_empty());
    out
}

fn text(nodes: &[Node]) -> String {
    let mut nodes = nodes.to_vec();
    if let Some(first) = nodes.first_mut() {
        first.set_pre("");
    }
    lex::write(&nodes).trim().to_string()
}

/// `nodes` with each column of `table` it names bare written `"<as>"."c"`,
/// and with `"<table>"."c"` written `"<as>"."c"` too; a subquery is left
/// to its own names.
fn qualify(nodes: &[Node], table: &str, columns: &BTreeSet<String>, to: &str) -> Vec<Node> {
    replace(nodes, table, columns, &|column| {
        Some(vec![
            Node::bare(Tok::Quoted(to.to_string())),
            Node::bare(Tok::Op(".".into())),
            Node::bare(Tok::Quoted(column.to_string())),
        ])
    })
}

/// `nodes` with each column of `table` it names, bare or as
/// `"<table>"."c"`, replaced by what `with` gives for it (left as it is for
/// `None`); a subquery is left to its own names.
fn replace(
    nodes: &[Node],
    table: &str,
    columns: &BTreeSet<String>,
    with: &dyn Fn(&str) -> Option<Vec<Node>>,
) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut at = 0;
    while let Some(node) = nodes.get(at) {
        match node {
            Node::Group { pre, inner, close } => {
                let subquery = inner
                    .iter()
                    .find(|n| n.as_tok().is_some() || matches!(n, Node::Group { .. }))
                    .is_some_and(|n| n.is("SELECT") || n.is("WITH") || n.is("VALUES"));
                out.push(Node::Group {
                    pre: pre.clone(),
                    inner: if subquery {
                        inner.clone()
                    } else {
                        replace(inner, table, columns, with)
                    },
                    close: close.clone(),
                });
                at += 1;
                continue;
            }
            Node::Tok {
                pre,
                tok: Tok::Quoted(name),
            } => {
                let before_dot = at
                    .checked_sub(1)
                    .and_then(|b| nodes.get(b))
                    .is_some_and(|n| n.is_op("."));
                let before_as = at
                    .checked_sub(1)
                    .and_then(|b| nodes.get(b))
                    .is_some_and(|n| n.is("AS"));
                let dot_after = nodes.get(at + 1).is_some_and(|n| n.is_op("."));
                // `"<table>"."c"`.
                if dot_after && name == table {
                    if let Some(Node::Tok {
                        tok: Tok::Quoted(column),
                        ..
                    }) = nodes.get(at + 2)
                        && columns.contains(column)
                        && let Some(mut replaced) = with(column)
                    {
                        if let Some(first) = replaced.first_mut() {
                            first.set_pre(pre);
                        }
                        out.extend(replaced);
                        at += 3;
                        continue;
                    }
                } else if !before_dot
                    && !before_as
                    && !dot_after
                    && columns.contains(name)
                    && let Some(mut replaced) = with(name)
                {
                    if let Some(first) = replaced.first_mut() {
                        first.set_pre(pre);
                    }
                    out.extend(replaced);
                    at += 1;
                    continue;
                }
                out.push(node.clone());
            }
            Node::Tok { .. } => out.push(node.clone()),
        }
        at += 1;
    }
    out
}

/// The columns `table` has, its row version among them when it keeps one.
fn columns_of<'t>(
    tables: &'t Tables,
    table: &str,
) -> Result<(&'t Table, BTreeSet<String>), Untranslatable> {
    let found = tables
        .table(table)
        .ok_or_else(|| Untranslatable(format!("`{table}` isn't one of the store's tables")))?;
    let mut out: BTreeSet<String> = found.columns.iter().map(|c| c.name.clone()).collect();
    if found.versioned {
        out.insert(VERSION.to_string());
    }
    Ok((found, out))
}

/// A select list's items, each named `jadpo_<n>` from `first`.
fn named(items: &[String], first: usize) -> Vec<String> {
    items
        .iter()
        .enumerate()
        .map(|(at, item)| format!("{item} AS \"jadpo_{}\"", first + at))
        .collect()
}

/// The write's `RETURNING` items, or none.
fn returning(nodes: &[Node]) -> Result<Vec<Vec<Node>>, Untranslatable> {
    let Some(at) = top(nodes, 0, &["RETURNING"]) else {
        return Ok(Vec::new());
    };
    let items = split_commas(nodes.get(at + 1..).unwrap_or_default());
    if items.iter().any(|item| item.iter().any(|n| n.is_op("*"))) {
        return Err(refused("`RETURNING *`"));
    }
    Ok(items)
}

/// `UPDATE "t" SET … [FROM …] [WHERE …] [RETURNING …]`.
fn update(nodes: &[Node], tables: &Tables, table: &str) -> Result<Preview, Untranslatable> {
    let (found, columns) = columns_of(tables, table)?;
    let set = top(nodes, 0, &["SET"]).ok_or_else(|| refused("an `UPDATE` without `SET`"))?;
    if !matches!(nodes.get(1).and_then(Node::as_tok), Some(Tok::Quoted(name)) if name == table)
        || set != 2
    {
        return Err(refused("an `UPDATE` naming its table other than plainly"));
    }
    let from = top(nodes, set + 1, &["FROM"]);
    let where_at = top(nodes, set + 1, &["WHERE"]);
    let returning_at = top(nodes, set + 1, &["RETURNING"]);
    let set_end = [from, where_at, returning_at]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(nodes.len());
    let mut sets: Vec<(String, Vec<Node>)> = Vec::new();
    for assignment in split_commas(nodes.get(set + 1..set_end).unwrap_or_default()) {
        match assignment.as_slice() {
            [
                Node::Tok {
                    tok: Tok::Quoted(column),
                    ..
                },
                eq,
                value @ ..,
            ] if eq.is_op("=") && !value.is_empty() => {
                let mut value = qualify(value, table, &columns, table);
                if let Some(first) = value.first_mut() {
                    first.set_pre("");
                }
                sets.push((column.clone(), value));
            }
            _ => return Err(refused("an assignment of anything but one column")),
        }
    }
    let new_value = |column: &str| -> Vec<Node> {
        match sets.iter().find(|(c, _)| c == column) {
            Some((_, value)) => vec![Node::Group {
                pre: String::new(),
                inner: value.clone(),
                close: String::new(),
            }],
            None => vec![
                Node::bare(Tok::Quoted(table.to_string())),
                Node::bare(Tok::Op(".".into())),
                Node::bare(Tok::Quoted(column.to_string())),
            ],
        }
    };
    let mut items: Vec<String> = Vec::new();
    for item in returning(nodes)? {
        let replaced = replace(&item, table, &columns, &|column| {
            sets.iter()
                .any(|(c, _)| c == column)
                .then(|| new_value(column))
        });
        items.push(text(&qualify(&replaced, table, &columns, table)));
    }
    let returned = items.len();
    let id = columns.contains("id");
    if id {
        items.push(format!("{}.\"id\"", quoted(table)));
    }
    if found.versioned {
        items.push(format!("{}.{}", quoted(table), quoted(VERSION)));
    }
    let mut refusals = Vec::new();
    // A unique constraint one of whose columns it sets, which another row
    // may already hold.
    for constraint in &found.unique {
        if !constraint
            .columns
            .iter()
            .any(|c| sets.iter().any(|(s, _)| s == c))
        {
            continue;
        }
        let terms: Vec<String> = constraint
            .columns
            .iter()
            .map(|c| format!("\"jadpo_other\".{} = {}", quoted(c), text(&new_value(c))))
            .collect();
        items.push(format!(
            "EXISTS (SELECT 1 FROM {} AS \"jadpo_other\" WHERE {} AND \"jadpo_other\".rowid <> {}.rowid)",
            quoted(table),
            terms.join(" AND "),
            quoted(table)
        ));
        refusals.push(constraint.name.clone());
    }
    // A reference it sets to a row that isn't there.
    for reference in &found.references {
        let [column] = reference.columns.as_slice() else {
            return Err(refused("a reference of more than one column"));
        };
        if !sets.iter().any(|(s, _)| s == column) {
            continue;
        }
        let Some(to) = &reference.table else { continue };
        let value = text(&new_value(column));
        items.push(missing(&value, to));
        refusals.push(reference.name.clone());
    }
    // A row still counts when nothing of it is read.
    if items.is_empty() {
        items.push("1".to_string());
    }
    let mut inner = format!(
        "SELECT {} FROM {}",
        named(&items, 1).join(", "),
        quoted(table)
    );
    if let Some(from) = from {
        let end = [where_at, returning_at]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(nodes.len());
        inner.push_str(&format!(
            ", {}",
            text(nodes.get(from + 1..end).unwrap_or_default())
        ));
    }
    if let Some(where_at) = where_at {
        let end = returning_at.unwrap_or(nodes.len());
        inner.push_str(&format!(
            " WHERE {}",
            text(nodes.get(where_at + 1..end).unwrap_or_default())
        ));
    }
    Ok(Preview {
        with: String::new(),
        inner,
        width: items.len(),
        params: 0,
        returning: returned,
        id,
        version: found.versioned,
        refusals,
        skips: false,
        held: false,
        inserts: false,
    })
}

/// `DELETE FROM "t" [WHERE …] [RETURNING …]`.
fn delete(nodes: &[Node], tables: &Tables, table: &str) -> Result<Preview, Untranslatable> {
    let (found, columns) = columns_of(tables, table)?;
    if !nodes.get(1).is_some_and(|n| n.is("FROM"))
        || !matches!(nodes.get(2).and_then(Node::as_tok), Some(Tok::Quoted(name)) if name == table)
    {
        return Err(refused("a `DELETE` naming its table other than plainly"));
    }
    let where_at = top(nodes, 3, &["WHERE"]);
    let returning_at = top(nodes, 3, &["RETURNING"]);
    if where_at
        .unwrap_or(nodes.len())
        .min(returning_at.unwrap_or(nodes.len()))
        != 3
        && nodes.len() > 3
    {
        return Err(refused("a `DELETE` with more than a `WHERE`"));
    }
    let mut items: Vec<String> = returning(nodes)?
        .iter()
        .map(|item| text(&qualify(item, table, &columns, table)))
        .collect();
    let returned = items.len();
    let id = columns.contains("id");
    if id {
        items.push(format!("{}.\"id\"", quoted(table)));
    }
    if found.versioned {
        items.push(format!("{}.{}", quoted(table), quoted(VERSION)));
    }
    let mut refusals = Vec::new();
    // A row another refers to without letting it go.
    for other in &tables.tables {
        for reference in &other.references {
            if reference.table.as_deref() != Some(table) || !reference.restricts {
                continue;
            }
            let [column] = reference.columns.as_slice() else {
                return Err(refused("a reference of more than one column"));
            };
            items.push(format!(
                "EXISTS (SELECT 1 FROM {} AS \"jadpo_other\" WHERE \"jadpo_other\".{} = {}.\"id\")",
                quoted(&other.name),
                quoted(column),
                quoted(table)
            ));
            refusals.push(reference.name.clone());
        }
    }
    // A row still counts when nothing of it is read.
    if items.is_empty() {
        items.push("1".to_string());
    }
    let mut inner = format!(
        "SELECT {} FROM {}",
        named(&items, 1).join(", "),
        quoted(table)
    );
    if let Some(where_at) = where_at {
        let end = returning_at.unwrap_or(nodes.len());
        inner.push_str(&format!(
            " WHERE {}",
            text(nodes.get(where_at + 1..end).unwrap_or_default())
        ));
    }
    Ok(Preview {
        with: String::new(),
        inner,
        width: items.len(),
        params: 0,
        returning: returned,
        id,
        version: found.versioned,
        refusals,
        skips: false,
        held: false,
        inserts: false,
    })
}

/// `INSERT INTO "t" ("a", …) VALUES … | SELECT … [ON CONFLICT [(…)] DO
/// NOTHING] [RETURNING …]`.
fn insert(nodes: &[Node], tables: &Tables, table: &str) -> Result<Preview, Untranslatable> {
    let (found, all) = columns_of(tables, table)?;
    if !nodes.get(1).is_some_and(|n| n.is("INTO"))
        || !matches!(nodes.get(2).and_then(Node::as_tok), Some(Tok::Quoted(name)) if name == table)
    {
        return Err(refused("an `INSERT` naming its table other than plainly"));
    }
    let Some(Node::Group { inner: listed, .. }) = nodes.get(3) else {
        return Err(refused("an `INSERT` without its columns"));
    };
    let mut given: Vec<String> = Vec::new();
    for column in split_commas(listed) {
        match column.as_slice() {
            [
                Node::Tok {
                    tok: Tok::Quoted(name),
                    ..
                },
            ] => given.push(name.clone()),
            _ => return Err(refused("an `INSERT` naming a column other than plainly")),
        }
    }
    // Where its rows come from: `VALUES` or a `SELECT`, up to `ON CONFLICT`
    // or `RETURNING`.
    let conflict = nodes
        .iter()
        .enumerate()
        .skip(4)
        .position(|(at, n)| n.is("ON") && nodes.get(at + 1).is_some_and(|n| n.is("CONFLICT")))
        .map(|p| p + 4);
    let returning_at = top(nodes, 4, &["RETURNING"]);
    let source_end = [conflict, returning_at]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(nodes.len());
    let source = text(nodes.get(4..source_end).unwrap_or_default());
    if !(source.starts_with("VALUES") || source.starts_with("SELECT")) {
        return Err(refused(
            "an `INSERT` of anything but `VALUES` or a `SELECT`",
        ));
    }
    // `ON CONFLICT [("a", …)] DO NOTHING`: the target, or every unique
    // constraint when it names none.
    let mut target: Option<Vec<String>> = None;
    let mut skips = false;
    if let Some(at) = conflict {
        let end = returning_at.unwrap_or(nodes.len());
        let clause = nodes.get(at + 2..end).unwrap_or_default();
        let (columns, rest) = match clause.first() {
            Some(Node::Group { inner, .. }) => {
                let mut columns = Vec::new();
                for column in split_commas(inner) {
                    match column.as_slice() {
                        [
                            Node::Tok {
                                tok: Tok::Quoted(name),
                                ..
                            },
                        ] => columns.push(name.clone()),
                        _ => return Err(refused("a conflict's target other than its columns")),
                    }
                }
                (Some(columns), clause.get(1..).unwrap_or_default())
            }
            _ => (None, clause),
        };
        let rest: Vec<&Node> = rest
            .iter()
            .filter(|n| !n.is("WHERE") && !n.is("true"))
            .collect();
        if !matches!(rest.as_slice(), [first, second] if first.is("DO") && second.is("NOTHING")) {
            return Err(refused("an insert that updates the row it conflicts with"));
        }
        target = columns;
        skips = true;
    }
    let new = "jadpo_new";
    let given_set: BTreeSet<String> = given.iter().cloned().collect();
    let value_of = |column: &str| -> String {
        if given_set.contains(column) {
            format!("{}.{}", quoted(new), quoted(column))
        } else if column == VERSION {
            "1".to_string()
        } else {
            found
                .columns
                .iter()
                .find(|c| c.name == column)
                .and_then(|c| c.default.clone())
                .unwrap_or_else(|| "NULL".to_string())
        }
    };
    let mut items: Vec<String> = Vec::new();
    for item in returning(nodes)? {
        let replaced = replace(&item, table, &all, &|column| {
            Some(match lex::parse(&value_of(column)) {
                Ok(parsed) => vec![Node::Group {
                    pre: String::new(),
                    inner: parsed,
                    close: String::new(),
                }],
                Err(_) => vec![Node::bare(Tok::Word("NULL".into()))],
            })
        });
        items.push(text(&replaced));
    }
    let returned = items.len();
    let id = given_set.contains("id");
    if id {
        items.push(value_of("id"));
    }
    let matches = |columns: &[String]| -> String {
        columns
            .iter()
            .map(|c| format!("{}.{} = {}", quoted(table), quoted(c), value_of(c)))
            .collect::<Vec<_>>()
            .join(" AND ")
    };
    let mut refusals = Vec::new();
    let mut absorbed: Vec<String> = Vec::new();
    for constraint in &found.unique {
        // A constraint on a column it leaves to its default holds a value
        // the batch alone finds.
        if !constraint.columns.iter().all(|c| given_set.contains(c)) {
            continue;
        }
        let exists = format!(
            "EXISTS (SELECT 1 FROM {} WHERE {})",
            quoted(table),
            matches(&constraint.columns)
        );
        let is_target = skips
            && target.as_ref().is_none_or(|columns| {
                columns.len() == constraint.columns.len()
                    && columns.iter().all(|c| constraint.columns.contains(c))
            });
        if is_target {
            absorbed.push(exists);
        } else {
            items.push(exists);
            refusals.push(constraint.name.clone());
        }
    }
    for reference in &found.references {
        let [column] = reference.columns.as_slice() else {
            return Err(refused("a reference of more than one column"));
        };
        if !given_set.contains(column) {
            continue;
        }
        let Some(to) = &reference.table else { continue };
        let value = value_of(column);
        items.push(missing(&value, to));
        refusals.push(reference.name.clone());
    }
    if skips {
        if absorbed.is_empty() {
            return Err(refused(
                "an `ON CONFLICT` naming no constraint the insert gives",
            ));
        }
        items.push(format!("({})", absorbed.join(" OR ")));
    }
    let with = format!(
        "WITH {}({}) AS ({source}) ",
        quoted(new),
        given
            .iter()
            .map(|c| quoted(c))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if items.is_empty() {
        items.push("1".to_string());
    }
    let inner = format!(
        "SELECT {} FROM {}",
        named(&items, 1).join(", "),
        quoted(new)
    );
    Ok(Preview {
        with,
        inner,
        width: items.len(),
        params: 0,
        returning: returned,
        id,
        version: false,
        refusals,
        skips,
        held: false,
        inserts: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqlType;
    use crate::sqlite::{Column, Constraint, Table, translate};

    fn tables() -> Tables {
        let column = |name: &str, ty: SqlType| Column {
            name: name.into(),
            ty,
            default: None,
        };
        Tables {
            tables: vec![
                Table {
                    name: "user".into(),
                    columns: vec![column("id", SqlType::Uuid), column("email", SqlType::Text)],
                    versioned: true,
                    unique: vec![
                        Constraint::unique("user_pkey", &["id"]),
                        Constraint::unique("user_email_key", &["email"]),
                    ],
                    references: Vec::new(),
                },
                Table {
                    name: "todo".into(),
                    columns: vec![
                        column("id", SqlType::Uuid),
                        column("owner_id", SqlType::Uuid),
                        column("title", SqlType::Text),
                        column("revision", SqlType::Int4),
                    ],
                    versioned: true,
                    unique: vec![Constraint::unique("todo_pkey", &["id"])],
                    references: vec![Constraint {
                        name: "todo_owner_id_fkey".into(),
                        columns: vec!["owner_id".into()],
                        table: Some("user".into()),
                        restricts: true,
                    }],
                },
            ],
        }
    }

    fn previewed(sql: &str) -> Preview {
        translate(sql, &tables())
            .expect("translated")
            .preview
            .expect("a write")
            .expect("previewed")
    }

    #[test]
    fn an_update_s_preview_works_out_what_it_returns_from_what_it_sets() {
        let preview = previewed(
            "UPDATE \"todo\" SET \"title\" = $1, \"revision\" = \"revision\" + 1 WHERE \"id\" = $2 AND ($3::text IS NULL OR \"xmin\"::text = $3) RETURNING \"id\", \"title\", \"revision\", \"xmin\"::text",
        );
        assert_eq!(
            preview.sql(),
            "SELECT \"jadpo_1\", \"jadpo_2\", \"jadpo_3\", \"jadpo_4\", \"jadpo_5\", \"jadpo_6\", json_group_array(json_array(quote(\"jadpo_1\"), quote(\"jadpo_2\"), quote(\"jadpo_3\"), quote(\"jadpo_4\"), quote(\"jadpo_5\"), quote(\"jadpo_6\"))) OVER () FROM (SELECT \"todo\".\"id\" AS \"jadpo_1\", (?1) AS \"jadpo_2\", (\"todo\".\"revision\" + 1) AS \"jadpo_3\", CAST((\"todo\".\"jadpo_version\" + 1) AS TEXT) AS \"jadpo_4\", \"todo\".\"id\" AS \"jadpo_5\", \"todo\".\"jadpo_version\" AS \"jadpo_6\" FROM \"todo\" WHERE \"id\" = ?2 AND (CAST(?3 AS TEXT) IS NULL OR CAST(\"jadpo_version\" AS TEXT) = ?3))"
        );
        assert_eq!(
            (
                preview.returning,
                preview.id,
                preview.version,
                preview.params
            ),
            (4, true, true, 3)
        );
        assert!(preview.refusals.is_empty());
        assert!(
            preview
                .guard(2)
                .ends_with("IS ?4 THEN '$' ELSE 'jadpo_concurrent_change_2' END)")
        );
    }

    #[test]
    fn a_reference_set_to_a_row_that_isn_t_there_is_its_refusal() {
        let preview = previewed("UPDATE \"todo\" SET \"owner_id\" = $1 WHERE \"id\" = $2");
        assert_eq!(preview.refusals, vec!["todo_owner_id_fkey".to_string()]);
        assert!(preview.sql().contains(
            "((?1) IS NOT NULL AND NOT EXISTS (SELECT 1 FROM \"user\" WHERE \"id\" = (?1)) AND (?1) NOT IN (SELECT \"value\" FROM json_each(?3, '$.\"user\"')))"
        ));
    }

    #[test]
    fn a_reference_to_a_row_an_earlier_insert_adds_counts_it_as_there() {
        // The held rows' ids come after the write's own parameters, and
        // the guard's fingerprint after them.
        let preview =
            previewed("INSERT INTO \"todo\" (\"id\", \"owner_id\", \"title\") VALUES ($1, $2, $3)");
        assert!(preview.held && preview.inserts);
        assert_eq!(preview.params, 3);
        assert!(
            preview
                .sql()
                .contains("NOT IN (SELECT \"value\" FROM json_each(?4, '$.\"user\"'))")
        );
        assert!(preview.guard(0).contains("IS ?5 THEN"));
        // One with no reference takes none.
        let plain = previewed("UPDATE \"todo\" SET \"title\" = $1 WHERE \"id\" = $2");
        assert!(!plain.held && !plain.inserts);
        assert!(plain.guard(0).contains("IS ?3 THEN"));
    }

    #[test]
    fn an_insert_s_preview_numbers_its_rows_and_checks_its_constraints() {
        let preview = previewed(
            "INSERT INTO \"user\" (\"id\", \"email\") VALUES ($1, $2) RETURNING \"id\", \"email\", \"xmin\"::text",
        );
        assert_eq!(
            preview.sql(),
            "WITH \"jadpo_new\"(\"id\", \"email\") AS (VALUES (?1, ?2)) SELECT \"jadpo_1\", \"jadpo_2\", \"jadpo_3\", \"jadpo_4\", \"jadpo_5\", \"jadpo_6\", json_group_array(json_array(quote(\"jadpo_1\"), quote(\"jadpo_2\"), quote(\"jadpo_3\"), quote(\"jadpo_4\"), quote(\"jadpo_5\"), quote(\"jadpo_6\"))) OVER () FROM (SELECT (\"jadpo_new\".\"id\") AS \"jadpo_1\", (\"jadpo_new\".\"email\") AS \"jadpo_2\", CAST((1) AS TEXT) AS \"jadpo_3\", \"jadpo_new\".\"id\" AS \"jadpo_4\", EXISTS (SELECT 1 FROM \"user\" WHERE \"user\".\"id\" = \"jadpo_new\".\"id\") AS \"jadpo_5\", EXISTS (SELECT 1 FROM \"user\" WHERE \"user\".\"email\" = \"jadpo_new\".\"email\") AS \"jadpo_6\" FROM \"jadpo_new\")"
        );
        assert_eq!(
            preview.refusals,
            vec!["user_pkey".to_string(), "user_email_key".to_string()]
        );
        assert!(!preview.skips);
    }

    #[test]
    fn an_insert_that_skips_a_duplicate_says_so() {
        let preview = previewed(
            "INSERT INTO \"user\" (\"id\", \"email\") VALUES ($1, $2) ON CONFLICT (\"email\") DO NOTHING",
        );
        assert_eq!(preview.refusals, vec!["user_pkey".to_string()]);
        assert!(preview.skips);
        assert!(preview.sql().ends_with(
            "(EXISTS (SELECT 1 FROM \"user\" WHERE \"user\".\"email\" = \"jadpo_new\".\"email\")) AS \"jadpo_3\" FROM \"jadpo_new\")"
        ));
    }

    #[test]
    fn a_delete_is_refused_while_a_restricted_reference_holds_its_row() {
        let preview = previewed("DELETE FROM \"user\" WHERE \"id\" = $1");
        assert_eq!(preview.refusals, vec!["todo_owner_id_fkey".to_string()]);
        assert_eq!(
            preview.sql(),
            "SELECT \"jadpo_1\", \"jadpo_2\", \"jadpo_3\", json_group_array(json_array(quote(\"jadpo_1\"), quote(\"jadpo_2\"), quote(\"jadpo_3\"))) OVER () FROM (SELECT \"user\".\"id\" AS \"jadpo_1\", \"user\".\"jadpo_version\" AS \"jadpo_2\", EXISTS (SELECT 1 FROM \"todo\" AS \"jadpo_other\" WHERE \"jadpo_other\".\"owner_id\" = \"user\".\"id\") AS \"jadpo_3\" FROM \"user\" WHERE \"id\" = ?1)"
        );
    }

    #[test]
    fn a_parameter_the_preview_has_no_use_for_is_still_read() {
        let preview = previewed("UPDATE \"todo\" SET \"title\" = $2 WHERE \"id\" = $1");
        assert_eq!(preview.params, 2);
        assert!(
            preview
                .sql()
                .contains("(typeof(?1) || typeof(?2)) IS NOT NULL")
        );
    }

    #[test]
    fn a_guard_s_refusal_names_its_write() {
        assert_eq!(
            guard_failed("D1_ERROR: bad JSON path: 'jadpo_concurrent_change_12': SQLITE_ERROR"),
            Some(12)
        );
        assert_eq!(guard_failed("UNIQUE constraint failed: user.email"), None);
    }

    #[test]
    fn what_can_t_be_read_first_is_refused() {
        let refused = translate(
            "INSERT INTO \"user\" (\"id\", \"email\") VALUES ($1, $2) ON CONFLICT (\"email\") DO UPDATE SET \"email\" = EXCLUDED.\"email\"",
            &tables(),
        )
        .expect("translated")
        .preview
        .expect("a write");
        assert!(refused.is_err());
    }
}
