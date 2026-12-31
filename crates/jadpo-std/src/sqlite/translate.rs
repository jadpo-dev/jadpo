//! PostgreSQL's text, as Jadpo writes it, rewritten for SQLite.
//!
//! What changes, each where it is written:
//!
//! - a parameter `$3` is `?3`, so the values bind in the same order;
//! - a cast to text or a whole number is SQLite's `CAST(… AS TEXT)` or
//!   `CAST(… AS INTEGER)`, and any other is left out, since a D1 column
//!   holds a value in the form its type is written in ([`super::value`]);
//! - `xmin`, PostgreSQL's row version, is the table's own
//!   [`super::VERSION`], which an `UPDATE` of an entity's table moves on;
//! - `= ANY($1)` and `<> ALL($1)` test the parameter's JSON array, and
//!   `unnest($1) AS "key"("id")` reads it, through `json_each`;
//! - an include's `CROSS JOIN LATERAL`, the first few related records of
//!   each key, is a join on the related records numbered within each key
//!   by `row_number()`, since SQLite has no lateral join, and one that
//!   only filters a table by the row before it, as an identity's user is
//!   found beside its session, is a join whose `ON` holds those terms;
//! - `IS [NOT] DISTINCT FROM` is `IS [NOT]`, `now()` the time as D1 holds
//!   an instant, `greatest` and `least` SQLite's `max` and `min`, and
//!   `ON CONFLICT ON CONSTRAINT` names the constraint's columns;
//! - `extract(epoch FROM x)` is the seconds `julianday` counts to `x`, or
//!   between two instants for `x` a difference (chunk Q20c);
//! - a write's `RETURNING` names the table it writes, never its alias,
//!   which is all SQLite reads there;
//! - a row lock (`FOR UPDATE`) and `LOCK TABLE` are left out: D1 runs one
//!   statement at a time;
//! - `session_user`, the role PostgreSQL authenticated, which an
//!   operator's log row holds, is `'d1'`: D1 has no roles (chunk Q20d);
//! - `cardinality` of an array parameter is `json_array_length`,
//!   `jsonb_set(x, '{a}', to_jsonb(v))` is `json_set(x, '$.a', v)`, and
//!   `x #- ARRAY['a', b]` is `json_remove` of that path (chunk Q20d).
//!
//! Anything else PostgreSQL has and SQLite doesn't is refused, naming it:
//! a function this module doesn't know, `ILIKE` and the regular expression
//! operators, `DISTINCT ON`, intervals, arrays written out, and a common
//! table expression that writes.

#[cfg(test)]
use super::Source;
use super::lex::{self, Node, Tok};
use super::{Apart, Statement, Tables, Untranslatable, VERSION};

/// Functions SQLite has, which mean what they mean in PostgreSQL for the
/// values Jadpo gives them.
const FUNCTIONS: [&str; 35] = [
    "pragma_table_info",
    "count",
    "sum",
    "min",
    "max",
    "avg",
    "total",
    "coalesce",
    "nullif",
    "ifnull",
    "lower",
    "upper",
    "abs",
    "length",
    "substr",
    "replace",
    "trim",
    "instr",
    "json_each",
    "json_extract",
    "json_object",
    "json_array",
    "json_group_array",
    "json",
    "row_number",
    "strftime",
    "julianday",
    "typeof",
    "group_concat",
    "hex",
    "random",
    "round",
    "json_set",
    "json_remove",
    "json_quote",
];

/// Keywords a bracket may follow without being a function's arguments.
const BEFORE_A_BRACKET: [&str; 40] = [
    "IN",
    "EXISTS",
    "VALUES",
    "AS",
    "ON",
    "AND",
    "OR",
    "NOT",
    "FROM",
    "JOIN",
    "WHERE",
    "SELECT",
    "OVER",
    "FILTER",
    "USING",
    "INTO",
    "TABLE",
    "SET",
    "BY",
    "WHEN",
    "THEN",
    "ELSE",
    "CASE",
    "RETURNING",
    "LIMIT",
    "OFFSET",
    "HAVING",
    "IS",
    "ALL",
    "ANY",
    "CONFLICT",
    "REFERENCES",
    "CHECK",
    "KEY",
    "UNIQUE",
    "WITH",
    "BETWEEN",
    "DO",
    "END",
    "DISTINCT",
];

/// `sql`, PostgreSQL's text as Jadpo writes it, for SQLite, reading
/// `tables` for the columns it gives back and names.
pub fn translate(sql: &str, tables: &Tables) -> Result<Statement, Untranslatable> {
    if let Some(apart) = apart(sql, tables) {
        return apart;
    }
    let mut nodes = lex::parse(sql)?;
    // A table lock, or a session setting, has nothing to do on D1.
    let first = nodes
        .iter()
        .find(|node| !matches!(node, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()));
    if first.is_some_and(|node| node.is("LOCK")) {
        return Ok(Statement {
            sql: String::new(),
            columns: Vec::new(),
            writes: None,
            preview: None,
            apart: None,
        });
    }
    if first.is_some_and(|node| node.is("SET")) {
        return Err(refused("a session setting (`SET`)"));
    }
    let mut renames: Vec<Rename> = Vec::new();
    let mut each: Vec<(String, usize)> = Vec::new();
    rewrite(&mut nodes, &mut renames, &mut each)?;
    rename(&mut nodes, &renames);
    let writes = statement_writes(&nodes);
    if let Some(table) = &writes {
        on_constraint(&mut nodes, tables, table)?;
        if tables.table(table).is_some_and(|t| t.versioned) {
            bump_version(&mut nodes);
        }
        insert_select_where(&mut nodes);
    }
    let columns = super::columns::of(&nodes, tables, &each, writes.as_deref());
    let preview = writes
        .as_deref()
        .map(|table| super::preview::preview(&nodes, tables, table));
    // Once its columns are known, which read the alias.
    if let Some(table) = &writes {
        returning_by_name(&mut nodes, table);
    }
    Ok(Statement {
        sql: lex::write(&nodes).trim_end().to_string(),
        columns,
        writes,
        preview,
        apart: None,
    })
}

/// A write's `RETURNING` reads the table it writes by its name, which is
/// all SQLite knows it by there, never its alias: `UPDATE "t" AS "a" …
/// RETURNING "a"."id"` returns `"t"."id"`, in its subqueries too.
fn returning_by_name(nodes: &mut [Node], table: &str) {
    let Some(at) = nodes
        .iter()
        .position(|n| matches!(n.as_tok(), Some(Tok::Quoted(name)) if name == table))
    else {
        return;
    };
    let alias = match (nodes.get(at + 1), nodes.get(at + 2)) {
        (
            Some(word),
            Some(Node::Tok {
                tok: Tok::Quoted(alias),
                ..
            }),
        ) if word.is("AS") => alias.clone(),
        _ => return,
    };
    if let Some(from) = nodes.iter().position(|n| n.is("RETURNING"))
        && let Some(returning) = nodes.get_mut(from..)
    {
        requalify(returning, &alias, table);
    }
}

/// `"alias".` as `"table".` throughout `nodes`.
fn requalify(nodes: &mut [Node], alias: &str, table: &str) {
    for at in 0..nodes.len() {
        let dotted = nodes.get(at + 1).is_some_and(|n| n.is_op("."));
        match nodes.get_mut(at) {
            Some(Node::Tok {
                tok: Tok::Quoted(name),
                ..
            }) if dotted && name == alias => *name = table.to_string(),
            Some(Node::Group { inner, .. }) => requalify(inner, alias, table),
            _ => {}
        }
    }
}

fn refused(what: &str) -> Untranslatable {
    Untranslatable(format!("{what} has no SQLite form yet"))
}

/// A column of a set `json_each` reads, renamed: `"key"."id"` is
/// `"key"."value"`.
struct Rename {
    alias: String,
    from: String,
    /// The set it is read from, when another than `alias`: the second
    /// and later arrays of an `unnest` of several.
    to: Option<String>,
}

/// Every rewrite but the statement's own, in `nodes` and every group in
/// them; `each` gathers each `json_each` alias and the parameter it reads.
fn rewrite(
    nodes: &mut Vec<Node>,
    renames: &mut Vec<Rename>,
    each: &mut Vec<(String, usize)>,
) -> Result<(), Untranslatable> {
    delete_paths(nodes)?;
    refuse_unknown(nodes)?;
    lateral(nodes, renames, each)?;
    unnest(nodes, renames, each)?;
    casts(nodes)?;
    any_all(nodes);
    distinct_from(nodes);
    locks(nodes);
    collate(nodes);
    let mut at = 0;
    while at < nodes.len() {
        // A function: renamed, or refused when SQLite has none.
        let call = match (nodes.get(at), nodes.get(at + 1)) {
            (
                Some(Node::Tok {
                    tok: Tok::Word(name),
                    ..
                }),
                Some(Node::Group { .. }),
            ) if is_function(nodes, at, name) => Some(name.to_ascii_lowercase()),
            _ => None,
        };
        if let Some(name) = call {
            match name.as_str() {
                "now" => {
                    let pre = nodes
                        .get(at)
                        .map(|n| n.pre().to_string())
                        .unwrap_or_default();
                    let replacement = vec![
                        Node::Tok {
                            pre,
                            tok: Tok::Word("strftime".into()),
                        },
                        Node::Group {
                            pre: String::new(),
                            inner: vec![
                                Node::bare(Tok::Str("'%Y-%m-%dT%H:%M:%fZ'".into())),
                                Node::bare(Tok::Op(",".into())),
                                Node::tok(Tok::Str("'now'".into())),
                            ],
                            close: String::new(),
                        },
                    ];
                    nodes.splice(at..at + 2, replacement);
                }
                // Whether a table exists: SQLite's schema names it.
                "to_regclass" => {
                    let Some(Node::Group { inner, .. }) = nodes.get(at + 1).cloned() else {
                        return Err(refused("`to_regclass` without its argument"));
                    };
                    let pre = nodes
                        .get(at)
                        .map(|n| n.pre().to_string())
                        .unwrap_or_default();
                    let mut name = inner;
                    if let Some(first) = name.first_mut() {
                        first.set_pre(" ");
                    }
                    let mut lookup = vec![
                        Node::bare(Tok::Word("SELECT".into())),
                        Node::tok(Tok::Quoted("name".into())),
                        Node::word("FROM"),
                        Node::word("sqlite_master"),
                        Node::word("WHERE"),
                        Node::tok(Tok::Quoted("name".into())),
                        Node::tok(Tok::Op("=".into())),
                    ];
                    lookup.extend(name);
                    nodes.splice(
                        at..at + 2,
                        [Node::Group {
                            pre,
                            inner: lookup,
                            close: String::new(),
                        }],
                    );
                }
                // Seconds since 1970, or between two instants: an instant
                // on D1 is ISO text, which `julianday` reads.
                "extract" => {
                    let Some(Node::Group { inner, .. }) = nodes.get(at + 1).cloned() else {
                        return Err(refused("`extract` without its argument"));
                    };
                    let pre = nodes
                        .get(at)
                        .map(|n| n.pre().to_string())
                        .unwrap_or_default();
                    nodes.splice(at..at + 2, [epoch(&inner, pre)?]);
                }
                "jsonb_set" => {
                    let Some(Node::Group { inner, .. }) = nodes.get_mut(at + 1) else {
                        return Err(refused("`jsonb_set` without its arguments"));
                    };
                    json_set(inner)?;
                    if let Some(Node::Tok { tok, .. }) = nodes.get_mut(at) {
                        *tok = Tok::Word("json_set".into());
                    }
                }
                "greatest" | "least" | "char_length" | "jsonb_build_object" | "cardinality" => {
                    let to = match name.as_str() {
                        "greatest" => "max",
                        "least" => "min",
                        "char_length" => "length",
                        "cardinality" => "json_array_length",
                        _ => "json_object",
                    };
                    if let Some(Node::Tok { tok, .. }) = nodes.get_mut(at) {
                        *tok = Tok::Word(to.into());
                    }
                }
                // The words of a text split on spaces, as a narrowed
                // token's scopes are (area 9, "Scopes"; chunk Q20e): a
                // JSON array, which `json_each` reads.
                "string_to_array" => {
                    let Some(Node::Group { inner, .. }) = nodes.get(at + 1).cloned() else {
                        return Err(refused("`string_to_array` without its arguments"));
                    };
                    let pre = nodes
                        .get(at)
                        .map(|n| n.pre().to_string())
                        .unwrap_or_default();
                    nodes.splice(at..at + 2, [words_of(inner, pre)?]);
                }
                known if FUNCTIONS.contains(&known) => {}
                other => return Err(refused(&format!("the function `{other}`"))),
            }
        }
        if let Some(Node::Tok { tok, .. }) = nodes.get_mut(at)
            && matches!(tok, Tok::Quoted(name) | Tok::Word(name) if name == "xmin")
        {
            *tok = Tok::Quoted(VERSION.into());
        }
        // The role a statement runs as: D1 has none.
        if let Some(Node::Tok { tok, .. }) = nodes.get_mut(at)
            && tok.is("session_user")
        {
            *tok = Tok::Str(format!("'{D1_ROLE}'"));
        }
        if let Some(Node::Group { inner, .. }) = nodes.get_mut(at) {
            rewrite(inner, renames, each)?;
        }
        at += 1;
    }
    Ok(())
}

