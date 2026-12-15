//! The PostgreSQL text Jadpo writes, as tokens and parenthesised groups,
//! each token keeping the whitespace before it, so a statement translated
//! for SQLite keeps the layout `jadpo sql` prints.

use super::Untranslatable;

/// One token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tok {
    /// A keyword or an unquoted name, as written.
    Word(String),
    /// A quoted identifier, unescaped: `"user"` is `user`.
    Quoted(String),
    /// A string literal as SQLite writes it, quotes included: PostgreSQL's
    /// `E'a\\b'` is `'a\b'`.
    Str(String),
    Num(String),
    /// `$3` is `Param(3)`, written `?3`.
    Param(usize),
    /// An operator or punctuation other than a bracket: `::`, `,`, `.`,
    /// `=`, `<=`, `||`, `;`.
    Op(String),
}

impl Tok {
    /// Whether it is the keyword `word` (any case).
    pub(crate) fn is(&self, word: &str) -> bool {
        matches!(self, Tok::Word(w) if w.eq_ignore_ascii_case(word))
    }

    pub(crate) fn is_op(&self, op: &str) -> bool {
        matches!(self, Tok::Op(o) if o == op)
    }

    pub(crate) fn text(&self) -> String {
        match self {
            Tok::Word(w) => w.clone(),
            Tok::Quoted(name) => crate::sqlite::quoted(name),
            Tok::Str(s) | Tok::Num(s) | Tok::Op(s) => s.clone(),
            Tok::Param(n) => format!("?{n}"),
        }
    }
}

/// A token with the whitespace before it, or a parenthesised group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Tok {
        pre: String,
        tok: Tok,
    },
    /// `( … )`: the whitespace before `(`, what is inside, and the
    /// whitespace before `)`.
    Group {
        pre: String,
        inner: Vec<Node>,
        close: String,
    },
}

impl Node {
    pub(crate) fn tok(tok: Tok) -> Node {
        Node::Tok {
            pre: " ".into(),
            tok,
        }
    }

    pub(crate) fn bare(tok: Tok) -> Node {
        Node::Tok {
            pre: String::new(),
            tok,
        }
    }

    pub(crate) fn word(word: &str) -> Node {
        Node::tok(Tok::Word(word.into()))
    }

    pub(crate) fn group(inner: Vec<Node>) -> Node {
        Node::Group {
            pre: " ".into(),
            inner,
            close: String::new(),
        }
    }

    pub(crate) fn as_tok(&self) -> Option<&Tok> {
        match self {
            Node::Tok { tok, .. } => Some(tok),
            Node::Group { .. } => None,
        }
    }

    pub(crate) fn is(&self, word: &str) -> bool {
        self.as_tok().is_some_and(|tok| tok.is(word))
    }

    pub(crate) fn is_op(&self, op: &str) -> bool {
        self.as_tok().is_some_and(|tok| tok.is_op(op))
    }

    pub(crate) fn pre(&self) -> &str {
        match self {
            Node::Tok { pre, .. } | Node::Group { pre, .. } => pre,
        }
    }

    pub(crate) fn set_pre(&mut self, to: &str) {
        match self {
            Node::Tok { pre, .. } | Node::Group { pre, .. } => *pre = to.to_string(),
        }
    }

    /// Written out, with the whitespace before it.
    pub(crate) fn write(&self, out: &mut String) {
        match self {
            Node::Tok { pre, tok } => {
                out.push_str(pre);
                out.push_str(&tok.text());
            }
            Node::Group { pre, inner, close } => {
                out.push_str(pre);
                out.push('(');
                for node in inner {
                    node.write(out);
                }
                out.push_str(close);
                out.push(')');
            }
        }
    }
}

/// `nodes` written out.
pub(crate) fn write(nodes: &[Node]) -> String {
    let mut out = String::new();
    for node in nodes {
        node.write(&mut out);
    }
    out
}

