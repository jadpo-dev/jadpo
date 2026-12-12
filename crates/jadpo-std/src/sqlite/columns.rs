//! The type of each column a statement gives back. SQLite's rows say only
//! whether a value is a number, text or bytes, and the runtime reads each
//! column as the type PostgreSQL would have given, so the D1 driver reads
//! a column by where it comes from: a table's column, a parameter, an
//! item of the array `json_each` reads, or what an expression makes.

use super::lex::{Node, Tok};
use super::{Source, Tables};
use crate::SqlType;

/// What a name in a statement's `FROM` stands for.
enum Scoped {
    Table(String),
    /// The array parameter `json_each` reads.
    Each(usize),
    /// A subquery's columns, by name.
    Sub(Vec<(Option<String>, Source)>),
}

/// The type of each column `nodes`, a translated statement, gives back:
/// a write's `RETURNING`, or a query's select list.
pub(crate) fn of(
    nodes: &[Node],
    tables: &Tables,
    each: &[(String, usize)],
    writes: Option<&str>,
) -> Vec<Source> {
    if let Some(table) = writes {
        let Some(at) = nodes.iter().position(|n| n.is("RETURNING")) else {
            return Vec::new();
        };
        let scope = vec![(table.to_string(), Scoped::Table(table.to_string()))];
        let items = nodes.get(at + 1..).unwrap_or_default();
        return named(items, &scope, tables, each)
            .into_iter()
            .map(|(_, source)| source)
            .collect();
    }
    select(nodes, tables, each)
        .into_iter()
        .map(|(_, source)| source)
        .collect()
}

/// A query's columns, each with the name it gives it.
fn select(
    nodes: &[Node],
    tables: &Tables,
    each: &[(String, usize)],
) -> Vec<(Option<String>, Source)> {
    let Some(start) = nodes.iter().position(|n| n.is("SELECT")) else {
        return Vec::new();
    };
    let end = top(nodes, start + 1, &["FROM"]).unwrap_or(nodes.len());
    let scope = match nodes.iter().position(|n| n.is("FROM")) {
        Some(from) => {
            let end = top(
                nodes,
                from + 1,
                &[
                    "WHERE", "GROUP", "HAVING", "ORDER", "LIMIT", "OFFSET", "UNION", "WINDOW",
                ],
            )
            .unwrap_or(nodes.len());
            scope(nodes.get(from + 1..end).unwrap_or_default(), tables, each)
        }
        None => Vec::new(),
    };
    let mut items = nodes.get(start + 1..end).unwrap_or_default();
    if items
        .first()
        .is_some_and(|n| n.is("DISTINCT") || n.is("ALL"))
    {
        items = items.get(1..).unwrap_or_default();
    }
    named(items, &scope, tables, each)
}

/// The first of `words` at the top of `nodes` from `from`.
fn top(nodes: &[Node], from: usize, words: &[&str]) -> Option<usize> {
    nodes
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, n)| words.iter().any(|w| n.is(w)) || n.is_op(";"))
        .map(|(at, _)| at)
}

/// What each name in a `FROM` clause stands for.
fn scope(from: &[Node], tables: &Tables, each: &[(String, usize)]) -> Vec<(String, Scoped)> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut expecting = true;
    while let Some(node) = from.get(at) {
        if node.is("JOIN") || node.is_op(",") {
            expecting = true;
            at += 1;
            continue;
        }
        if !expecting {
            at += 1;
            continue;
        }
        let (scoped, used) = match node {
            Node::Tok {
                tok: Tok::Quoted(name),
                ..
            } => (Some((name.clone(), Scoped::Table(name.clone()))), 1),
            Node::Tok {
                tok: Tok::Word(word),
                ..
            } if word == "json_each" => (None, 2),
            Node::Tok {
                tok: Tok::Word(word),
                ..
            } if is_keyword(word) => {
                at += 1;
                continue;
            }
            Node::Tok {
                tok: Tok::Word(word),
                ..
            } => (Some((word.clone(), Scoped::Table(word.clone()))), 1),
            Node::Group { inner, .. } => (
                Some((String::new(), Scoped::Sub(select(inner, tables, each)))),
                1,
            ),
            _ => (None, 1),
        };
        at += used;
        if from.get(at).is_some_and(|n| n.is("AS")) {
            at += 1;
        }
        let alias = match from.get(at).and_then(Node::as_tok) {
            Some(Tok::Quoted(alias)) => Some(alias.clone()),
            Some(Tok::Word(alias)) if !is_keyword(alias) => Some(alias.clone()),
            _ => None,
        };
        if alias.is_some() {
            at += 1;
        }
        match (scoped, alias) {
            (Some((_, scoped)), Some(alias)) => out.push((alias, scoped)),
            (Some((name, scoped)), None) => out.push((name, scoped)),
            (None, Some(alias)) => {
                if let Some((_, param)) = each.iter().find(|(name, _)| *name == alias) {
                    out.push((alias, Scoped::Each(*param)));
                }
            }
            (None, None) => {}
        }
        expecting = false;
    }
    out
}