/// What an operator's log row holds as the role on D1, which has no
/// roles: PostgreSQL's `session_user` (chunk Q20d).
pub const D1_ROLE: &str = "d1";

/// `jsonb_set`'s arguments, `x, '{a,b}', to_jsonb(v)`, as `json_set`'s:
/// `x, '$.a.b', v`.
fn json_set(args: &mut Vec<Node>) -> Result<(), Untranslatable> {
    let commas: Vec<usize> = args
        .iter()
        .enumerate()
        .filter(|(_, n)| n.is_op(","))
        .map(|(at, _)| at)
        .collect();
    let [first, second] = commas.as_slice() else {
        return Err(refused("`jsonb_set` with other than three arguments"));
    };
    let path = args
        .get(first + 1..*second)
        .unwrap_or_default()
        .iter()
        .filter(|n| !matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()))
        .collect::<Vec<_>>();
    let labels = match path.as_slice() {
        [
            Node::Tok {
                tok: Tok::Str(text),
                ..
            },
        ] => text
            .trim_matches('\'')
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
            .map(|t| {
                t.split(',')
                    .map(str::trim)
                    .map(String::from)
                    .collect::<Vec<_>>()
            }),
        _ => None,
    };
    let Some(labels) = labels.filter(|labels| {
        labels.iter().all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    }) else {
        return Err(refused("`jsonb_set` of a path other than plain names"));
    };
    let value: Vec<Node> = args.get(second + 1..).unwrap_or_default().to_vec();
    let value = match value.as_slice() {
        [
            Node::Tok {
                pre,
                tok: Tok::Word(word),
            },
            Node::Group { inner, .. },
        ] if word.eq_ignore_ascii_case("to_jsonb") => {
            let mut inner = inner.clone();
            if let Some(first) = inner.first_mut() {
                first.set_pre(pre);
            }
            inner
        }
        _ => return Err(refused("`jsonb_set` of a value other than `to_jsonb`'s")),
    };
    let mut out: Vec<Node> = args.get(..=*first).unwrap_or_default().to_vec();
    out.push(Node::tok(Tok::Str(format!("'$.{}'", labels.join(".")))));
    out.push(Node::bare(Tok::Op(",".into())));
    out.extend(value);
    *args = out;
    Ok(())
}

/// `x #- ARRAY['a', b]`, `x` without the value at that path, as
/// `json_remove(x, '$' || '.' || json_quote('a') || '.' || json_quote(b))`:
/// each label quoted, so any text names one (chunk Q20d).
fn delete_paths(nodes: &mut Vec<Node>) -> Result<(), Untranslatable> {
    while let Some(at) = nodes.iter().position(|n| n.is_op("#-")) {
        if !nodes.get(at + 1).is_some_and(|n| n.is("ARRAY"))
            || !nodes.get(at + 2).is_some_and(|n| n.is_op("["))
        {
            return Err(refused("the operator `#-` without an array written out"));
        }
        let Some(close) = nodes
            .iter()
            .skip(at + 3)
            .position(|n| n.is_op("]"))
            .map(|found| found + at + 3)
        else {
            return Err(refused("an array written out with no `]`"));
        };
        let start = operand_start(nodes, at);
        let mut target: Vec<Node> = nodes.get(start..at).unwrap_or_default().to_vec();
        let pre = target
            .first()
            .map(|n| n.pre().to_string())
            .unwrap_or_default();
        if let Some(first) = target.first_mut() {
            first.set_pre("");
        }
        let items: Vec<Node> = nodes.get(at + 3..close).unwrap_or_default().to_vec();
        let mut path = vec![Node::bare(Tok::Str("'$'".into()))];
        for label in items.split(|n| n.is_op(",")) {
            let mut label = label.to_vec();
            if let Some(first) = label.first_mut() {
                first.set_pre("");
            }
            path.push(Node::tok(Tok::Op("||".into())));
            path.push(Node::tok(Tok::Str("'.'".into())));
            path.push(Node::tok(Tok::Op("||".into())));
            path.push(Node::tok(Tok::Word("json_quote".into())));
            path.push(Node::Group {
                pre: String::new(),
                inner: label,
                close: String::new(),
            });
        }
        let mut inner = target;
        inner.push(Node::bare(Tok::Op(",".into())));
        if let Some(first) = path.first_mut() {
            first.set_pre(" ");
        }
        inner.extend(path);
        nodes.splice(
            start..=close,
            [
                Node::Tok {
                    pre,
                    tok: Tok::Word("json_remove".into()),
                },
                Node::Group {
                    pre: String::new(),
                    inner,
                    close: String::new(),
                },
            ],
        );
    }
    Ok(())
}

/// `extract(epoch FROM x)`, the seconds from 1970 to instant `x`, as
/// `((julianday(x) - 2440587.5) * 86400.0)`; and `extract(epoch FROM a -
/// b)`, the seconds between two instants, as `((julianday(a) -
/// julianday(b)) * 86400.0)`, since SQLite subtracts no instants. Its
/// fields other than `epoch` are refused.
fn epoch(inner: &[Node], pre: String) -> Result<Node, Untranslatable> {
    let mut parts = inner
        .iter()
        .filter(|n| !matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()));
    let (Some(field), Some(from)) = (parts.next(), parts.next()) else {
        return Err(refused("`extract` without its argument"));
    };
    if !field.is("epoch") || !from.is("FROM") {
        return Err(refused("`extract` of anything but `epoch`"));
    }
    let mut operand: Vec<Node> = parts.cloned().collect();
    // `(a - b)`, its brackets left out.
    if let [Node::Group { inner, .. }] = operand.as_slice() {
        operand = inner.clone();
    }
    let minus: Vec<usize> = operand
        .iter()
        .enumerate()
        .filter(|(_, n)| n.is_op("-"))
        .map(|(at, _)| at)
        .collect();
    let julianday = |mut of: Vec<Node>, pre: &str| {
        if let Some(first) = of.first_mut() {
            first.set_pre("");
        }
        vec![
            Node::Tok {
                pre: pre.to_string(),
                tok: Tok::Word("julianday".into()),
            },
            Node::Group {
                pre: String::new(),
                inner: of,
                close: String::new(),
            },
        ]
    };
    let mut seconds = match minus.as_slice() {
        [at] => {
            let mut from = julianday(operand.get(..*at).unwrap_or_default().to_vec(), "");
            from.push(Node::tok(Tok::Op("-".into())));
            from.extend(julianday(
                operand.get(at + 1..).unwrap_or_default().to_vec(),
                " ",
            ));
            from
        }
        [] => {
            let mut from = julianday(operand, "");
            from.push(Node::tok(Tok::Op("-".into())));
            from.push(Node::tok(Tok::Num("2440587.5".into())));
            from
        }
        _ => return Err(refused("`extract` of more than one difference")),
    };
    seconds = vec![
        Node::Group {
            pre: String::new(),
            inner: seconds,
            close: String::new(),
        },
        Node::tok(Tok::Op("*".into())),
        Node::tok(Tok::Num("86400.0".into())),
    ];
    Ok(Node::Group {
        pre,
        inner: seconds,
        close: String::new(),
    })
}

/// Whether the word at `at`, followed by a bracket, names a function
/// rather than a table or a keyword.
fn is_function(nodes: &[Node], at: usize, name: &str) -> bool {
    if BEFORE_A_BRACKET
        .iter()
        .any(|keyword| name.eq_ignore_ascii_case(keyword))
    {
        return false;
    }
    if name.eq_ignore_ascii_case("CAST") {
        return false;
    }
    // A table's name: `INSERT INTO t (…)`, `CREATE TABLE t (…)`, and
    // the alias it is written under, `INSERT INTO t AS a (…)`.
    let before = at.checked_sub(1).and_then(|b| nodes.get(b));
    let aliased = before.is_some_and(|node| node.is("AS"))
        && at
            .checked_sub(3)
            .and_then(|b| nodes.get(b))
            .is_some_and(|node| node.is("INTO"));
    !aliased
        && !before.is_some_and(|node| {
            ["INTO", "TABLE", "EXISTS", "REFERENCES", "ON", "UPDATE"]
                .iter()
                .any(|keyword| node.is(keyword))
        })
}

/// What SQLite has no form of, refused before anything else is rewritten.
fn refuse_unknown(nodes: &[Node]) -> Result<(), Untranslatable> {
    for (at, node) in nodes.iter().enumerate() {
        let Some(tok) = node.as_tok() else { continue };
        let next = nodes.get(at + 1);
        match tok {
            Tok::Word(word) => {
                let upper = word.to_ascii_uppercase();
                match upper.as_str() {
                    "ILIKE" | "SIMILAR" => return Err(refused(&format!("`{upper}`"))),
                    "INTERVAL" => return Err(refused("an interval")),
                    "ARRAY" => return Err(refused("an array written out")),
                    "DISTINCT" if next.is_some_and(|n| n.is("ON")) => {
                        return Err(refused("`DISTINCT ON`"));
                    }
                    _ => {}
                }
            }
            // `::uuid[]`, a cast to an array, which `casts` leaves out.
            Tok::Op(op)
                if (op == "["
                    && next.is_some_and(|n| n.is_op("]"))
                    && cast_type_before(nodes, at))
                    || (op == "]"
                        && at
                            .checked_sub(1)
                            .and_then(|b| nodes.get(b))
                            .is_some_and(|n| n.is_op("["))
                        && cast_type_before(nodes, at - 1)) => {}
            Tok::Op(op)
                if matches!(
                    op.as_str(),
                    "~" | "~*"
                        | "!~"
                        | "@@"
                        | "<->"
                        | "@>"
                        | "<@"
                        | "&&"
                        | "#>"
                        | "#>>"
                        | "?"
                        | "["
                        | "]"
                ) =>
            {
                return Err(refused(&format!("the operator `{op}`")));
            }
            _ => {}
        }
    }
    // A common table expression that writes: `WITH x AS (UPDATE …)`.
    if nodes.first().is_some_and(|n| n.is("WITH")) {
        for (at, node) in nodes.iter().enumerate() {
            if node.is("AS")
                && let Some(Node::Group { inner, .. }) = nodes.get(at + 1)
                && inner
                    .iter()
                    .find(|n| !n.pre().is_empty() || n.as_tok().is_some())
                    .is_some_and(|n| n.is("INSERT") || n.is("UPDATE") || n.is("DELETE"))
            {
                return Err(refused("a common table expression that writes"));
            }
        }
    }
    if nodes.first().is_some_and(|n| n.is("DELETE")) && nodes.iter().any(|n| n.is("USING")) {
        return Err(refused("`DELETE … USING`"));
    }
    Ok(())
}

/// Whether the word before `at` is a cast's type: `::uuid` before `[`.
fn cast_type_before(nodes: &[Node], at: usize) -> bool {
    at >= 2
        && matches!(
            nodes.get(at - 1),
            Some(Node::Tok {
                tok: Tok::Word(_),
                ..
            })
        )
        && nodes.get(at - 2).is_some_and(|n| n.is_op("::"))
}