/// The statement's tokens, nested by their parentheses.
pub(crate) fn parse(sql: &str) -> Result<Vec<Node>, Untranslatable> {
    let mut stack: Vec<(String, Vec<Node>)> = vec![(String::new(), Vec::new())];
    let chars: Vec<char> = sql.chars().collect();
    let mut at = 0;
    let mut pre = String::new();
    let refuse = |what: &str| Untranslatable(what.to_string());
    while let Some(&c) = chars.get(at) {
        // Whitespace and comments are kept with the token after them.
        if c.is_whitespace() {
            pre.push(c);
            at += 1;
            continue;
        }
        if c == '-' && chars.get(at + 1) == Some(&'-') {
            while let Some(&c) = chars.get(at) {
                if c == '\n' {
                    break;
                }
                pre.push(c);
                at += 1;
            }
            continue;
        }
        let push = |stack: &mut Vec<(String, Vec<Node>)>, pre: &mut String, tok: Tok| {
            if let Some((_, nodes)) = stack.last_mut() {
                nodes.push(Node::Tok {
                    pre: std::mem::take(pre),
                    tok,
                });
            }
        };
        match c {
            '(' => {
                stack.push((std::mem::take(&mut pre), Vec::new()));
                at += 1;
            }
            ')' => {
                if stack.len() < 2 {
                    return Err(refuse("a `)` with no `(`"));
                }
                let Some((open, inner)) = stack.pop() else {
                    return Err(refuse("a `)` with no `(`"));
                };
                if let Some((_, nodes)) = stack.last_mut() {
                    nodes.push(Node::Group {
                        pre: open,
                        inner,
                        close: std::mem::take(&mut pre),
                    });
                }
                at += 1;
            }
            '"' => {
                let mut name = String::new();
                at += 1;
                loop {
                    match chars.get(at) {
                        Some('"') if chars.get(at + 1) == Some(&'"') => {
                            name.push('"');
                            at += 2;
                        }
                        Some('"') => {
                            at += 1;
                            break;
                        }
                        Some(&c) => {
                            name.push(c);
                            at += 1;
                        }
                        None => return Err(refuse("an identifier with no closing quote")),
                    }
                }
                push(&mut stack, &mut pre, Tok::Quoted(name));
            }
            '\'' => {
                let (text, next) = string(&chars, at + 1, false)?;
                push(&mut stack, &mut pre, Tok::Str(sqlite_string(&text)));
                at = next;
            }
            'E' | 'e' if chars.get(at + 1) == Some(&'\'') => {
                let (text, next) = string(&chars, at + 2, true)?;
                push(&mut stack, &mut pre, Tok::Str(sqlite_string(&text)));
                at = next;
            }
            '$' if chars.get(at + 1).is_some_and(char::is_ascii_digit) => {
                let mut digits = String::new();
                at += 1;
                while let Some(&c) = chars.get(at) {
                    if !c.is_ascii_digit() {
                        break;
                    }
                    digits.push(c);
                    at += 1;
                }
                let number = digits
                    .parse::<usize>()
                    .map_err(|_| refuse("a parameter's number"))?;
                push(&mut stack, &mut pre, Tok::Param(number));
            }
            '$' => return Err(refuse("a dollar-quoted string")),
            c if c.is_ascii_digit() => {
                let mut number = String::new();
                while let Some(&c) = chars.get(at) {
                    if !(c.is_ascii_digit() || c == '.') {
                        break;
                    }
                    number.push(c);
                    at += 1;
                }
                push(&mut stack, &mut pre, Tok::Num(number));
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut word = String::new();
                while let Some(&c) = chars.get(at) {
                    if !(c.is_alphanumeric() || c == '_' || c == '$') {
                        break;
                    }
                    word.push(c);
                    at += 1;
                }
                push(&mut stack, &mut pre, Tok::Word(word));
            }
            _ => {
                // The longest operator that starts here.
                const OPS: [&str; 23] = [
                    "->>", "#>>", "::", "<=", ">=", "<>", "!=", "||", "->", "#>", "#-", "@>", "<@",
                    "&&", "!~", "~*", "<->", ",", ".", ";", "=", "<", ">",
                ];
                let rest: String = chars.iter().skip(at).take(3).collect();
                let op = OPS
                    .iter()
                    .filter(|op| rest.starts_with(**op))
                    .max_by_key(|op| op.len())
                    .map(|op| op.to_string())
                    .unwrap_or_else(|| c.to_string());
                at += op.chars().count();
                push(&mut stack, &mut pre, Tok::Op(op));
            }
        }
    }
    if stack.len() != 1 {
        return Err(refuse("a `(` with no `)`"));
    }
    let Some((_, mut nodes)) = stack.pop() else {
        return Err(refuse("nothing to translate"));
    };
    // What follows the last token is kept, so a trailing newline stays.
    if !pre.is_empty() {
        nodes.push(Node::Tok {
            pre,
            tok: Tok::Op(String::new()),
        });
    }
    Ok(nodes)
}

/// The string literal starting after its opening quote at `from`: its
/// value, and where the text after its closing quote starts. With
/// `escapes`, backslash escapes are read as PostgreSQL's `E'…'` reads them.
fn string(chars: &[char], from: usize, escapes: bool) -> Result<(String, usize), Untranslatable> {
    let mut value = String::new();
    let mut at = from;
    loop {
        match chars.get(at) {
            Some('\'') if chars.get(at + 1) == Some(&'\'') => {
                value.push('\'');
                at += 2;
            }
            Some('\'') => return Ok((value, at + 1)),
            Some('\\') if escapes => {
                let escaped = match chars.get(at + 1) {
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    Some('b') => '\u{8}',
                    Some('f') => '\u{c}',
                    Some(&other) => other,
                    None => return Err(Untranslatable("a string with no closing quote".into())),
                };
                value.push(escaped);
                at += 2;
            }
            Some(&c) => {
                value.push(c);
                at += 1;
            }
            None => return Err(Untranslatable("a string with no closing quote".into())),
        }
    }
}

/// `value` as a SQLite string literal: only a quote is doubled.
pub(crate) fn sqlite_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_comes_back_as_it_was_written() {
        let sql = "SELECT \"id\", ($1 IS NULL OR \"a\" = 'it''s')\n  FROM \"todo\" -- note\n  WHERE \"x\"::text = $15";
        let nodes = parse(sql).unwrap();
        assert_eq!(
            write(&nodes),
            sql.replace("$15", "?15").replace("$1 ", "?1 ")
        );
    }

    #[test]
    fn an_escaped_string_becomes_a_plain_one() {
        let nodes = parse("SELECT E'a\\\\b\\'c'").unwrap();
        assert_eq!(write(&nodes), "SELECT 'a\\b''c'");
    }

    #[test]
    fn unbalanced_brackets_are_refused() {
        assert!(parse("SELECT (1").is_err());
        assert!(parse("SELECT 1)").is_err());
    }
}