fn is_keyword(word: &str) -> bool {
    [
        "ON", "AND", "OR", "NOT", "LEFT", "RIGHT", "INNER", "OUTER", "CROSS", "FULL", "NATURAL",
        "USING", "AS", "IS", "NULL", "IN", "WHERE",
    ]
    .iter()
    .any(|k| word.eq_ignore_ascii_case(k))
}

/// Each item of a select list or a `RETURNING` with the name it gives.
fn named(
    items: &[Node],
    scope: &[(String, Scoped)],
    tables: &Tables,
    each: &[(String, usize)],
) -> Vec<(Option<String>, Source)> {
    let mut out = Vec::new();
    for item in items.split(|n| n.is_op(",")) {
        let item: Vec<&Node> = item
            .iter()
            .filter(|n| !matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()))
            .collect();
        // `*`, every column of everything in scope.
        if let [star] = item.as_slice()
            && star.is_op("*")
        {
            for (_, scoped) in scope {
                expand(scoped, tables, &mut out);
            }
            continue;
        }
        if let [table, dot, star] = item.as_slice()
            && dot.is_op(".")
            && star.is_op("*")
            && let Some(name) = name_of(table)
        {
            if let Some((_, scoped)) = scope.iter().find(|(alias, _)| *alias == name) {
                expand(scoped, tables, &mut out);
            }
            continue;
        }
        let (expression, name) = match item.as_slice() {
            [rest @ .., as_word, alias] if as_word.is("AS") => (rest.to_vec(), name_of(alias)),
            _ => {
                let name = match item.as_slice() {
                    [.., dot, column] if dot.is_op(".") => name_of(column),
                    [column] => name_of(column),
                    _ => None,
                };
                (item.clone(), name)
            }
        };
        out.push((name, typed(&expression, scope, tables, each)));
    }
    out
}

fn expand(scoped: &Scoped, tables: &Tables, out: &mut Vec<(Option<String>, Source)>) {
    match scoped {
        Scoped::Table(table) => {
            if let Some(table) = tables.table(table) {
                for column in &table.columns {
                    out.push((Some(column.name.clone()), Source::Type(column.ty)));
                }
                if table.versioned {
                    out.push((Some(super::VERSION.into()), Source::Type(SqlType::Int8)));
                }
            }
        }
        Scoped::Each(param) => {
            out.push((Some("key".into()), Source::Unknown));
            out.push((Some("value".into()), Source::Element(*param)));
        }
        Scoped::Sub(columns) => out.extend(columns.iter().cloned()),
    }
}

fn name_of(node: &Node) -> Option<String> {
    match node.as_tok()? {
        Tok::Quoted(name) | Tok::Word(name) => Some(name.clone()),
        _ => None,
    }
}