/// `x::type`: `CAST(x AS TEXT)` or `CAST(x AS INTEGER)` for text and whole
/// numbers, and `x` for anything else, which a D1 column already holds in
/// its type's form.
fn casts(nodes: &mut Vec<Node>) -> Result<(), Untranslatable> {
    while let Some(at) = nodes.iter().position(|node| node.is_op("::")) {
        // The type's words, its modifier and `[]`.
        let mut end = at + 1;
        let mut words: Vec<String> = Vec::new();
        while let Some(Node::Tok {
            tok: Tok::Word(word),
            ..
        }) = nodes.get(end)
        {
            let lower = word.to_ascii_lowercase();
            let takes_more = words.is_empty()
                || matches!(
                    (words.last().map(String::as_str), lower.as_str()),
                    (Some("double"), "precision")
                        | (Some("character"), "varying")
                        | (Some("timestamp" | "time"), "with" | "without")
                        | (Some("with" | "without"), "time")
                        | (Some("time"), "zone")
                );
            if !takes_more {
                break;
            }
            words.push(lower);
            end += 1;
        }
        if words.is_empty() {
            return Err(refused("a cast to a quoted type"));
        }
        if matches!(nodes.get(end), Some(Node::Group { .. })) {
            end += 1;
        }
        let mut ty = words.join(" ");
        // An array of the type, which a D1 column holds as JSON text.
        if nodes.get(end).is_some_and(|n| n.is_op("["))
            && nodes.get(end + 1).is_some_and(|n| n.is_op("]"))
        {
            end += 2;
            ty.push_str("[]");
        }
        if ty.ends_with("vector") || ty == "halfvec" || ty.starts_with("geo") {
            return Err(refused(&format!("a cast to `{ty}`")));
        }
        let target = match ty.as_str() {
            "text" | "varchar" | "character varying" => Some("TEXT"),
            "int" | "int2" | "int4" | "int8" | "integer" | "bigint" | "smallint" => Some("INTEGER"),
            _ => None,
        };
        nodes.drain(at..end);
        if let Some(target) = target {
            let start = operand_start(nodes, at);
            let operand: Vec<Node> = nodes.drain(start..at).collect();
            let pre = operand
                .first()
                .map(|n| n.pre().to_string())
                .unwrap_or_default();
            let mut inner = operand;
            if let Some(first) = inner.first_mut() {
                first.set_pre("");
            }
            inner.push(Node::word("AS"));
            inner.push(Node::word(target));
            nodes.splice(
                start..start,
                [
                    Node::Tok {
                        pre,
                        tok: Tok::Word("CAST".into()),
                    },
                    Node::Group {
                        pre: String::new(),
                        inner,
                        close: String::new(),
                    },
                ],
            );
        }
    }
    Ok(())
}

/// Where the operand that ends just before `end` starts: a bracket with
/// the function before it, or a name with its table's before it.
fn operand_start(nodes: &[Node], end: usize) -> usize {
    let Some(last) = end.checked_sub(1) else {
        return end;
    };
    match nodes.get(last) {
        Some(Node::Group { .. }) => match last.checked_sub(1).and_then(|b| nodes.get(b)) {
            Some(Node::Tok {
                tok: Tok::Word(name),
                ..
            }) if is_function(nodes, last - 1, name) || name.eq_ignore_ascii_case("CAST") => {
                last - 1
            }
            _ => last,
        },
        Some(Node::Tok {
            tok: Tok::Quoted(_) | Tok::Word(_),
            ..
        }) if last >= 2
            && nodes.get(last - 1).is_some_and(|n| n.is_op("."))
            && matches!(
                nodes.get(last - 2),
                Some(Node::Tok {
                    tok: Tok::Quoted(_) | Tok::Word(_),
                    ..
                })
            ) =>
        {
            last - 2
        }
        _ => last,
    }
}

/// `x = ANY(a)` is `x IN (SELECT "value" FROM json_each(a))`, and
/// `x <> ALL(a)` its `NOT IN`; a subquery stays one.
fn any_all(nodes: &mut Vec<Node>) {
    let mut at = 0;
    while at + 2 < nodes.len() {
        let negated = match (nodes.get(at), nodes.get(at + 1)) {
            (Some(op), Some(word)) if op.is_op("=") && word.is("ANY") => Some(false),
            (Some(op), Some(word)) if (op.is_op("<>") || op.is_op("!=")) && word.is("ALL") => {
                Some(true)
            }
            _ => None,
        };
        let Some(negated) = negated else {
            at += 1;
            continue;
        };
        let Some(Node::Group { inner, .. }) = nodes.get(at + 2).cloned() else {
            at += 1;
            continue;
        };
        let pre = nodes
            .get(at)
            .map(|n| n.pre().to_string())
            .unwrap_or_default();
        let subquery = inner
            .iter()
            .find(|n| n.as_tok().is_some() || matches!(n, Node::Group { .. }))
            .is_some_and(|n| n.is("SELECT"));
        let set = if subquery {
            inner
        } else {
            let mut set = vec![
                Node::bare(Tok::Word("SELECT".into())),
                Node::tok(Tok::Quoted("value".into())),
                Node::word("FROM"),
                Node::word("json_each"),
            ];
            let mut argument = inner;
            if let Some(first) = argument.first_mut() {
                first.set_pre("");
            }
            set.push(Node::Group {
                pre: String::new(),
                inner: argument,
                close: String::new(),
            });
            set
        };
        let mut replacement = Vec::new();
        if negated {
            replacement.push(Node::Tok {
                pre: pre.clone(),
                tok: Tok::Word("NOT".into()),
            });
            replacement.push(Node::word("IN"));
        } else {
            replacement.push(Node::Tok {
                pre,
                tok: Tok::Word("IN".into()),
            });
        }
        replacement.push(Node::group(set));
        let len = replacement.len();
        nodes.splice(at..at + 3, replacement);
        at += len;
    }
}

/// `IS NOT DISTINCT FROM` is SQLite's `IS`, and `IS DISTINCT FROM` its
/// `IS NOT`: both compare `NULL` as a value.
fn distinct_from(nodes: &mut Vec<Node>) {
    let mut at = 0;
    while at < nodes.len() {
        let is = nodes.get(at).is_some_and(|n| n.is("IS"));
        let not = nodes.get(at + 1).is_some_and(|n| n.is("NOT"));
        let skip = usize::from(not);
        if is
            && nodes.get(at + 1 + skip).is_some_and(|n| n.is("DISTINCT"))
            && nodes.get(at + 2 + skip).is_some_and(|n| n.is("FROM"))
        {
            let replacement = if not {
                Vec::new()
            } else {
                vec![Node::word("NOT")]
            };
            nodes.splice(at + 1..at + 3 + skip, replacement);
        }
        at += 1;
    }
}

/// A row lock, `FOR UPDATE [OF …] [SKIP LOCKED | NOWAIT]` or `FOR SHARE`,
/// left out.
fn locks(nodes: &mut Vec<Node>) {
    while let Some(at) = nodes.iter().enumerate().position(|(at, node)| {
        node.is("FOR")
            && nodes
                .get(at + 1)
                .is_some_and(|n| n.is("UPDATE") || n.is("SHARE") || n.is("NO") || n.is("KEY"))
    }) {
        let mut end = at + 1;
        while let Some(node) = nodes.get(end) {
            let keeps = [
                "UPDATE", "SHARE", "NO", "KEY", "OF", "NOWAIT", "SKIP", "LOCKED",
            ]
            .iter()
            .any(|word| node.is(word))
                || node.is_op(",")
                || matches!(
                    node,
                    Node::Tok {
                        tok: Tok::Quoted(_),
                        ..
                    }
                )
                || node.is_op(".");
            if !keeps {
                break;
            }
            end += 1;
        }
        nodes.drain(at..end);
    }
}

/// `COLLATE "C"`, bytewise, is SQLite's `BINARY`.
fn collate(nodes: &mut [Node]) {
    for at in 0..nodes.len() {
        if nodes.get(at).is_some_and(|n| n.is("COLLATE"))
            && let Some(Node::Tok { tok, .. }) = nodes.get_mut(at + 1)
            && matches!(tok, Tok::Quoted(name) if name == "C")
        {
            *tok = Tok::Word("BINARY".into());
        }
    }
}

/// `unnest(a) AS "key"("id")` reads `a`, a parameter's JSON array, through
/// `json_each(a) AS "key"`, its items `"key"."value"`. An `unnest` of
/// several arrays reads them side by side, each after the first joined to
/// it by position: `unnest(a, b) AS "o"("id", "event")` is `json_each(a)
/// AS "o" CROSS JOIN json_each(b) AS "o_2" ON "o_2"."key" = "o"."key"`, its
/// `"o"."event"` read as `"o_2"."value"`. A cast of a parameter to an
/// array is left out, as every cast to a type a column holds is.
fn unnest(
    nodes: &mut Vec<Node>,
    renames: &mut Vec<Rename>,
    each: &mut Vec<(String, usize)>,
) -> Result<(), Untranslatable> {
    while let Some(at) = nodes.iter().position(|n| n.is("unnest")) {
        let (
            Some(Node::Group {
                inner: argument, ..
            }),
            Some(as_word),
        ) = (nodes.get(at + 1), nodes.get(at + 2))
        else {
            return Err(refused("`unnest` without its argument"));
        };
        if !as_word.is("AS") {
            return Err(refused("`unnest` without an alias"));
        }
        let mut params = Vec::new();
        for part in argument.split(|n| n.is_op(",")) {
            let mut part = part.iter().filter(|n| !n.is_op(""));
            match (part.next(), part.next()) {
                (
                    Some(Node::Tok {
                        tok: Tok::Param(n), ..
                    }),
                    None,
                ) => params.push(*n),
                (
                    Some(Node::Tok {
                        tok: Tok::Param(n), ..
                    }),
                    Some(cast),
                ) if cast.is_op("::") => params.push(*n),
                _ => return Err(refused("`unnest` of anything but parameters")),
            }
        }
        let alias = match nodes.get(at + 3) {
            Some(Node::Tok {
                tok: Tok::Quoted(alias),
                ..
            }) => alias.clone(),
            _ => return Err(refused("`unnest` without a quoted alias")),
        };
        let columns: Vec<String> = match nodes.get(at + 4) {
            Some(Node::Group { inner, .. }) => {
                let mut columns = Vec::new();
                for part in inner.split(|n| n.is_op(",")) {
                    match part {
                        [
                            Node::Tok {
                                tok: Tok::Quoted(column),
                                ..
                            },
                        ] => columns.push(column.clone()),
                        _ => return Err(refused("`unnest` naming a column other than plainly")),
                    }
                }
                columns
            }
            _ => return Err(refused("`unnest` naming no column")),
        };
        if columns.len() != params.len() {
            return Err(refused(
                "`unnest` naming as many columns as it reads arrays",
            ));
        }
        let pre = nodes
            .get(at)
            .map(|n| n.pre().to_string())
            .unwrap_or_default();
        let each_of = |param: usize, pre: &str| {
            vec![
                Node::Tok {
                    pre: pre.to_string(),
                    tok: Tok::Word("json_each".into()),
                },
                Node::Group {
                    pre: String::new(),
                    inner: vec![Node::bare(Tok::Param(param))],
                    close: String::new(),
                },
            ]
        };
        let (Some(&first_param), Some(first_column)) = (params.first(), columns.first()) else {
            return Err(refused("`unnest` reading no array"));
        };
        let mut replacement = each_of(first_param, &pre);
        replacement.push(Node::word("AS"));
        replacement.push(Node::tok(Tok::Quoted(alias.clone())));
        renames.push(Rename {
            alias: alias.clone(),
            from: first_column.clone(),
            to: None,
        });
        each.push((alias.clone(), first_param));
        for (place, (param, column)) in params.iter().zip(&columns).enumerate().skip(1) {
            let other = format!("{alias}_{}", place + 1);
            // `CROSS` keeps them in this order. Left to choose, SQLite may
            // read every other array before the first, which is all that
            // pairs them, and so look at every item of each with every
            // item of all the others.
            replacement.push(Node::word("CROSS"));
            replacement.push(Node::word("JOIN"));
            replacement.extend(each_of(*param, " "));
            replacement.extend([
                Node::word("AS"),
                Node::tok(Tok::Quoted(other.clone())),
                Node::word("ON"),
                Node::tok(Tok::Quoted(other.clone())),
                Node::bare(Tok::Op(".".into())),
                Node::bare(Tok::Quoted("key".into())),
                Node::tok(Tok::Op("=".into())),
                Node::tok(Tok::Quoted(alias.clone())),
                Node::bare(Tok::Op(".".into())),
                Node::bare(Tok::Quoted("key".into())),
            ]);
            renames.push(Rename {
                alias: alias.clone(),
                from: column.clone(),
                to: Some(other.clone()),
            });
            each.push((other, *param));
        }
        nodes.splice(at..at + 5, replacement);
    }
    Ok(())
}

/// `"key"."id"` read as `"key"."value"`, for each set `json_each` reads,
/// or as `"key_2"."value"` for the second array of an `unnest` of several.
fn rename(nodes: &mut [Node], renames: &[Rename]) {
    for at in 0..nodes.len() {
        if let Some(Node::Group { inner, .. }) = nodes.get_mut(at) {
            rename(inner, renames);
            continue;
        }
        let found = match (nodes.get(at), nodes.get(at + 1), nodes.get(at + 2)) {
            (
                Some(Node::Tok {
                    tok: Tok::Quoted(alias),
                    ..
                }),
                Some(dot),
                Some(Node::Tok {
                    tok: Tok::Quoted(column),
                    ..
                }),
            ) if dot.is_op(".") => renames
                .iter()
                .find(|r| &r.alias == alias && &r.from == column)
                .map(|r| r.to.clone()),
            _ => None,
        };
        let Some(to) = found else { continue };
        if let Some(to) = to
            && let Some(Node::Tok { tok, .. }) = nodes.get_mut(at)
        {
            *tok = Tok::Quoted(to);
        }
        if let Some(Node::Tok { tok, .. }) = nodes.get_mut(at + 2) {
            *tok = Tok::Quoted("value".into());
        }
    }
}

/// An include's lateral join, the first records of each key:
///
/// ```text
/// FROM unnest($1) AS "key"("id")
/// CROSS JOIN LATERAL (
///   SELECT "owner_id", … FROM "todo" WHERE "owner_id" = "key"."id" AND …
///   ORDER BY … LIMIT 100
/// ) AS "row"
/// ```
///
/// is a join on the related records whose key is one of the parameter's,
/// numbered within each key in the include's order, the first 100 kept:
///
/// ```text
/// FROM json_each(?1) AS "key"
/// JOIN (
///   SELECT "owner_id", …, row_number() OVER (PARTITION BY "owner_id" ORDER BY …) AS "jadpo_n"
///   FROM "todo" WHERE "owner_id" IN (SELECT "value" FROM json_each(?1)) AND …
/// ) AS "row" ON "row"."owner_id" = "key"."value" AND "row"."jadpo_n" <= 100
/// ```
fn lateral(
    nodes: &mut Vec<Node>,
    renames: &mut Vec<Rename>,
    each: &mut Vec<(String, usize)>,
) -> Result<(), Untranslatable> {
    let Some(at) = nodes.iter().position(|n| n.is("LATERAL")) else {
        return Ok(());
    };
    // `unnest(…) AS "key"("id") CROSS JOIN LATERAL (…) AS "row"`.
    let Some(start) = at
        .checked_sub(7)
        .filter(|start| nodes.get(*start).is_some_and(|n| n.is("unnest")))
    else {
        return filtering_lateral(nodes, at);
    };
    let pattern_holds = nodes.get(at - 2).is_some_and(|n| n.is("CROSS"))
        && nodes.get(at - 1).is_some_and(|n| n.is("JOIN"))
        && nodes.get(at + 2).is_some_and(|n| n.is("AS"));
    if !pattern_holds {
        return Err(refused("a lateral join"));
    }
    let param = match nodes.get(start + 1) {
        Some(Node::Group { inner, .. }) => match inner.as_slice() {
            [
                Node::Tok {
                    tok: Tok::Param(n), ..
                },
            ] => *n,
            _ => return Err(refused("a lateral join over anything but one parameter")),
        },
        _ => return Err(refused("a lateral join")),
    };
    let (key, key_column) = match (nodes.get(start + 3), nodes.get(start + 4)) {
        (
            Some(Node::Tok {
                tok: Tok::Quoted(key),
                ..
            }),
            Some(Node::Group { inner, .. }),
        ) => match inner.as_slice() {
            [
                Node::Tok {
                    tok: Tok::Quoted(column),
                    ..
                },
            ] => (key.clone(), column.clone()),
            _ => return Err(refused("a lateral join")),
        },
        _ => return Err(refused("a lateral join")),
    };
    let row = match nodes.get(at + 3) {
        Some(Node::Tok {
            tok: Tok::Quoted(row),
            ..
        }) => row.clone(),
        _ => return Err(refused("a lateral join without its alias")),
    };
    let Some(Node::Group {
        pre: sub_pre,
        inner: sub,
        close: sub_close,
    }) = nodes.get(at + 1).cloned()
    else {
        return Err(refused("a lateral join"));
    };
    let mut sub = sub;
    // The term joining the related records to their key.
    let (where_at, where_end) =
        clause(&sub, "WHERE").ok_or_else(|| refused("a lateral join with no key"))?;
    let terms = and_terms(&sub, where_at + 1, where_end);
    let mut found: Option<(usize, usize, String)> = None;
    for (term_start, term_end) in &terms {
        let term: Vec<&Node> = sub
            .get(*term_start..*term_end)
            .unwrap_or_default()
            .iter()
            .collect();
        if let [
            Node::Tok {
                tok: Tok::Quoted(column),
                ..
            },
            eq,
            Node::Tok {
                tok: Tok::Quoted(k),
                ..
            },
            dot,
            Node::Tok {
                tok: Tok::Quoted(c),
                ..
            },
        ] = term.as_slice()
            && eq.is_op("=")
            && dot.is_op(".")
            && *k == key
            && *c == key_column
        {
            found = Some((*term_start, *term_end, column.clone()));
        }
    }
    let Some((term_start, term_end, fk)) = found else {
        return Err(refused("a lateral join with no key"));
    };
    // The term goes for a test that the key is one of the parameter's.
    let pre = sub
        .get(term_start)
        .map(|n| n.pre().to_string())
        .unwrap_or_default();
    let test = vec![
        Node::Tok {
            pre,
            tok: Tok::Quoted(fk.clone()),
        },
        Node::word("IN"),
        Node::group(vec![
            Node::bare(Tok::Word("SELECT".into())),
            Node::tok(Tok::Quoted("value".into())),
            Node::word("FROM"),
            Node::word("json_each"),
            Node::Group {
                pre: String::new(),
                inner: vec![Node::bare(Tok::Param(param))],
                close: String::new(),
            },
        ]),
    ];
    sub.splice(term_start..term_end, test);
    // Its order and limit become the numbering within each key.
    let limit = clause(&sub, "LIMIT").map(|(start, end)| {
        let value: Vec<Node> = sub.get(start + 1..end).unwrap_or_default().to_vec();
        (start, end, value)
    });
    if let Some((start, end, _)) = &limit {
        sub.drain(*start..*end);
    }
    let order = clause(&sub, "ORDER").map(|(start, end)| {
        let value: Vec<Node> = sub.get(start + 2..end).unwrap_or_default().to_vec();
        (start, end, value)
    });
    if let Some((start, end, _)) = &order {
        sub.drain(*start..*end);
    }
    // Trailing whitespace stays with the bracket.
    let numbered = limit.is_some();
    if numbered {
        let (from_at, _) = clause(&sub, "FROM").ok_or_else(|| refused("a lateral join"))?;
        let mut window = vec![
            Node::bare(Tok::Op(",".into())),
            Node::word("row_number"),
            Node::Group {
                pre: String::new(),
                inner: Vec::new(),
                close: String::new(),
            },
            Node::word("OVER"),
        ];
        let mut over = vec![
            Node::bare(Tok::Word("PARTITION".into())),
            Node::word("BY"),
            Node::tok(Tok::Quoted(fk.clone())),
        ];
        if let Some((_, _, value)) = &order {
            over.push(Node::word("ORDER"));
            over.push(Node::word("BY"));
            let mut value = value.clone();
            if let Some(first) = value.first_mut() {
                first.set_pre(" ");
            }
            over.extend(value);
        }
        window.push(Node::group(over));
        window.push(Node::word("AS"));
        window.push(Node::tok(Tok::Quoted("jadpo_n".into())));
        sub.splice(from_at..from_at, window);
    }
    // `CROSS JOIN LATERAL (…) AS "row"` is `JOIN (…) AS "row" ON …`.
    let mut on = vec![
        Node::word("ON"),
        Node::tok(Tok::Quoted(row.clone())),
        Node::bare(Tok::Op(".".into())),
        Node::bare(Tok::Quoted(fk.clone())),
        Node::tok(Tok::Op("=".into())),
        Node::tok(Tok::Quoted(key.clone())),
        Node::bare(Tok::Op(".".into())),
        Node::bare(Tok::Quoted("value".into())),
    ];
    if let Some((_, _, value)) = limit {
        on.extend([
            Node::word("AND"),
            Node::tok(Tok::Quoted(row.clone())),
            Node::bare(Tok::Op(".".into())),
            Node::bare(Tok::Quoted("jadpo_n".into())),
            Node::tok(Tok::Op("<=".into())),
        ]);
        let mut value = value;
        if let Some(first) = value.first_mut() {
            first.set_pre(" ");
        }
        on.extend(value);
    }
    let cross_pre = nodes
        .get(at - 2)
        .map(|n| n.pre().to_string())
        .unwrap_or_default();
    let mut replacement = vec![
        Node::Tok {
            pre: cross_pre,
            tok: Tok::Word("JOIN".into()),
        },
        Node::Group {
            pre: sub_pre,
            inner: sub,
            close: sub_close,
        },
    ];
    replacement.extend(
        nodes
            .get(at + 2..at + 4)
            .unwrap_or_default()
            .iter()
            .cloned(),
    );
    replacement.extend(on);
    nodes.splice(at - 2..at + 4, replacement);
    // The set itself: `json_each(?1) AS "key"`.
    if let Some(Node::Tok { tok, .. }) = nodes.get_mut(start) {
        *tok = Tok::Word("json_each".into());
    }
    nodes.remove(start + 4);
    renames.push(Rename {
        alias: key.clone(),
        from: key_column,
        to: None,
    });
    each.push((key, param));
    Ok(())
}