/// The type an expression gives.
fn typed(
    expression: &[&Node],
    scope: &[(String, Scoped)],
    tables: &Tables,
    each: &[(String, usize)],
) -> Source {
    // A test, whatever it tests, is a boolean.
    let tests = expression.iter().any(|n| {
        matches!(n.as_tok(), Some(Tok::Op(op)) if matches!(op.as_str(), "=" | "<>" | "!=" | "<" | ">" | "<=" | ">="))
            || ["IS", "IN", "LIKE", "GLOB", "NOT", "AND", "OR", "EXISTS", "BETWEEN"]
                .iter()
                .any(|w| n.is(w))
    });
    // A `CASE` gives what its first branch gives.
    if expression.first().is_some_and(|n| n.is("CASE")) {
        let then = expression.iter().position(|n| n.is("THEN"));
        let end = expression
            .iter()
            .enumerate()
            .skip(then.unwrap_or(0) + 1)
            .find(|(_, n)| n.is("WHEN") || n.is("ELSE") || n.is("END"))
            .map(|(at, _)| at);
        return match (then, end) {
            (Some(then), Some(end)) => typed(
                expression.get(then + 1..end).unwrap_or_default(),
                scope,
                tables,
                each,
            ),
            _ => Source::Unknown,
        };
    }
    if tests {
        return Source::Type(SqlType::Bool);
    }
    if expression.iter().any(|n| n.is_op("||")) {
        return Source::Type(SqlType::Text);
    }
    // Arithmetic gives its first operand's type.
    if let Some(at) = expression
        .iter()
        .position(|n| ["+", "-", "*", "/", "%"].iter().any(|op| n.is_op(op)))
        && at > 0
    {
        return typed(
            expression.get(..at).unwrap_or_default(),
            scope,
            tables,
            each,
        );
    }
    match expression {
        [node] => match node {
            Node::Tok { tok, .. } => match tok {
                Tok::Quoted(column) => column_in(None, column, scope, tables),
                Tok::Param(n) => Source::Param(*n),
                Tok::Num(number) if number.contains('.') => Source::Type(SqlType::Numeric),
                Tok::Num(_) => Source::Type(SqlType::Int4),
                Tok::Str(_) => Source::Type(SqlType::Text),
                Tok::Word(word)
                    if word.eq_ignore_ascii_case("true") || word.eq_ignore_ascii_case("false") =>
                {
                    Source::Type(SqlType::Bool)
                }
                Tok::Word(word) if !word.eq_ignore_ascii_case("null") => {
                    column_in(None, word, scope, tables)
                }
                _ => Source::Unknown,
            },
            Node::Group { inner, .. } => {
                if inner.iter().any(|n| n.is("SELECT")) {
                    select(inner, tables, each)
                        .into_iter()
                        .next()
                        .map_or(Source::Unknown, |(_, source)| source)
                } else {
                    let inner: Vec<&Node> = inner.iter().collect();
                    typed(&inner, scope, tables, each)
                }
            }
        },
        [table, dot, column] if dot.is_op(".") => match (name_of(table), name_of(column)) {
            (Some(table), Some(column)) => column_in(Some(&table), &column, scope, tables),
            _ => Source::Unknown,
        },
        [function, Node::Group { inner, .. }, ..] => {
            let Some(name) = name_of(function) else {
                return Source::Unknown;
            };
            let first: Vec<&Node> = inner
                .split(|n| n.is_op(","))
                .next()
                .unwrap_or_default()
                .iter()
                .collect();
            match name.to_ascii_lowercase().as_str() {
                "count" | "row_number" => Source::Type(SqlType::Int8),
                "length" | "instr" => Source::Type(SqlType::Int4),
                "cast" => {
                    if inner.iter().any(|n| n.is("TEXT")) {
                        Source::Type(SqlType::Text)
                    } else {
                        Source::Type(SqlType::Int8)
                    }
                }
                "min" | "max" | "coalesce" | "nullif" | "ifnull" | "abs" | "round" => {
                    typed(&first, scope, tables, each)
                }
                "lower" | "upper" | "substr" | "replace" | "trim" | "group_concat" | "hex"
                | "typeof" => Source::Type(SqlType::Text),
                "json_object" | "json_array" | "json_group_array" | "json" => {
                    Source::Type(SqlType::Json)
                }
                "strftime" => Source::Type(SqlType::Timestamp),
                _ => Source::Unknown,
            }
        }
        _ => Source::Unknown,
    }
}

/// The type of column `column`, of the table `table` names or of whatever
/// in scope has it.
fn column_in(
    table: Option<&str>,
    column: &str,
    scope: &[(String, Scoped)],
    tables: &Tables,
) -> Source {
    for (alias, scoped) in scope {
        if table.is_some_and(|table| table != alias) {
            continue;
        }
        let found = match scoped {
            Scoped::Table(name) => tables
                .table(name)
                .and_then(|t| t.column(column))
                .map(Source::Type),
            Scoped::Each(param) if column == "value" => Some(Source::Element(*param)),
            Scoped::Each(_) => None,
            Scoped::Sub(columns) => columns
                .iter()
                .find(|(name, _)| name.as_deref() == Some(column))
                .map(|(_, source)| source.clone()),
        };
        if let Some(found) = found {
            return found;
        }
    }
    Source::Unknown
}