/// A lateral join that only filters one table's records by the row
/// before it, as an identity's user is found beside its session:
///
/// ```text
/// FROM "jadpo_sessions" AS s
/// CROSS JOIN LATERAL (
///   SELECT "id", … FROM "user" WHERE "id" = s."principal_id" AND …
/// ) AS u
/// ```
///
/// is a join on the table's records, each term naming the row before
/// moved to its `ON`, the column it compares read through the join:
///
/// ```text
/// JOIN (SELECT "id", … FROM "user" WHERE …) AS u ON u."id" = s."principal_id"
/// ```
///
/// One whose records are grouped, ordered, limited or counted, or that
/// compares a column it doesn't give, is refused.
fn filtering_lateral(nodes: &mut Vec<Node>, at: usize) -> Result<(), Untranslatable> {
    const AGGREGATES: [&str; 9] = [
        "count",
        "sum",
        "avg",
        "min",
        "max",
        "array_agg",
        "json_agg",
        "string_agg",
        "every",
    ];
    let joined = at >= 2
        && nodes.get(at - 2).is_some_and(|n| n.is("CROSS"))
        && nodes.get(at - 1).is_some_and(|n| n.is("JOIN"))
        && nodes.get(at + 2).is_some_and(|n| n.is("AS"));
    if !joined {
        return Err(refused("a lateral join"));
    }
    let alias = match nodes.get(at + 3).and_then(Node::as_tok) {
        Some(tok @ (Tok::Quoted(_) | Tok::Word(_))) => tok.clone(),
        _ => return Err(refused("a lateral join without its alias")),
    };
    let Some(Node::Group {
        pre: sub_pre,
        inner: mut sub,
        close: sub_close,
    }) = nodes.get(at + 1).cloned()
    else {
        return Err(refused("a lateral join"));
    };
    let filters_only = sub.first().is_some_and(|n| n.is("SELECT"))
        && !sub.iter().any(|n| {
            [
                "GROUP", "HAVING", "ORDER", "LIMIT", "OFFSET", "UNION", "DISTINCT", "JOIN",
            ]
            .iter()
            .chain(AGGREGATES.iter())
            .any(|w| n.is(w))
        });
    if !filters_only {
        return Err(refused(
            "a lateral join whose records are grouped, ordered or limited",
        ));
    }
    let (from_at, from_end) = clause(&sub, "FROM").ok_or_else(|| refused("a lateral join"))?;
    let table = match sub.get(from_at + 1..from_end) {
        Some([table]) => match table.as_tok() {
            Some(Tok::Quoted(name) | Tok::Word(name)) => name.clone(),
            _ => return Err(refused("a lateral join on more than one table")),
        },
        _ => return Err(refused("a lateral join on more than one table")),
    };
    // The columns the join gives by their own names.
    let given: Vec<String> = sub
        .get(1..from_at)
        .unwrap_or_default()
        .split(|n| n.is_op(","))
        .filter_map(|item| {
            let item: Vec<&Node> = item.iter().filter(|n| !n.is_op("")).collect();
            match item.as_slice() {
                [column] => match column.as_tok() {
                    Some(Tok::Quoted(column)) => Some(column.clone()),
                    _ => None,
                },
                [column, as_, name] if as_.is("AS") => match (column.as_tok(), name.as_tok()) {
                    (Some(Tok::Quoted(column)), Some(Tok::Quoted(name))) if column == name => {
                        Some(column.clone())
                    }
                    _ => None,
                },
                _ => None,
            }
        })
        .collect();
    let mut on: Vec<Node> = Vec::new();
    if let Some((where_at, where_end)) = clause(&sub, "WHERE") {
        let mut kept: Vec<Vec<Node>> = Vec::new();
        for (term_start, term_end) in and_terms(&sub, where_at + 1, where_end) {
            let term = sub.get(term_start..term_end).unwrap_or_default();
            if !names_a_row(term) {
                kept.push(term.to_vec());
                continue;
            }
            on.push(Node::word(if on.is_empty() { "ON" } else { "AND" }));
            on.extend(moved_term(term, &alias, &table, &given)?);
        }
        let mut terms = Vec::new();
        for term in kept {
            if !terms.is_empty() {
                terms.push(Node::word("AND"));
            }
            terms.extend(term);
        }
        if terms.is_empty() {
            sub.drain(where_at..where_end);
        } else {
            sub.splice(where_at + 1..where_end, terms);
        }
    }
    // `CROSS JOIN LATERAL (…) AS u` is `JOIN (…) AS u ON …`, or a
    // `CROSS JOIN` when nothing names the row before.
    let cross_pre = nodes
        .get(at - 2)
        .map(|n| n.pre().to_string())
        .unwrap_or_default();
    let mut replacement = if on.is_empty() {
        vec![
            Node::Tok {
                pre: cross_pre,
                tok: Tok::Word("CROSS".into()),
            },
            Node::word("JOIN"),
        ]
    } else {
        vec![Node::Tok {
            pre: cross_pre,
            tok: Tok::Word("JOIN".into()),
        }]
    };
    replacement.push(Node::Group {
        pre: sub_pre,
        inner: sub,
        close: sub_close,
    });
    replacement.extend(
        nodes
            .get(at + 2..at + 4)
            .unwrap_or_default()
            .iter()
            .cloned(),
    );
    replacement.extend(on);
    nodes.splice(at - 2..at + 4, replacement);
    Ok(())
}

/// A lateral join's term that names the row before, its own columns read
/// through the join's `alias`: `"id" = s."principal_id"` is
/// `u."id" = s."principal_id"`.
fn moved_term(
    term: &[Node],
    alias: &Tok,
    table: &str,
    given: &[String],
) -> Result<Vec<Node>, Untranslatable> {
    let mut moved = Vec::new();
    for (i, node) in term.iter().enumerate() {
        let qualified = (i > 0 && term.get(i - 1).is_some_and(|n| n.is_op(".")))
            || term.get(i + 1).is_some_and(|n| n.is_op("."));
        match node {
            Node::Group { .. } => return Err(refused("a lateral join on a key it works out")),
            Node::Tok {
                tok: Tok::Quoted(name) | Tok::Word(name),
                ..
            } if qualified && name == table => {
                return Err(refused("a lateral join on a key it works out"));
            }
            Node::Tok {
                pre,
                tok: Tok::Quoted(column),
            } if !qualified => {
                if !given.contains(column) {
                    return Err(refused("a lateral join on a column it doesn't give"));
                }
                moved.push(Node::Tok {
                    pre: pre.clone(),
                    tok: alias.clone(),
                });
                moved.push(Node::bare(Tok::Op(".".into())));
                moved.push(Node::bare(Tok::Quoted(column.clone())));
            }
            node => moved.push(node.clone()),
        }
    }
    if let Some(first) = moved.first_mut() {
        first.set_pre(" ");
    }
    Ok(moved)
}

/// Whether `nodes` name a column of another table, `s."principal_id"`.
fn names_a_row(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Tok { tok, .. } => tok.is_op("."),
        Node::Group { inner, .. } => names_a_row(inner),
    })
}

/// The clause starting with `keyword` at the top of `nodes`, up to the
/// next clause or the end: its keyword's place and the end.
fn clause(nodes: &[Node], keyword: &str) -> Option<(usize, usize)> {
    const CLAUSES: [&str; 13] = [
        "SELECT",
        "FROM",
        "WHERE",
        "GROUP",
        "HAVING",
        "ORDER",
        "LIMIT",
        "OFFSET",
        "RETURNING",
        "UNION",
        "WINDOW",
        "SET",
        "VALUES",
    ];
    let start = nodes.iter().position(|n| n.is(keyword))?;
    let end = nodes
        .iter()
        .enumerate()
        .skip(start + 1)
        .find(|(_, n)| CLAUSES.iter().any(|c| n.is(c)) || n.is_op(";"))
        .map(|(at, _)| at)
        .unwrap_or(nodes.len());
    // Trailing whitespace kept as a token of its own isn't the clause's.
    let end = if nodes
        .get(end.saturating_sub(1))
        .is_some_and(|n| matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()))
        && end == nodes.len()
    {
        end - 1
    } else {
        end
    };
    Some((start, end))
}

/// The terms of `nodes[start..end]` joined by a top-level `AND`.
fn and_terms(nodes: &[Node], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = start;
    let mut between = false;
    for at in start..end {
        let Some(node) = nodes.get(at) else { break };
        if node.is("BETWEEN") {
            between = true;
        }
        if node.is("AND") {
            if between {
                between = false;
                continue;
            }
            out.push((from, at));
            from = at + 1;
        }
    }
    out.push((from, end));
    out
}

/// The table an `INSERT`, `UPDATE` or `DELETE` writes.
fn statement_writes(nodes: &[Node]) -> Option<String> {
    let mut tokens = nodes
        .iter()
        .filter(|n| n.as_tok().is_some_and(|t| !t.is_op("")));
    let first = tokens.next()?;
    // A `WITH` before the statement: the first writing keyword at the top.
    let verb_at = if first.is("WITH") {
        nodes
            .iter()
            .position(|n| n.is("INSERT") || n.is("UPDATE") || n.is("DELETE"))?
    } else if first.is("INSERT") || first.is("UPDATE") || first.is("DELETE") {
        nodes.iter().position(|n| std::ptr::eq(n, first))?
    } else {
        return None;
    };
    nodes
        .iter()
        .skip(verb_at + 1)
        .find_map(|node| match node.as_tok() {
            Some(Tok::Quoted(name)) => Some(name.clone()),
            Some(Tok::Word(word))
                if !["INTO", "FROM", "OR", "REPLACE", "IGNORE", "ONLY"]
                    .iter()
                    .any(|k| word.eq_ignore_ascii_case(k)) =>
            {
                Some(word.clone())
            }
            _ => None,
        })
}

/// `ON CONFLICT ON CONSTRAINT "name"` names the constraint's columns:
/// `ON CONFLICT ("a", "b")`.
fn on_constraint(
    nodes: &mut Vec<Node>,
    tables: &Tables,
    table: &str,
) -> Result<(), Untranslatable> {
    let Some(at) = nodes.iter().enumerate().position(|(at, n)| {
        n.is("CONFLICT")
            && nodes.get(at + 1).is_some_and(|n| n.is("ON"))
            && nodes.get(at + 2).is_some_and(|n| n.is("CONSTRAINT"))
    }) else {
        return Ok(());
    };
    let name = match nodes.get(at + 3) {
        Some(Node::Tok {
            tok: Tok::Quoted(name) | Tok::Word(name),
            ..
        }) => name.clone(),
        _ => return Err(refused("`ON CONSTRAINT` without its name")),
    };
    let columns = tables
        .table(table)
        .and_then(|t| t.unique.iter().find(|c| c.name == name))
        .map(|c| c.columns.clone())
        .ok_or_else(|| Untranslatable(format!("`{table}` has no constraint `{name}`")))?;
    let mut inner = Vec::new();
    for (place, column) in columns.iter().enumerate() {
        if place > 0 {
            inner.push(Node::bare(Tok::Op(",".into())));
            inner.push(Node::tok(Tok::Quoted(column.clone())));
        } else {
            inner.push(Node::bare(Tok::Quoted(column.clone())));
        }
    }
    nodes.splice(at + 1..at + 4, [Node::group(inner)]);
    Ok(())
}

/// An `UPDATE` of an entity's table, and an insert's `DO UPDATE`, moves
/// its row version on.
fn bump_version(nodes: &mut Vec<Node>) {
    let mut at = 0;
    while at < nodes.len() {
        let is_set = nodes.get(at).is_some_and(|n| n.is("SET"))
            && at
                .checked_sub(1)
                .and_then(|b| nodes.get(b))
                .is_some_and(|n| {
                    // `UPDATE "t" SET`, or `DO UPDATE SET`.
                    matches!(n.as_tok(), Some(Tok::Quoted(_) | Tok::Word(_)))
                });
        if !is_set {
            at += 1;
            continue;
        }
        let end = nodes
            .iter()
            .enumerate()
            .skip(at + 1)
            .find(|(_, n)| {
                n.is("WHERE")
                    || n.is("FROM")
                    || n.is("RETURNING")
                    || n.is_op(";")
                    || matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty())
            })
            .map(|(end, _)| end)
            .unwrap_or(nodes.len());
        let sets_it = nodes
            .get(at..end)
            .unwrap_or_default()
            .iter()
            .any(|n| matches!(n.as_tok(), Some(Tok::Quoted(name)) if name == VERSION));
        if !sets_it {
            let bump = [
                Node::bare(Tok::Op(",".into())),
                Node::tok(Tok::Quoted(VERSION.into())),
                Node::tok(Tok::Op("=".into())),
                Node::tok(Tok::Quoted(VERSION.into())),
                Node::tok(Tok::Op("+".into())),
                Node::tok(Tok::Num("1".into())),
            ];
            nodes.splice(end..end, bump);
        }
        at = end + 1;
    }
}

/// SQLite reads an `ON CONFLICT` after `INSERT … SELECT` as the select's
/// join unless the select has a `WHERE`: `WHERE true` is added.
fn insert_select_where(nodes: &mut Vec<Node>) {
    let first = nodes
        .iter()
        .position(|n| n.as_tok().is_some_and(|t| !t.is_op("")));
    if !first
        .and_then(|at| nodes.get(at))
        .is_some_and(|n| n.is("INSERT"))
    {
        return;
    }
    let Some(select) = nodes.iter().position(|n| n.is("SELECT")) else {
        return;
    };
    let Some(on) = nodes
        .iter()
        .enumerate()
        .skip(select)
        .position(|(at, n)| n.is("ON") && nodes.get(at + 1).is_some_and(|n| n.is("CONFLICT")))
        .map(|p| p + select)
    else {
        return;
    };
    if nodes
        .get(select..on)
        .unwrap_or_default()
        .iter()
        .any(|n| n.is("WHERE"))
    {
        return;
    }
    nodes.splice(on..on, [Node::word("WHERE"), Node::word("true")]);
}

/// The source of a parameter-holding column, for a test's eyes.
#[cfg(test)]
pub(crate) fn sources(statement: &Statement) -> Vec<Source> {
    statement.columns.clone()
}

/// `string_to_array(text, ' ')` as the JSON array of `text`'s words:
/// `'["' || <text, its `\\` and `"` escaped and each space `","`> || '"]'`.
fn words_of(arguments: Vec<Node>, pre: String) -> Result<Node, Untranslatable> {
    let comma = arguments
        .iter()
        .rposition(|n| n.is_op(","))
        .ok_or_else(|| refused("`string_to_array` without a separator"))?;
    let separator: Vec<&Node> = arguments
        .get(comma + 1..)
        .unwrap_or_default()
        .iter()
        .filter(|n| !matches!(n, Node::Tok { tok: Tok::Op(op), .. } if op.is_empty()))
        .collect();
    if !matches!(separator.as_slice(), [Node::Tok { tok: Tok::Str(s), .. }] if s == "' '") {
        return Err(refused("`string_to_array` on anything but a space"));
    }
    let mut text: Vec<Node> = arguments.get(..comma).unwrap_or_default().to_vec();
    if let Some(first) = text.first_mut() {
        first.set_pre("");
    }
    let replaced = |inner: Vec<Node>, from: &str, to: &str| {
        let mut args = inner;
        args.extend([
            Node::bare(Tok::Op(",".into())),
            Node::tok(Tok::Str(format!("'{from}'"))),
            Node::bare(Tok::Op(",".into())),
            Node::tok(Tok::Str(format!("'{to}'"))),
        ]);
        vec![
            Node::bare(Tok::Word("replace".into())),
            Node::Group {
                pre: String::new(),
                inner: args,
                close: String::new(),
            },
        ]
    };
    let mut escaped = replaced(
        replaced(replaced(text, "\\", "\\\\"), "\"", "\\\""),
        " ",
        "\",\"",
    );
    let mut inner = vec![
        Node::bare(Tok::Str("'[\"'".into())),
        Node::tok(Tok::Op("||".into())),
    ];
    if let Some(first) = escaped.first_mut() {
        first.set_pre(" ");
    }
    inner.extend(escaped);
    inner.extend([
        Node::tok(Tok::Op("||".into())),
        Node::tok(Tok::Str("'\"]'".into())),
    ]);
    Ok(Node::Group {
        pre,
        inner,
        close: String::new(),
    })
}

/// A delete that removes what goes with the records it deletes, which
/// PostgreSQL runs as one statement writing inside a `WITH` (the `WITH
/// "expired" AS (DELETE …)` `jadpo_sql::statement::with_removed_granted`
/// writes), taken apart for SQLite ([`Apart`]; chunk Q20e): the delete
/// itself, and each step after it reading the deleted `id`s, and those of
/// the records it reaches, from JSON array parameters. `None` for any
/// other statement.
fn apart(sql: &str, tables: &Tables) -> Option<Result<Statement, Untranslatable>> {
    let (ctes, last) = ctes(sql)?;
    let (expired, rest) = ctes.split_first()?;
    // The `DELETE`, or a `WITH` of the rows it takes and then the `DELETE`
    // (`jadpo_sql::statement::purge`).
    let deleting = ctes_after(&expired.body);
    if expired.name != "expired" || !deleting.starts_with("DELETE") {
        return None;
    }
    Some(taken_apart(sql, tables, expired, rest, last))
}

/// One common table expression: its name, what comes between the name
/// and `AS`, and its body.
struct Cte {
    name: String,
    header: String,
    body: String,
}

fn taken_apart(
    sql: &str,
    tables: &Tables,
    expired: &Cte,
    rest: &[Cte],
    last: &str,
) -> Result<Statement, Untranslatable> {
    let whole = || refused("a common table expression that writes");
    if !last.trim_end().ends_with("FROM \"expired\"") {
        return Err(whole());
    }
    let first = params_in(sql) + 1;
    let mut entities = 1;
    // `IN (<the records' ids>)` as `= ANY(<their parameter>)`.
    let whose = |text: &str, entities: &mut usize| -> String {
        let mut out = text.replace(
            "IN (SELECT \"id\" FROM \"expired\")",
            &format!("= ANY(${first})"),
        );
        let reached = "IN (SELECT \"id\" FROM \"reached\" WHERE \"entity\" = ";
        while let Some(at) = out.find(reached) {
            let rest = &out[at + reached.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let Ok(entity) = digits.parse::<usize>() else {
                break;
            };
            if !rest[digits.len()..].starts_with(')') {
                break;
            }
            *entities = (*entities).max(entity + 1);
            out.replace_range(
                at..at + reached.len() + digits.len() + 1,
                &format!("= ANY(${})", first + entity),
            );
        }
        out
    };
    let mut reached = None;
    let mut then: Vec<(String, String)> = Vec::new();
    for Cte { name, header, body } in rest {
        if name == "reached" {
            let anchor = "SELECT 0, \"expired\".\"id\" FROM \"expired\"";
            if !body.contains(anchor) {
                return Err(whole());
            }
            let body = body.replace(
                anchor,
                &format!("SELECT 0, \"value\" FROM json_each(${first})"),
            );
            reached = Some(format!(
                "WITH RECURSIVE \"reached\"{header} AS ({body}) SELECT \"entity\", \"id\" FROM \"reached\""
            ));
        } else if name.starts_with("removed") {
            then.push((name.clone(), whose(body.trim(), &mut entities)));
        } else if name.starts_with("grants_ended") {
            // Its `RETURNING` fed the revocations, which read the grants
            // themselves before it, below.
            let body = whose(body.trim(), &mut entities);
            let body = match body.rfind("RETURNING") {
                Some(at) => body[..at].trim_end().to_string(),
                None => return Err(whole()),
            };
            then.push((name.clone(), body));
        } else if let Some(n) = name.strip_prefix("grants_revoking") {
            let ended = format!("grants_ended{n}");
            let Some(at) = then.iter().position(|(name, _)| *name == ended) else {
                return Err(whole());
            };
            let condition = then
                .get(at)
                .and_then(|(_, ended)| ended.split_once("WHERE"))
                .map(|(_, condition)| condition.trim().to_string())
                .ok_or_else(whole)?;
            let from = format!("FROM \"{ended}\"");
            let Some((select, rest)) = body.trim().split_once(&from) else {
                return Err(whole());
            };
            let Some((_, kept)) = rest.split_once("WHERE") else {
                return Err(whole());
            };
            let revoking = format!(
                "{select}FROM \"{}\"\n  WHERE {condition} AND{kept}",
                crate::system::GRANTS.table
            );
            then.insert(at, (name.clone(), revoking));
        } else {
            return Err(whole());
        }
    }
    let read_again = |text: &str| {
        text.contains("\"expired\"")
            || text.contains("\"reached\"")
            || text.contains("\"grants_ended")
    };
    if then.iter().any(|(_, text)| read_again(text)) {
        return Err(whole());
    }
    let mut statement = translate(expired.body.trim(), tables)?;
    let reached = match reached {
        Some(read) => Some(translate(&read, tables)?.sql),
        None => None,
    };
    let then = then
        .iter()
        .map(|(_, text)| translate(text, tables).map(|step| step.sql))
        .collect::<Result<Vec<_>, _>>()?;
    statement.apart = Some(Apart {
        first,
        entities,
        reached,
        then,
    });
    Ok(statement)
}

/// The highest parameter `sql` names, `$n`, outside its quotes.
fn params_in(sql: &str) -> usize {
    let mut highest = 0;
    let mut quote: Option<char> = None;
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '$' => {
                let mut digits = String::new();
                while let Some(d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                    digits.push(*d);
                    chars.next();
                }
                highest = highest.max(digits.parse().unwrap_or(0));
            }
            None => {}
        }
    }
    highest
}

/// A statement's common table expressions, each its name, what comes
/// between the name and `AS`, and its body, with what follows them; `None`
/// for a statement that doesn't start with `WITH`.
fn ctes(sql: &str) -> Option<(Vec<Cte>, &str)> {
    let mut rest = sql.trim_start().strip_prefix("WITH")?;
    rest = rest.trim_start();
    rest = rest.strip_prefix("RECURSIVE").unwrap_or(rest);
    let mut found = Vec::new();
    loop {
        rest = rest.trim_start().strip_prefix('"')?;
        let (name, after) = rest.split_once('"')?;
        let as_at = after.find(" AS (")?;
        let header = after[..as_at].to_string();
        let body_from = as_at + " AS (".len();
        let close = closing(&after[body_from..])?;
        let body = after[body_from..body_from + close].to_string();
        found.push(Cte {
            name: name.to_string(),
            header,
            body,
        });
        rest = after[body_from + close + 1..].trim_start();
        match rest.strip_prefix(',') {
            Some(more) => rest = more,
            None => return Some((found, rest)),
        }
    }
}

/// `sql` after its common table expressions, or the whole of one that has
/// none.
fn ctes_after(sql: &str) -> &str {
    ctes(sql).map_or(sql, |(_, last)| last).trim_start()
}

/// Where the bracket closing the one just before `text` is, outside
/// quotes.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (at, c) in text.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None => match c {
                '\'' | '"' => quote = Some(c),
                '(' => depth += 1,
                ')' if depth == 0 => return Some(at),
                ')' => depth -= 1,
                _ => {}
            },
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SqlType;
    use crate::sqlite::{Column, Constraint, Table};

    fn tables() -> Tables {
        let column = |name: &str, ty| Column {
            name: name.into(),
            ty,
            default: None,
        };
        Tables {
            tables: vec![
                Table {
                    name: "todo".into(),
                    columns: vec![
                        column("id", SqlType::Uuid),
                        column("owner_id", SqlType::Uuid),
                        column("title", SqlType::Text),
                        column("status", SqlType::Text),
                        column("due_at", SqlType::Timestamp),
                        column("reminder_revision", SqlType::Int8),
                        column("deleted_at", SqlType::Timestamp),
                        column("created_at", SqlType::Timestamp),
                        column("updated_at", SqlType::Timestamp),
                    ],
                    versioned: true,
                    unique: vec![Constraint {
                        name: "todo_pkey".into(),
                        columns: vec!["id".into()],
                        table: None,
                        restricts: false,
                    }],
                    references: vec![Constraint {
                        name: "todo_owner_id_fkey".into(),
                        columns: vec!["owner_id".into()],
                        table: Some("user".into()),
                        restricts: false,
                    }],
                },
                Table {
                    name: "user".into(),
                    columns: vec![
                        column("id", SqlType::Uuid),
                        column("authentication_subject", SqlType::Text),
                    ],
                    versioned: true,
                    unique: vec![Constraint {
                        name: "user_authentication_subject_key".into(),
                        columns: vec!["authentication_subject".into()],
                        table: None,
                        restricts: false,
                    }],
                    references: Vec::new(),
                },
                Table {
                    name: "jadpo_sessions".into(),
                    columns: vec![
                        column("id", SqlType::Uuid),
                        column("ends_at", SqlType::Timestamp),
                    ],
                    versioned: false,
                    unique: Vec::new(),
                    references: Vec::new(),
                },
            ],
        }
    }

    fn sql(text: &str) -> String {
        translate(text, &tables()).unwrap().sql
    }

    #[test]
    fn a_page_s_read_keeps_its_text_but_its_parameters() {
        let read = translate(
            "SELECT \"id\", \"title\", \"due_at\"\n  FROM \"todo\"\n  WHERE ($1 IS NULL OR \"status\" = $1)\n    AND ($5 IS NULL OR (\"created_at\", \"id\") < ($5, $6))\n    AND (\"todo\".\"owner_id\" = $3 OR $4)\n  ORDER BY \"created_at\" DESC, \"id\" DESC\n  LIMIT $7",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            read.sql,
            "SELECT \"id\", \"title\", \"due_at\"\n  FROM \"todo\"\n  WHERE (?1 IS NULL OR \"status\" = ?1)\n    AND (?5 IS NULL OR (\"created_at\", \"id\") < (?5, ?6))\n    AND (\"todo\".\"owner_id\" = ?3 OR ?4)\n  ORDER BY \"created_at\" DESC, \"id\" DESC\n  LIMIT ?7"
        );
        assert_eq!(
            sources(&read),
            vec![
                Source::Type(SqlType::Uuid),
                Source::Type(SqlType::Text),
                Source::Type(SqlType::Timestamp)
            ]
        );
        assert_eq!(read.writes, None);
    }

    #[test]
    fn an_update_compares_and_moves_the_row_version() {
        let update = translate(
            "UPDATE \"todo\"\n  SET \"deleted_at\" = $1,\n      \"updated_at\" = $1\n  WHERE \"id\" = $2\n    AND ($4::text IS NULL OR \"xmin\"::text = $4)\n  RETURNING \"id\", \"deleted_at\"",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            update.sql,
            "UPDATE \"todo\"\n  SET \"deleted_at\" = ?1,\n      \"updated_at\" = ?1, \"jadpo_version\" = \"jadpo_version\" + 1\n  WHERE \"id\" = ?2\n    AND (CAST(?4 AS TEXT) IS NULL OR CAST(\"jadpo_version\" AS TEXT) = ?4)\n  RETURNING \"id\", \"deleted_at\""
        );
        assert_eq!(update.writes.as_deref(), Some("todo"));
        assert_eq!(
            update.columns,
            vec![
                Source::Type(SqlType::Uuid),
                Source::Type(SqlType::Timestamp)
            ]
        );
    }

    #[test]
    fn another_records_grant_and_a_grants_condition_translate_as_written() {
        // `owner_id` and `User.read(owner_id)` with a `when:` inside (chunk
        // F6): an `EXISTS` of the other record, its condition unqualified.
        let read = sql(
            "SELECT \"id\", \"title\"\n  FROM \"todo\"\n  WHERE (\"todo\".\"owner_id\" = $1 OR EXISTS (SELECT 1 FROM \"user\" WHERE \"user\".\"id\" = \"todo\".\"owner_id\" AND (\"authentication_subject\" = $2 AND $3)))",
        );
        assert_eq!(
            read,
            "SELECT \"id\", \"title\"\n  FROM \"todo\"\n  WHERE (\"todo\".\"owner_id\" = ?1 OR EXISTS (SELECT 1 FROM \"user\" WHERE \"user\".\"id\" = \"todo\".\"owner_id\" AND (\"authentication_subject\" = ?2 AND ?3)))"
        );
        // A `when:` on a create, over a row of the new record's values.
        let create = translate(
            "INSERT INTO \"todo\" (\"id\", \"owner_id\", \"title\", \"status\")\nSELECT $1, $2, $3, $4\nWHERE (EXISTS (SELECT 1 FROM (SELECT $4 AS \"status\") AS \"jadpo_row\" WHERE \"status\" = $5) AND $6)\nRETURNING \"id\"",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            create.sql,
            "INSERT INTO \"todo\" (\"id\", \"owner_id\", \"title\", \"status\")\nSELECT ?1, ?2, ?3, ?4\nWHERE (EXISTS (SELECT 1 FROM (SELECT ?4 AS \"status\") AS \"jadpo_row\" WHERE \"status\" = ?5) AND ?6)\nRETURNING \"id\""
        );
    }

    #[test]
    fn a_permission_column_is_read_as_a_boolean() {
        let read = translate(
            "SELECT \"id\", (\"todo\".\"owner_id\" = $2 OR $3) IS TRUE AS \"jadpo_permitted\"\n  FROM \"todo\"\n  WHERE \"id\" = $1",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            read.columns,
            vec![Source::Type(SqlType::Uuid), Source::Type(SqlType::Bool)]
        );
    }

    #[test]
    fn an_include_s_lateral_join_numbers_each_key_s_records() {
        let include = translate(
            "SELECT \"key\".\"id\", \"row\".\"id\", \"row\".\"title\"\n  FROM unnest($1) AS \"key\"(\"id\")\n  CROSS JOIN LATERAL (\n    SELECT \"owner_id\", \"id\", \"title\"\n    FROM \"todo\"\n    WHERE \"owner_id\" = \"key\".\"id\"\n      AND \"deleted_at\" IS NULL\n    ORDER BY \"created_at\" ASC, \"id\" ASC\n    LIMIT 100\n  ) AS \"row\"\n  ORDER BY \"key\".\"id\", \"row\".\"created_at\" ASC, \"row\".\"id\" ASC",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            include.sql,
            "SELECT \"key\".\"value\", \"row\".\"id\", \"row\".\"title\"\n  FROM json_each(?1) AS \"key\"\n  JOIN (\n    SELECT \"owner_id\", \"id\", \"title\", row_number() OVER (PARTITION BY \"owner_id\" ORDER BY \"created_at\" ASC, \"id\" ASC) AS \"jadpo_n\"\n    FROM \"todo\"\n    WHERE \"owner_id\" IN (SELECT \"value\" FROM json_each(?1))\n      AND \"deleted_at\" IS NULL\n  ) AS \"row\" ON \"row\".\"owner_id\" = \"key\".\"value\" AND \"row\".\"jadpo_n\" <= 100\n  ORDER BY \"key\".\"value\", \"row\".\"created_at\" ASC, \"row\".\"id\" ASC"
        );
        assert_eq!(
            include.columns,
            vec![
                Source::Element(1),
                Source::Type(SqlType::Uuid),
                Source::Type(SqlType::Text)
            ]
        );
    }

    #[test]
    fn a_lateral_join_that_only_filters_is_a_join_on_its_key() {
        let lookup = translate(
            "SELECT s.\"id\", u.\"id\", u.\"active\", s.\"ends_at\", u.\"subject\" FROM \"jadpo_sessions\" AS s CROSS JOIN LATERAL (SELECT \"id\", (\"status\" = 'active') IS TRUE AS \"active\", \"authentication_subject\" AS \"subject\" FROM \"user\" WHERE \"id\" = s.\"principal_id\" AND \"deleted_at\" IS NULL) AS u WHERE s.\"verifier\" = $1 AND s.\"ends_at\" > $2",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            lookup.sql,
            "SELECT s.\"id\", u.\"id\", u.\"active\", s.\"ends_at\", u.\"subject\" FROM \"jadpo_sessions\" AS s JOIN (SELECT \"id\", (\"status\" = 'active') IS TRUE AS \"active\", \"authentication_subject\" AS \"subject\" FROM \"user\" WHERE \"deleted_at\" IS NULL) AS u ON u.\"id\" = s.\"principal_id\" WHERE s.\"verifier\" = ?1 AND s.\"ends_at\" > ?2"
        );
        assert_eq!(
            lookup.columns,
            vec![
                Source::Type(SqlType::Uuid),
                Source::Type(SqlType::Uuid),
                Source::Type(SqlType::Bool),
                Source::Type(SqlType::Timestamp),
                Source::Type(SqlType::Text)
            ]
        );
        // A key the join's records don't give can't be moved out.
        assert!(
            translate(
                "SELECT u.\"id\" FROM \"jadpo_sessions\" AS s CROSS JOIN LATERAL (SELECT \"id\" FROM \"user\" WHERE \"authentication_subject\" = s.\"subject\") AS u",
                &tables(),
            )
            .is_err()
        );
        // Nor one whose records are limited.
        assert!(
            translate(
                "SELECT u.\"id\" FROM \"jadpo_sessions\" AS s CROSS JOIN LATERAL (SELECT \"id\" FROM \"user\" WHERE \"id\" = s.\"principal_id\" LIMIT 1) AS u",
                &tables(),
            )
            .is_err()
        );
    }

    #[test]
    fn any_tests_a_parameter_s_json_array() {
        assert_eq!(
            sql("DELETE FROM \"jadpo_sessions\" WHERE \"id\" = ANY($1)"),
            "DELETE FROM \"jadpo_sessions\" WHERE \"id\" IN (SELECT \"value\" FROM json_each(?1))"
        );
        assert_eq!(
            sql("SELECT 1 FROM \"todo\" WHERE \"id\" <> ALL($1)"),
            "SELECT 1 FROM \"todo\" WHERE \"id\" NOT IN (SELECT \"value\" FROM json_each(?1))"
        );
    }

    #[test]
    fn locks_go_and_distinct_from_becomes_is() {
        assert_eq!(
            sql(
                "SELECT \"id\" FROM \"todo\" WHERE \"due_at\" IS DISTINCT FROM $1 FOR UPDATE SKIP LOCKED"
            ),
            "SELECT \"id\" FROM \"todo\" WHERE \"due_at\" IS NOT $1".replace("$1", "?1")
        );
        assert_eq!(
            sql("SELECT \"id\" FROM \"todo\" WHERE \"due_at\" IS NOT DISTINCT FROM $1"),
            "SELECT \"id\" FROM \"todo\" WHERE \"due_at\" IS ?1"
        );
        assert_eq!(sql("LOCK TABLE jadpo_migrations IN EXCLUSIVE MODE"), "");
    }

    #[test]
    fn a_conflict_on_a_constraint_names_its_columns() {
        assert_eq!(
            sql(
                "INSERT INTO \"user\" (\"id\", \"authentication_subject\") SELECT $1, $2 ON CONFLICT ON CONSTRAINT \"user_authentication_subject_key\" DO NOTHING"
            ),
            "INSERT INTO \"user\" (\"id\", \"authentication_subject\") SELECT ?1, ?2 WHERE true ON CONFLICT (\"authentication_subject\") DO NOTHING"
        );
    }

    #[test]
    fn what_sqlite_has_no_form_of_is_refused() {
        for (text, what) in [
            (
                "SELECT \"id\" FROM \"todo\" WHERE \"title\" ILIKE $1",
                "`ILIKE`",
            ),
            ("SELECT gen_random_uuid()", "the function `gen_random_uuid`"),
            (
                "SELECT \"id\" FROM \"todo\" WHERE \"due_at\" < now() - INTERVAL '1 day'",
                "an interval",
            ),
            (
                "SELECT DISTINCT ON (\"id\") \"id\" FROM \"todo\"",
                "`DISTINCT ON`",
            ),
            (
                "SET LOCAL hnsw.ef_search = 100",
                "a session setting (`SET`)",
            ),
        ] {
            assert_eq!(
                translate(text, &tables()).unwrap_err().0,
                format!("{what} has no SQLite form yet"),
                "{text}"
            );
        }
    }

    #[test]
    fn an_unnest_of_several_arrays_reads_them_side_by_side() {
        let insert = translate(
            "INSERT INTO \"jadpo_outbox\" (\"id\", \"event\", \"payload\", \"emitted_at\") SELECT \"o\".\"id\", \"o\".\"event\", \"o\".\"payload\"::jsonb, $4 FROM unnest($1::uuid[], $2::text[], $3::text[]) AS \"o\"(\"id\", \"event\", \"payload\")",
            &tables(),
        )
        .expect("translated");
        assert_eq!(
            insert.sql,
            "INSERT INTO \"jadpo_outbox\" (\"id\", \"event\", \"payload\", \"emitted_at\") SELECT \"o\".\"value\", \"o_2\".\"value\", \"o_3\".\"value\", ?4 FROM json_each(?1) AS \"o\" CROSS JOIN json_each(?2) AS \"o_2\" ON \"o_2\".\"key\" = \"o\".\"key\" CROSS JOIN json_each(?3) AS \"o_3\" ON \"o_3\".\"key\" = \"o\".\"key\""
        );
    }

    #[test]
    fn whether_a_table_exists_is_asked_of_sqlite_s_schema() {
        let exists = translate(
            "SELECT to_regclass('jadpo_migrations') IS NOT NULL",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            exists.sql,
            "SELECT (SELECT \"name\" FROM sqlite_master WHERE \"name\" = 'jadpo_migrations') IS NOT NULL"
        );
        assert_eq!(exists.columns, vec![Source::Type(SqlType::Bool)]);
    }

    #[test]
    fn a_write_s_returning_reads_its_table_by_name() {
        assert_eq!(
            sql(
                "UPDATE \"jadpo_sessions\" AS \"s\" SET \"ends_at\" = $1 WHERE \"s\".\"id\" = $2 RETURNING \"s\".\"id\", (SELECT count(*) FROM \"todo\" AS \"t\" WHERE \"t\".\"id\" = \"s\".\"id\")"
            ),
            "UPDATE \"jadpo_sessions\" AS \"s\" SET \"ends_at\" = ?1 WHERE \"s\".\"id\" = ?2 RETURNING \"jadpo_sessions\".\"id\", (SELECT count(*) FROM \"todo\" AS \"t\" WHERE \"t\".\"id\" = \"jadpo_sessions\".\"id\")"
        );
    }

    #[test]
    fn the_seconds_from_1970_or_between_two_instants_are_julian_days() {
        assert_eq!(
            sql("SELECT extract(epoch FROM \"ends_at\") FROM \"jadpo_sessions\""),
            "SELECT ((julianday(\"ends_at\") - 2440587.5) * 86400.0) FROM \"jadpo_sessions\""
        );
        assert_eq!(
            sql(
                "SELECT round(extract(epoch FROM ($1::timestamptz - COALESCE(\"ends_at\", $1::timestamptz))) * 1000)::bigint FROM \"jadpo_sessions\""
            ),
            "SELECT CAST(round(((julianday(?1) - julianday(COALESCE(\"ends_at\", ?1))) * 86400.0) * 1000) AS INTEGER) FROM \"jadpo_sessions\""
        );
        assert_eq!(
            translate(
                "SELECT extract(hour FROM \"ends_at\") FROM \"jadpo_sessions\"",
                &tables()
            )
            .unwrap_err()
            .0,
            "`extract` of anything but `epoch` has no SQLite form yet"
        );
    }

    /// A narrowed token's scopes, a text of words split on spaces (area 9,
    /// "Scopes"; chunk Q20e), as a JSON array `json_each` reads, a word
    /// holding `"` or `\\` escaped.
    #[test]
    fn a_text_s_words_are_a_json_array() {
        assert_eq!(
            sql(
                "SELECT \"id\" FROM \"todo\" WHERE ($3::text IS NULL OR 'todos:read'::text = ANY(string_to_array($3::text, ' ')))"
            ),
            "SELECT \"id\" FROM \"todo\" WHERE (CAST(?3 AS TEXT) IS NULL OR CAST('todos:read' AS TEXT) IN (SELECT \"value\" FROM json_each(('[\"' || replace(replace(replace(CAST(?3 AS TEXT), '\\', '\\\\'), '\"', '\\\"'), ' ', '\",\"') || '\"]'))))"
        );
        assert_eq!(
            translate(
                "SELECT string_to_array(\"title\", ',') FROM \"todo\"",
                &tables()
            )
            .unwrap_err()
            .0,
            "`string_to_array` on anything but a space has no SQLite form yet"
        );
    }

    /// A delete that removes a person's sign-in state with them, which
    /// PostgreSQL runs as one statement writing inside a `WITH` (chunk
    /// Q20e): the delete alone, and each removal after it reading the
    /// deleted `id`s from the parameter after the statement's own.
    #[test]
    fn a_delete_and_what_goes_with_it_are_taken_apart() {
        let deleted = translate(
            "WITH \"expired\" AS (\n  DELETE FROM \"user\"\n  WHERE \"id\" = $1\n    AND ($2::text IS NULL OR \"xmin\"::text = $2)\n  RETURNING \"id\"\n), \"removed1\" AS (\n  DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"id\" FROM \"expired\")\n), \"grants_ended1\" AS (\n  DELETE FROM \"jadpo_grants\"\n  WHERE \"owner\" IN (SELECT \"id\" FROM \"expired\") AND \"connection\" IN ('drive')\n  RETURNING \"id\", \"connection\", \"owner\", \"access_token\", \"refresh_token\"\n), \"grants_revoking1\" AS (\n  INSERT INTO \"jadpo_grant_revocations\" (\"id\", \"connection\") SELECT \"id\", \"connection\" FROM \"grants_ended1\"\n  WHERE \"connection\" IN ('drive')\n)\nSELECT \"id\" FROM \"expired\"",
            &tables(),
        )
        .unwrap();
        assert_eq!(
            deleted.sql,
            "DELETE FROM \"user\"\n  WHERE \"id\" = ?1\n    AND (CAST(?2 AS TEXT) IS NULL OR CAST(\"jadpo_version\" AS TEXT) = ?2)\n  RETURNING \"id\""
        );
        assert_eq!(deleted.writes.as_deref(), Some("user"));
        assert_eq!(
            deleted.apart,
            Some(Apart {
                first: 3,
                entities: 1,
                reached: None,
                then: vec![
                    "DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"value\" FROM json_each(?3))".into(),
                    "INSERT INTO \"jadpo_grant_revocations\" (\"id\", \"connection\") SELECT \"id\", \"connection\" FROM \"jadpo_grants\"\n  WHERE \"owner\" IN (SELECT \"value\" FROM json_each(?3)) AND \"connection\" IN ('drive') AND \"connection\" IN ('drive')".into(),
                    "DELETE FROM \"jadpo_grants\"\n  WHERE \"owner\" IN (SELECT \"value\" FROM json_each(?3)) AND \"connection\" IN ('drive')".into(),
                ],
            })
        );
        // Any other write inside a `WITH` is still refused.
        assert_eq!(
            translate(
                "WITH \"gone\" AS (DELETE FROM \"todo\" RETURNING \"id\") SELECT \"id\" FROM \"gone\"",
                &tables()
            )
            .unwrap_err()
            .0,
            "a common table expression that writes has no SQLite form yet"
        );
    }

    /// A clean-up's batch picks its rows in a `WITH` of its own first, and
    /// is taken apart the same.
    #[test]
    fn a_batch_and_what_goes_with_it_are_taken_apart() {
        let deleted = translate(
            "WITH \"expired\" AS (\n  WITH \"jadpo_due\" AS (\n    SELECT \"id\"\n    FROM \"user\"\n    LIMIT 500\n    FOR UPDATE SKIP LOCKED\n  )\n  DELETE FROM \"user\"\n  WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_due\")\n  RETURNING \"id\"\n), \"removed1\" AS (\n  DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"id\" FROM \"expired\")\n)\nSELECT \"id\" FROM \"expired\"",
            &tables(),
        )
        .unwrap();
        assert!(
            deleted.sql.starts_with("WITH \"jadpo_due\" AS ("),
            "{}",
            deleted.sql
        );
        assert!(!deleted.sql.contains("SKIP LOCKED"), "{}", deleted.sql);
        assert_eq!(deleted.writes.as_deref(), Some("user"));
        assert_eq!(
            deleted.apart.expect("taken apart").then,
            vec![
                "DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"value\" FROM json_each(?1))".to_string()
            ]
        );
    }

    /// One that reaches other records through their references first
    /// finds them, from the deleted `id`s, by a recursive read.
    #[test]
    fn a_delete_s_reached_records_are_found_by_a_recursive_read() {
        let deleted = translate(
            "WITH RECURSIVE \"expired\" AS (\n  DELETE FROM \"user\"\n  WHERE \"id\" = $1\n  RETURNING \"id\"\n), \"reached\" (\"entity\", \"id\") AS (\n  SELECT 0, \"expired\".\"id\" FROM \"expired\"\n  UNION\n  SELECT \"edge\".\"entity\", \"edge\".\"id\"\n  FROM \"reached\"\n  JOIN (\n    SELECT 0 AS \"parent\", \"edge1\".\"owner_id\" AS \"parent_id\", 1 AS \"entity\", \"edge1\".\"id\" AS \"id\" FROM \"todo\" AS \"edge1\"\n  ) AS \"edge\" ON \"edge\".\"parent\" = \"reached\".\"entity\" AND \"edge\".\"parent_id\" = \"reached\".\"id\"\n), \"removed1\" AS (\n  DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"id\" FROM \"reached\" WHERE \"entity\" = 1)\n)\nSELECT \"id\" FROM \"expired\"",
            &tables(),
        )
        .unwrap();
        let apart = deleted.apart.expect("taken apart");
        assert_eq!((apart.first, apart.entities), (2, 2));
        assert_eq!(
            apart.reached.as_deref(),
            Some(
                "WITH RECURSIVE \"reached\" (\"entity\", \"id\") AS (\n  SELECT 0, \"value\" FROM json_each(?2)\n  UNION\n  SELECT \"edge\".\"entity\", \"edge\".\"id\"\n  FROM \"reached\"\n  JOIN (\n    SELECT 0 AS \"parent\", \"edge1\".\"owner_id\" AS \"parent_id\", 1 AS \"entity\", \"edge1\".\"id\" AS \"id\" FROM \"todo\" AS \"edge1\"\n  ) AS \"edge\" ON \"edge\".\"parent\" = \"reached\".\"entity\" AND \"edge\".\"parent_id\" = \"reached\".\"id\"\n) SELECT \"entity\", \"id\" FROM \"reached\""
            )
        );
        assert_eq!(
            apart.then,
            [
                "DELETE FROM \"jadpo_sessions\"\n  WHERE \"principal_id\" IN (SELECT \"value\" FROM json_each(?3))"
            ]
        );
    }

    #[test]
    fn now_is_the_time_as_d1_holds_an_instant() {
        assert_eq!(
            sql("UPDATE \"jadpo_sessions\" SET \"ends_at\" = now() WHERE \"id\" = $1"),
            "UPDATE \"jadpo_sessions\" SET \"ends_at\" = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE \"id\" = ?1"
        );
    }

    /// What the operator's commands, a passkey's rename and privacy
    /// requests need (chunk Q20d): the role D1 hasn't got, an array
    /// parameter's length, and a JSON value set or taken out by its path.
    #[test]
    fn a_role_an_array_s_length_and_a_json_path_have_sqlite_forms() {
        assert_eq!(
            sql("SELECT session_user, cardinality($1::text[]) = 0 FROM \"jadpo_sessions\""),
            "SELECT 'd1', json_array_length(?1) = 0 FROM \"jadpo_sessions\""
        );
        assert_eq!(
            sql(
                "UPDATE \"jadpo_sessions\" SET \"verifier\" = jsonb_set(\"verifier\", '{name}', to_jsonb($3::text)) WHERE \"id\" = $1"
            ),
            "UPDATE \"jadpo_sessions\" SET \"verifier\" = json_set(\"verifier\", '$.name', CAST(?3 AS TEXT)) WHERE \"id\" = ?1"
        );
        assert_eq!(
            sql(
                "UPDATE \"jadpo_sessions\" SET \"verifier\" = \"verifier\" #- ARRAY['keys', $2::text] WHERE \"id\" = $1"
            ),
            "UPDATE \"jadpo_sessions\" SET \"verifier\" = json_remove(\"verifier\", '$' || '.' || json_quote('keys') || '.' || json_quote(CAST(?2 AS TEXT))) WHERE \"id\" = ?1"
        );
        // An insert's alias isn't a function's name.
        assert_eq!(
            sql(
                "INSERT INTO \"jadpo_sessions\" AS used (\"id\") VALUES ($1) ON CONFLICT (\"id\") DO UPDATE SET \"id\" = used.\"id\""
            ),
            "INSERT INTO \"jadpo_sessions\" AS used (\"id\") VALUES (?1) ON CONFLICT (\"id\") DO UPDATE SET \"id\" = used.\"id\""
        );
    }
}
