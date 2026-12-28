//! Imports (area 1, "Imports", decided 2026-10-14; built in chunk 3.5).
//!
//! Every name a file uses that it doesn't declare comes in on a `use`
//! line, the file's own domain's included: `use shared/types { Pence }`
//! brings in a name from the folder holding its file, and `use menu` a
//! domain, whose actions, queries and fixtures are still called through
//! it (`menu.price_item(...)`). Built-ins are never imported, and a test
//! file sees everything its subject file declares. Loose files have no
//! layout, so no folders to import from.
//!
//! [`import_problems`] reads the file's own tree and, one name at a time,
//! the symbol table (docs/compiler-runtime.md §2.4). What a file uses is
//! read from its text, as written: an upper-case name is a type, an
//! entity, a failure or an event; a bare call names a function, action,
//! query or fixture; and the name before a dot owns what follows it, a
//! domain, a library or a connection. So a file's imports depend only on
//! its own text and the entries of the names it writes, never on another
//! file's text, and editing a body elsewhere rechecks nothing here.
//!
//! Each problem's edit is the one-step fix, and [`import_edits`] gives
//! every fix at once that `jadpo fmt` applies: it adds a missing import,
//! removes an unused one and moves a name to the folder it is in. The
//! formatter then sorts the lines. [`fix_imports`] applies them round by
//! round against a loaded project, for `jadpo fmt` and, later, the
//! language server.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{
    Db, File, Folder, ItemKind, Layout, Location, Ownership, Place, Project, RootFile, Symbol,
    location,
};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::SyntaxKind::*;
use jadpo_syntax::ast::AstNode;
use jadpo_syntax::{SyntaxNode, SyntaxToken};

use crate::case::starts_upper;
use crate::lookups::{Lookup, NameView};
use crate::std_lib::StdNames;
use crate::tree;

/// The rules whose edits `jadpo fmt` applies.
pub const FIXED_BY_FORMAT: [&str; 5] = [
    "import.duplicate",
    "import.missing",
    "import.unknown",
    "import.unneeded",
    "import.unused",
];

/// How a name is written, which says what it can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Role {
    /// An upper-case name where it stands first: a type, an entity, a
    /// failure or an event, `Pence` or `Todo.get`.
    Type,
    /// A bare call: `price_lines(...)`.
    Call,
    /// The name before a dot: `menu.price_item(...)`, `money.round(...)`.
    Qualifier,
    /// A bare name listed under root `policy { actions: { } }`, which
    /// names an action as `domain.action` (area 9): the listing is
    /// `policy.binding_invalid`'s to report, and the import that brought
    /// the name in counts as used, so it isn't a second report.
    PolicyAction,
    /// A bare name a threshold watches, `watches: greet` under
    /// `thresholds { }` (area 16): an action, query, schedule or
    /// subscriber of the file's own domain.
    Subject,
}

/// The first place a file writes a name that may come from elsewhere.
#[derive(Clone, Debug)]
struct Written {
    name: String,
    role: Role,
    start: u32,
    end: u32,
    /// For a name before a dot: whether what follows is called,
    /// `money.round(...)`, so the name can't be a local.
    called: bool,
}

/// One `use` line, read from the tree.
#[derive(Clone, Debug)]
pub struct UseLine {
    /// The `use` keyword's start and the end of the line's last token.
    pub start: u32,
    pub end: u32,
    /// The path's names, each with its byte range.
    pub path: Vec<(String, u32, u32)>,
    pub names: Option<UseNames>,
}

/// The braces of a `use` line.
#[derive(Clone, Debug)]
pub struct UseNames {
    /// The byte ranges of `{` and of `}`, when written.
    pub open: (u32, u32),
    pub close: Option<(u32, u32)>,
    /// Each name with its byte range, in written order.
    pub entries: Vec<(String, u32, u32)>,
}

impl UseLine {
    /// The path as written: `shared/types`.
    pub fn folder(&self) -> String {
        self.path
            .iter()
            .map(|(name, _, _)| name.as_str())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn path_span(&self) -> (u32, u32) {
        match (self.path.first(), self.path.last()) {
            (Some(first), Some(last)) => (first.1, last.2),
            _ => (self.start, self.end),
        }
    }
}

/// The `use` lines of a file, in source order.
pub fn use_lines(source: &SyntaxNode) -> Vec<UseLine> {
    source
        .children()
        .filter(|child| child.kind() == USE_DECL)
        .map(|line| {
            let span = tree::node_span("", &line);
            let path = line
                .children()
                .find(|child| child.kind() == USE_PATH)
                .into_iter()
                .flat_map(|path| path.children())
                .filter(|child| child.kind() == NAME_REF)
                .filter_map(|name| named(&name))
                .collect();
            let names = line
                .children()
                .find(|child| child.kind() == USE_NAMES)
                .map(|list| {
                    let brace = |kind| {
                        list.children_with_tokens()
                            .filter_map(|element| element.into_token())
                            .find(|token| token.kind() == kind)
                            .map(|token| range(&token))
                    };
                    UseNames {
                        open: brace(L_BRACE).unwrap_or((span.start, span.start)),
                        close: brace(R_BRACE),
                        entries: list
                            .children()
                            .filter(|child| child.kind() == NAME_REF)
                            .filter_map(|name| named(&name))
                            .collect(),
                    }
                });
            UseLine {
                start: span.start,
                end: span.end,
                path,
                names,
            }
        })
        .collect()
}

fn range(token: &SyntaxToken) -> (u32, u32) {
    (
        u32::from(token.text_range().start()),
        u32::from(token.text_range().end()),
    )
}

fn named(node: &SyntaxNode) -> Option<(String, u32, u32)> {
    let token = node
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| token.kind() == IDENT)?;
    let (start, end) = range(&token);
    Some((token.text().to_string(), start, end))
}

/// Every name the file writes that may come from elsewhere, at its first
/// use, in source order.
fn written(source: &SyntaxNode) -> Vec<Written> {
    let mut seen: BTreeSet<(String, Role)> = BTreeSet::new();
    let mut out = Vec::new();
    for node in source.descendants() {
        let found = match node.kind() {
            NAME_REF => name_ref_use(&node),
            MEMBER_KEY => member_key_use(&node),
            _ => None,
        };
        if let Some((name, role, start, end)) = found
            && seen.insert((name.clone(), role))
        {
            let called = role == Role::Qualifier
                && node.parent().is_some_and(|field| {
                    field.kind() == FIELD_EXPR
                        && field.parent().is_some_and(|call| {
                            call.kind() == CALL_EXPR && call.first_child().as_ref() == Some(&field)
                        })
                });
            out.push(Written {
                name,
                role,
                start,
                end,
                called,
            });
        }
    }
    out
}

fn name_ref_use(node: &SyntaxNode) -> Option<(String, Role, u32, u32)> {
    let (name, start, end) = named(node)?;
    let upper = starts_upper(&name);
    let parent = node.parent()?;
    let role = match parent.kind() {
        USE_PATH | USE_NAMES => return None,
        // Only a path's first name names something; the rest are members.
        PATH => {
            if parent.first_child().as_ref() != Some(node) || !upper {
                return None;
            }
            Role::Type
        }
        // `a.b`: `a` owns `b`, which is a member.
        FIELD_EXPR => {
            if parent.first_child().as_ref() != Some(node) || button_look(&parent) {
                return None;
            }
            if upper { Role::Type } else { Role::Qualifier }
        }
        CALL_EXPR if !upper => Role::Call,
        // An action a `tools` declaration lists is named as a call names
        // it (area 7, "Actions as tools for agents").
        LIST_EXPR if !upper && tools_listed(&parent) => Role::Call,
        MEMBER if !upper && threshold_subject(&parent) => Role::Subject,
        // A file helper's write names the store of files it writes to,
        // a connection, as its first argument (chunk 6.4b2).
        ARG if !upper && writes_to(&parent) => Role::Qualifier,
        // A test's fixture file names the store it keeps the file in
        // (area 13, "Files").
        ARG if !upper && fixture_store(&parent) => Role::Qualifier,
        _ if upper => Role::Type,
        _ => return None,
    };
    Some((name, role, start, end))
}

/// Whether `arg` is the store a file helper's write is given first:
/// `csv.write(store, ...)`, and `tsv`'s, `json_lines`'s and `json`'s.
fn writes_to(arg: &SyntaxNode) -> bool {
    let Some(list) = arg.parent().filter(|list| list.kind() == ARG_LIST) else {
        return false;
    };
    let first = list.children().find(|child| child.kind() == ARG);
    if first.as_ref() != Some(arg) || arg.children().any(|child| child.kind() == NAME) {
        return false;
    }
    let Some(call) = list.parent().filter(|call| call.kind() == CALL_EXPR) else {
        return false;
    };
    let Some(callee) = call
        .first_child()
        .filter(|callee| callee.kind() == FIELD_EXPR)
    else {
        return false;
    };
    let written: String = callee
        .text()
        .to_string()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    jadpo_std::batch::RowFormat::ALL
        .iter()
        .any(|format| written == format!("{}.write", format.namespace()))
}

/// Whether `arg` is `store:` in `fixture_file(..., store: imports)`.
fn fixture_store(arg: &SyntaxNode) -> bool {
    let named_store = arg
        .children()
        .find(|child| child.kind() == NAME)
        .is_some_and(|name| name.text() == "store");
    named_store
        && arg
            .parent()
            .filter(|list| list.kind() == ARG_LIST)
            .and_then(|list| list.parent())
            .filter(|call| call.kind() == CALL_EXPR)
            .and_then(|call| call.first_child())
            .is_some_and(|callee| {
                callee.kind() == NAME_REF && callee.text() == jadpo_std::files::FIXTURE_FILE
            })
}

/// Whether `key` is a store of files' line under a test's `fakes:`,
/// `imports: unavailable`: its one name is a connection's.
fn store_told(key: &SyntaxNode) -> bool {
    key.parent()
        .filter(|member| member.kind() == MEMBER)
        .and_then(|member| member.parent())
        .filter(|list| list.kind() == MEMBER_LIST)
        .and_then(|list| list.parent())
        .filter(|fakes| fakes.kind() == MEMBER)
        .and_then(|fakes| fakes.children().find(|child| child.kind() == MEMBER_KEY))
        .is_some_and(|fakes| fakes.text() == "fakes")
}

/// A dotted member key, `Todo.priority: ...`: its first name.
fn member_key_use(node: &SyntaxNode) -> Option<(String, Role, u32, u32)> {
    let names: Vec<SyntaxNode> = node
        .children()
        .filter(|child| child.kind() == NAME)
        .collect();
    if let [only] = names.as_slice()
        && store_told(node)
    {
        let (name, start, end) = named(only)?;
        if !starts_upper(&name) && name != jadpo_std::standard::ai::AI {
            return Some((name, Role::Qualifier, start, end));
        }
    }
    if let [only] = names.as_slice()
        && listed_action(node)
    {
        let (name, start, end) = named(only)?;
        return Some((name, Role::PolicyAction, start, end));
    }
    if names.len() < 2 {
        return None;
    }
    let (name, start, end) = named(&names[0])?;
    let role = if starts_upper(&name) {
        Role::Type
    } else {
        Role::Qualifier
    };
    Some((name, role, start, end))
}

/// Whether `member` is what a threshold under `thresholds { }` watches
/// by name, `watches: greet`.
fn threshold_subject(member: &SyntaxNode) -> bool {
    let named = member
        .children()
        .find(|child| child.kind() == MEMBER_KEY)
        .is_some_and(|key| key.text() == "watches");
    named
        && member
            .parent()
            .filter(|list| list.kind() == MEMBER_LIST)
            .and_then(|list| list.parent())
            .filter(|threshold| threshold.kind() == MEMBER)
            .and_then(|threshold| threshold.parent())
            .filter(|list| list.kind() == MEMBER_LIST)
            .and_then(|list| list.parent())
            .is_some_and(|decl| {
                decl.kind() == SINGLETON_DECL
                    && decl
                        .children_with_tokens()
                        .filter_map(|element| element.into_token())
                        .find(|token| !token.kind().is_trivia())
                        .is_some_and(|token| token.text() == crate::thresholds::THRESHOLDS)
            })
}

/// Whether `value` is how a page's button looks, `button:
/// Button.secondary` (area 22, "Buttons"): Jadpo's own, whatever the app
/// calls `Button`.
fn button_look(value: &SyntaxNode) -> bool {
    value.parent().is_some_and(|member| {
        member.kind() == MEMBER
            && member
                .children()
                .find(|child| child.kind() == MEMBER_KEY)
                .is_some_and(|key| key.text() == "button")
            && member
                .ancestors()
                .any(|node| matches!(node.kind(), JOURNEY_DECL | PAGE_DECL))
    })
}

/// Whether `list` is a `tools` declaration's `actions:`.
fn tools_listed(list: &SyntaxNode) -> bool {
    list.parent()
        .filter(|member| {
            member.kind() == MEMBER
                && member
                    .children()
                    .find(|child| child.kind() == MEMBER_KEY)
                    .is_some_and(|key| key.text() == "actions")
        })
        .and_then(|member| member.parent())
        .filter(|members| members.kind() == MEMBER_LIST)
        .and_then(|members| members.parent())
        .is_some_and(|decl| decl.kind() == TOOLS_DECL)
}

/// Whether `key` is a line's key under `policy { actions: { } }`.
fn listed_action(key: &SyntaxNode) -> bool {
    let actions = key
        .parent()
        .filter(|member| member.kind() == MEMBER)
        .and_then(|member| member.parent())
        .filter(|list| list.kind() == MEMBER_LIST)
        .and_then(|list| list.parent())
        .filter(|member| member.kind() == MEMBER);
    let Some(actions) = actions else {
        return false;
    };
    let named_actions = actions
        .children()
        .find(|child| child.kind() == MEMBER_KEY)
        .is_some_and(|key| key.text() == "actions");
    named_actions
        && actions
            .parent()
            .and_then(|list| list.parent())
            .is_some_and(|decl| {
                decl.kind() == SINGLETON_DECL
                    && decl
                        .children_with_tokens()
                        .filter_map(|element| element.into_token())
                        .find(|token| !token.kind().is_trivia())
                        .is_some_and(|token| token.text() == "policy")
            })
}

/// The folder a `use` line names to bring `symbol` in: `<domain>/<folder>`,
/// `shared/<folder>` or a root file. `None` for what nothing imports: a
/// test file's declarations, and the rest of the root folders'.
pub fn folder_of(symbol: &Symbol) -> Option<String> {
    if symbol.test || symbol.library.is_some() {
        return None;
    }
    match (&symbol.ownership, &symbol.place) {
        (Ownership::Domain(domain), Place::Folder(folder)) => {
            Some(format!("{domain}/{}", folder.name()))
        }
        (Ownership::Shared, Place::Folder(folder)) => Some(format!("shared/{}", folder.name())),
        (_, Place::RootFile(root)) => Some(root_name(*root).to_string()),
        _ => None,
    }
}

fn root_name(root: RootFile) -> &'static str {
    root.file_name().trim_end_matches(".jadpo")
}

/// What a written name brings in from elsewhere.
#[derive(Clone, Debug)]
enum Need {
    /// A declaration, by its symbol.
    Name(Box<Symbol>),
    /// A domain, for calls through it.
    Domain(String),
    /// A connection declared in `app.jadpo` (area 11).
    Connection(String),
    /// A package, by its name in code, for names written through it
    /// (area 11).
    Package(String),
}

/// Where a `use` line's path points.
enum Target {
    Domain(String),
    Folder(String),
    /// `use packages/postcodes` or `use shared/providers/acme_couriers`:
    /// a package, by its name in code.
    Package(String),
}

/// The file being checked, and how to read names from where it is.
struct Here<'a> {
    path: &'a str,
    text: &'a str,
    location: &'a Location,
    /// For a test file, its subject's path.
    subject: Option<String>,
    table: &'a dyn NameView,
    std: &'static StdNames,
    lines: Vec<UseLine>,
    /// Where a first `use` line goes.
    top: u32,
}

/// The import problems of one file.
#[salsa::tracked(returns(ref))]
pub fn import_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let path = file.path(db);
    let lines = use_lines(source.syntax());
    if project.layout(db) == Layout::Loose {
        return lines
            .iter()
            .map(|line| loose(path, file.text(db), line))
            .collect();
    }
    // An acceptance names what changed, and imports nothing (area 18).
    if crate::acceptances::files::is_acceptance(path) {
        return Vec::new();
    }
    let location = location(db, project, file);
    // A migration's decisions name what changed (`Todo.rank: { ... }`) in
    // a record `jadpo migrate new` writes; they import nothing.
    if location.place == Place::Migration {
        return Vec::new();
    }
    let lookup = Lookup::for_file(db, project, file);
    let here = Here {
        path,
        text: file.text(db),
        location,
        subject: location.test.then(|| path.replace(".test.jadpo", ".jadpo")),
        table: &lookup,
        std: StdNames::get(),
        top: top(source.syntax()),
        lines,
    };
    here.problems(&written(source.syntax()))
}

/// Whether a file may use a project name, for the editor's completion
/// (area 14, "Completion"), and how it comes in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Import {
    /// The file sees it already: it declares or imports it, or needs no
    /// import for it.
    Seen,
    /// The edit that imports it, as `jadpo fmt` would add it.
    Needs((u32, u32, String)),
    /// The file may not use it: another domain's private name, or domain
    /// code from `shared/`.
    Refused,
}

/// How each of `symbols` comes into `file`: what [`import_problems`]
/// would ask for if the file wrote its name.
pub fn imports_for(db: &dyn Db, project: Project, file: File, symbols: &[&Symbol]) -> Vec<Import> {
    with_here(db, project, file, |here| {
        symbols.iter().map(|symbol| here.import(symbol)).collect()
    })
    .unwrap_or_else(|| vec![Import::Seen; symbols.len()])
}

/// How each of `domains` comes into `file`, for calls through it.
pub fn domain_imports_for(
    db: &dyn Db,
    project: Project,
    file: File,
    domains: &[&str],
) -> Vec<Import> {
    with_here(db, project, file, |here| {
        domains
            .iter()
            .map(|domain| here.import_domain(domain))
            .collect()
    })
    .unwrap_or_else(|| vec![Import::Seen; domains.len()])
}

/// Runs `then` over `file`'s imports, as [`import_problems`] reads them;
/// `None` for a file that imports nothing (a loose project's, a
/// migration).
fn with_here<R>(
    db: &dyn Db,
    project: Project,
    file: File,
    then: impl FnOnce(&Here<'_>) -> R,
) -> Option<R> {
    let source = tree::source(db, file)?;
    if project.layout(db) == Layout::Loose {
        return None;
    }
    let location = location(db, project, file);
    if location.place == Place::Migration {
        return None;
    }
    let path = file.path(db);
    let lookup = Lookup::for_file(db, project, file);
    let here = Here {
        path,
        text: file.text(db),
        location,
        subject: location.test.then(|| path.replace(".test.jadpo", ".jadpo")),
        table: &lookup,
        std: StdNames::get(),
        top: top(source.syntax()),
        lines: use_lines(source.syntax()),
    };
    Some(then(&here))
}

/// Every edit `jadpo fmt` makes to a file's imports, from the problems
/// [`import_problems`] gives: the edits of each, leaving out any that
/// overlap one already chosen. Applying them and checking again converges
/// in a few rounds; the formatter then sorts the lines.
pub fn import_edits(problems: &[Diagnostic]) -> Vec<(u32, u32, String)> {
    let mut chosen: Vec<(u32, u32, String)> = Vec::new();
    for problem in problems {
        if !FIXED_BY_FORMAT.contains(&problem.rule.id) {
            continue;
        }
        let Some(next) = &problem.next else { continue };
        let edits: Vec<(u32, u32, String)> = next
            .edits
            .iter()
            .map(|edit| (edit.span.start, edit.span.end, edit.replacement.clone()))
            .collect();
        let clashes = edits.iter().any(|(start, end, _)| {
            chosen
                .iter()
                .any(|(s, e, _)| clash((*start, *end), (*s, *e)))
        });
        if !clashes {
            chosen.extend(edits);
        }
    }
    chosen
}

/// The text of the file at `path` with its imports fixed: each round
/// applies the edits [`import_edits`] chooses from its [`import_problems`]
/// and checks again, so what a round leaves, such as two names for one
/// new line, the next finishes; it stops when none is left, or before an
/// edit that would leave the file unparsable. `loaded` keeps the fixed
/// text. `None` when nothing changed, or no source file is at `path`.
pub fn fix_imports(loaded: &mut jadpo_db::Loaded, path: &str) -> Option<String> {
    let file = loaded.file(path)?;
    let project = loaded.project;
    let original = file.text(&loaded.db).clone();
    for _ in 0..16 {
        let problems = import_problems(&loaded.db, project, file);
        let edits = import_edits(problems);
        if edits.is_empty() {
            break;
        }
        let text = apply_edits(file.text(&loaded.db), edits);
        if jadpo_syntax::parse_file(&text).has_errors() {
            break;
        }
        loaded.set_text(path, text);
    }
    let fixed = file.text(&loaded.db);
    (*fixed != original).then(|| fixed.clone())
}

/// `text` with each `(start, end, replacement)` applied, from the end
/// back so earlier offsets stay right; an edit outside the text is left
/// out.
pub fn apply_edits(text: &str, mut edits: Vec<(u32, u32, String)>) -> String {
    edits.sort_by_key(|a| std::cmp::Reverse((a.0, a.1)));
    let mut out = text.to_string();
    for (start, end, replacement) in edits {
        let (start, end) = (start as usize, end as usize);
        if start <= end && end <= out.len() {
            out.replace_range(start..end, &replacement);
        }
    }
    out
}

/// Where a file's first `use` line goes: after the comments that open the
/// file up to a blank line, before the comments attached to its first
/// declaration.
fn top(source: &SyntaxNode) -> u32 {
    let Some(first) = source
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| !token.kind().is_trivia())
    else {
        return 0;
    };
    let mut at = u32::from(first.text_range().start());
    let mut token = first.prev_token();
    while let Some(trivia) = token {
        match trivia.kind() {
            WHITESPACE if trivia.text().matches('\n').count() >= 2 => break,
            WHITESPACE => {}
            COMMENT | DOC_COMMENT => at = u32::from(trivia.text_range().start()),
            _ => break,
        }
        token = trivia.prev_token();
    }
    at
}

fn loose(path: &str, text: &str, line: &UseLine) -> Diagnostic {
    let folder = line.folder();
    let (start, end) = line.path_span();
    Diagnostic::new(
        &rule::IMPORT_UNKNOWN,
        format!("`{folder}` isn't a folder here"),
    )
    .at(Span::new(path, start, end), "no layout")
    .reason("These files are checked without an `app.jadpo` above them, so they have no layout and no folders to import from: every name in them is seen without a `use` line.")
    .next("Remove this line, or check the file inside its project")
    .edit(
        {
            let (start, end) = whole_line(text, line);
            Span::new(path, start, end)
        },
        "",
    )
}

/// A whole `use` line, from the start of its line to the start of the
/// next.
fn whole_line(text: &str, line: &UseLine) -> (u32, u32) {
    let bytes = text.as_bytes();
    let mut start = line.start as usize;
    while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    let end = text[line.end as usize..]
        .find('\n')
        .map_or(text.len(), |i| line.end as usize + i + 1);
    (start as u32, end as u32)
}

/// Whether two edits can't both be applied: they overlap, two insertions
/// are at one place, or one inserts inside what the other replaces.
fn clash(a: (u32, u32), b: (u32, u32)) -> bool {
    let inside = |at: u32, (s, e): (u32, u32)| s < at && at < e;
    (a.0 < b.1 && b.0 < a.1)
        || (a.0 == a.1 && b.0 == b.1 && a.0 == b.0)
        || (a.0 == a.1 && inside(a.0, b))
        || (b.0 == b.1 && inside(b.0, a))
}

fn did_you_mean(near: Option<&str>) -> String {
    near.map_or_else(String::new, |near| format!(" Did you mean `{near}`?"))
}

impl Here<'_> {
    fn span(&self, start: u32, end: u32) -> Span {
        Span::new(self.path, start, end)
    }

    fn own_domain(&self) -> Option<&str> {
        self.location.ownership.domain()
    }

    /// How `symbol` comes into this file ([`imports_for`]).
    fn import(&self, symbol: &Symbol) -> Import {
        if !self.may_use(symbol) {
            return Import::Refused;
        }
        let imported = self.lines.iter().any(|line| {
            line.names.as_ref().is_some_and(|names| {
                names
                    .entries
                    .iter()
                    .any(|(name, _, _)| *name == symbol.name)
            })
        });
        if self.declared_here(symbol) || imported {
            return Import::Seen;
        }
        match folder_of(symbol) {
            Some(folder) => {
                let ((start, end), text) = self.add(&folder, Some(&symbol.name));
                Import::Needs((start, end, text))
            }
            None => Import::Seen,
        }
    }

    /// How the domain `domain` comes into this file
    /// ([`domain_imports_for`]).
    fn import_domain(&self, domain: &str) -> Import {
        if self.own_domain() == Some(domain) {
            return Import::Refused;
        }
        let imported = self
            .lines
            .iter()
            .any(|line| line.names.is_none() && line.folder() == domain);
        if imported {
            return Import::Seen;
        }
        let ((start, end), text) = self.add(domain, None);
        Import::Needs((start, end, text))
    }

    /// Whether `symbol` is declared in this file, or in the subject of a
    /// test file.
    fn declared_here(&self, symbol: &Symbol) -> bool {
        symbol.path == self.path || self.subject.as_deref() == Some(symbol.path.as_str())
    }

    /// Whether this file may use `symbol`: what resolution reports as
    /// private, or as domain code used from `shared/`, gets no import.
    fn may_use(&self, symbol: &Symbol) -> bool {
        let ownership = &self.location.ownership;
        if *ownership == Ownership::Shared {
            return symbol.ownership.domain().is_none();
        }
        let outside = *ownership == Ownership::Root
            && (self.path.starts_with("tests/") || symbol.kind == ItemKind::Fixture);
        match &symbol.ownership {
            Ownership::Domain(_) => symbol.visible_from(ownership) && !(outside && !symbol.public),
            _ => true,
        }
    }

    /// What a written name brings in, if it names something in the
    /// project.
    fn need(&self, written: &Written) -> Option<Need> {
        let name = written.name.as_str();
        match written.role {
            Role::Type => {
                if self.std.is_type(name) {
                    return None;
                }
                if self.table.is_package(name) {
                    // A connection in `app.jadpo` names its package by
                    // name and version, as the lock does, with no `use`
                    // line (area 11, "Connecting in `app.jadpo`").
                    if self.path == jadpo_db::PROJECT_FILE {
                        return None;
                    }
                    return self.package_needed(name);
                }
                // A name the file declares itself is its own, even when
                // another declaration of it is reported as a duplicate.
                let declared = self.table.declared(name);
                let symbol = declared
                    .iter()
                    .find(|symbol| symbol.library.is_none() && self.declared_here(symbol))
                    .or_else(|| declared.iter().find(|symbol| symbol.library.is_none()))?;
                Some(Need::Name(Box::new(symbol.clone())))
            }
            // A bare call reaches only the file's own domain; one into
            // another domain is resolution's to report.
            Role::Call => {
                let symbol = self.table.declared(name).iter().find(|symbol| {
                    symbol.library.is_none()
                        && symbol.ownership == self.location.ownership
                        && matches!(
                            symbol.kind,
                            ItemKind::Function
                                | ItemKind::Action
                                | ItemKind::Query
                                | ItemKind::Fixture
                        )
                })?;
                Some(Need::Name(Box::new(symbol.clone())))
            }
            Role::PolicyAction => None,
            // A threshold watches its own domain's declarations only; one
            // of another domain is the threshold's to report.
            Role::Subject => {
                let symbol = self.table.declared(name).iter().find(|symbol| {
                    symbol.library.is_none()
                        && symbol.ownership == self.location.ownership
                        && matches!(
                            symbol.kind,
                            ItemKind::Action
                                | ItemKind::Query
                                | ItemKind::Schedule
                                | ItemKind::Subscriber
                        )
                })?;
                Some(Need::Name(Box::new(symbol.clone())))
            }
            Role::Qualifier => {
                if self.std.reserved(name) {
                    return None;
                }
                if self.table.is_domain(name) {
                    return Some(Need::Domain(name.to_string()));
                }
                if let Some(library) = self.table.library(name) {
                    return Some(Need::Name(Box::new(library.clone())));
                }
                if self.table.is_connection(name) {
                    return Some(Need::Connection(name.to_string()));
                }
                None
            }
        }
    }

    fn problems(&self, written: &[Written]) -> Vec<Diagnostic> {
        let needs: Vec<(&Written, Need)> = written
            .iter()
            .filter_map(|w| Some((w, self.need(w)?)))
            .collect();
        // What the file uses, whether or not it needs an import for it.
        let used_names: BTreeSet<&str> = needs
            .iter()
            .filter_map(|(_, need)| match need {
                Need::Name(symbol) => Some(symbol.name.as_str()),
                Need::Connection(name) => Some(name.as_str()),
                Need::Domain(_) | Need::Package(_) => None,
            })
            .chain(
                written
                    .iter()
                    .filter(|w| w.role == Role::PolicyAction)
                    .map(|w| w.name.as_str()),
            )
            .collect();
        let used_domains: BTreeSet<&str> = needs
            .iter()
            .filter_map(|(_, need)| match need {
                Need::Domain(domain) => Some(domain.as_str()),
                _ => None,
            })
            .collect();
        let used_packages: BTreeSet<&str> = needs
            .iter()
            .filter_map(|(_, need)| match need {
                Need::Package(package) => Some(package.as_str()),
                _ => None,
            })
            .collect();
        // A name the file writes that names nothing is resolution's to
        // report; while one does, it may be a misspelling of an import, so
        // no import is called unused and `jadpo fmt` removes none.
        let unresolved = written.iter().any(|w| match w.role {
            Role::Type => {
                !self.std.is_type(&w.name)
                    && !self.table.is_package(&w.name)
                    && self.table.declared(&w.name).is_empty()
            }
            Role::Call => {
                self.table.declared(&w.name).is_empty() && self.std.namespace_of(&w.name).is_none()
            }
            Role::PolicyAction | Role::Subject => self.table.declared(&w.name).is_empty(),
            Role::Qualifier => {
                w.called
                    && !self.std.reserved(&w.name)
                    && !self.table.is_domain(&w.name)
                    && !self.table.is_connection(&w.name)
                    && self.table.declared(&w.name).is_empty()
            }
        });
        let mut out = Vec::new();
        let mut imported: BTreeMap<String, (u32, u32)> = BTreeMap::new();
        let mut domains: BTreeMap<String, usize> = BTreeMap::new();
        let mut packages: BTreeMap<String, usize> = BTreeMap::new();
        let mut folders: BTreeMap<String, usize> = BTreeMap::new();
        for (index, line) in self.lines.iter().enumerate() {
            // A package reads only its own code (area 11, "What package
            // code may do"): a line naming anything else reaches the app.
            if let Some(home) = self.location.ownership.package()
                && !matches!(self.target(line), Ok(Target::Package(ref code)) if *code == home.code)
            {
                for (name, start, end) in line.names.iter().flat_map(|n| &n.entries) {
                    imported.entry(name.clone()).or_insert((*start, *end));
                }
                out.push(self.reads_app_line(index, home));
                continue;
            }
            let target = match self.target(line) {
                Ok(target) => target,
                Err(problem) => {
                    // A line that names no folder still says which names
                    // the file meant to import.
                    for (name, start, end) in line.names.iter().flat_map(|n| &n.entries) {
                        imported.entry(name.clone()).or_insert((*start, *end));
                    }
                    out.push(*problem);
                    continue;
                }
            };
            match target {
                Target::Package(package) => {
                    if let Some(&first) = packages.get(&package) {
                        out.push(self.duplicate_line(index, first));
                    } else if !used_packages.contains(package.as_str()) && !unresolved {
                        out.push(self.unused_package(index, &package));
                    }
                    packages.entry(package).or_insert(index);
                }
                Target::Domain(domain) => {
                    if let Some(&first) = domains.get(&domain) {
                        out.push(self.duplicate_line(index, first));
                    } else if self.own_domain() == Some(domain.as_str()) {
                        out.push(self.own_domain_line(index, &domain));
                    } else if !used_domains.contains(domain.as_str()) && !unresolved {
                        out.push(self.unused_domain(index, &domain));
                    }
                    domains.entry(domain).or_insert(index);
                }
                Target::Folder(folder) => {
                    let names = line.names.as_ref().map_or(&[][..], |n| &n.entries[..]);
                    if let Some(&first) = folders.get(&folder) {
                        for (name, start, end) in names {
                            imported.entry(name.clone()).or_insert((*start, *end));
                        }
                        out.push(self.duplicate_line(index, first));
                        continue;
                    }
                    folders.insert(folder.clone(), index);
                    if names.is_empty() {
                        out.push(self.empty_line(index, &folder));
                        continue;
                    }
                    for (entry, (name, start, end)) in names.iter().enumerate() {
                        let span = (*start, *end);
                        if let Some(first) = imported.get(name) {
                            out.push(self.duplicate_name(index, entry, name, *first));
                            continue;
                        }
                        imported.insert(name.clone(), span);
                        if let Some(problem) =
                            self.check_name(index, entry, &folder, name, span, &used_names)
                            && !(unresolved && problem.rule.id == rule::IMPORT_UNUSED.id)
                        {
                            out.push(problem);
                        }
                    }
                }
            }
        }
        for (written, need) in &needs {
            match need {
                Need::Name(symbol) => {
                    if self.declared_here(symbol)
                        || imported.contains_key(&symbol.name)
                        || !self.may_use(symbol)
                    {
                        continue;
                    }
                    let Some(folder) = folder_of(symbol) else {
                        continue;
                    };
                    out.push(self.missing(written, &folder, Some(symbol)));
                }
                Need::Connection(name) => {
                    if !imported.contains_key(name) {
                        out.push(self.missing(written, "app", None));
                    }
                }
                Need::Domain(domain) => {
                    if self.own_domain() != Some(domain.as_str()) && !domains.contains_key(domain) {
                        out.push(self.missing_domain(written, domain));
                    }
                }
                Need::Package(package) => {
                    if !packages.contains_key(package) {
                        out.push(self.missing_package(written, package));
                    }
                }
            }
        }
        out
    }

    /// What a line's path names, or why it names nothing.
    fn target(&self, line: &UseLine) -> Result<Target, Box<Diagnostic>> {
        let parts: Vec<&str> = line.path.iter().map(|(name, _, _)| name.as_str()).collect();
        let folder = line.folder();
        let (start, end) = line.path_span();
        let span = self.span(start, end);
        let roots: Vec<&str> = RootFile::ALL.iter().map(|root| root_name(*root)).collect();
        let first = parts.first().copied().unwrap_or_default();
        let domain = self.table.is_domain(first);
        let fail = |message: String, label: &str, reason: String, next: String| {
            Box::new(
                Diagnostic::new(&rule::IMPORT_UNKNOWN, message)
                    .at(span.clone(), label)
                    .reason(reason)
                    .next(next),
            )
        };
        let edit = |problem: Box<Diagnostic>, segment: usize, near: Option<&str>| match (
            near,
            line.path.get(segment),
        ) {
            (Some(near), Some((_, s, e))) => Box::new(problem.edit(self.span(*s, *e), near)),
            _ => problem,
        };
        if let Some(target) = self.package_target(line, &parts, &span) {
            return target;
        }
        match (parts.len(), line.names.is_some()) {
            (1, false) if domain => Ok(Target::Domain(first.to_string())),
            (1, true) if roots.contains(&first) => Ok(Target::Folder(first.to_string())),
            (2, true) if first == "shared" => {
                match Folder::from_name(parts[1]).filter(|f| Folder::SHARED.contains(f)) {
                    Some(_) => Ok(Target::Folder(folder)),
                    None => {
                        let near = nearest(parts[1], Folder::SHARED.iter().map(|f| f.name()));
                        let problem = fail(
                            format!("`{folder}` isn't a folder of `shared/`"),
                            "not a folder",
                            format!(
                                "`shared/` holds only `types/`, `libraries/` and `failures/`: what every domain may use.{}",
                                did_you_mean(near)
                            ),
                            match near {
                                Some(near) => format!("Use `shared/{near}` instead of `{folder}`"),
                                None => "Import from `shared/types`, `shared/libraries` or `shared/failures`".to_string(),
                            },
                        );
                        Err(edit(problem, 1, near))
                    }
                }
            }
            (2, true) if domain => {
                if Folder::from_name(parts[1]).is_some_and(|f| Folder::DOMAIN.contains(&f)) {
                    return Ok(Target::Folder(folder));
                }
                let near = nearest(parts[1], Folder::DOMAIN.iter().map(|f| f.name()));
                let folders: Vec<String> = Folder::DOMAIN
                    .iter()
                    .map(|folder| format!("`{}`", folder.name()))
                    .collect();
                let problem = fail(
                    format!("`{folder}` isn't a folder"),
                    "not a folder",
                    format!(
                        "A domain's names come from its folders: {}.{}",
                        crate::and_list(&folders),
                        did_you_mean(near)
                    ),
                    match near {
                        Some(near) => format!("Use `{first}/{near}` instead of `{folder}`"),
                        None => format!("Name one of `{first}`'s folders"),
                    },
                );
                Err(edit(problem, 1, near))
            }
            (1, true) if domain => Err(fail(
                format!("`{first}` is a domain, not a folder"),
                "a domain",
                format!(
                    "`use {first}` brings in the domain for calls such as `{first}.<action>(...)`; its names come in by folder, such as `use {first}/types {{ ... }}`."
                ),
                format!("Import the names from the folders under `{first}/` that hold them"),
            )),
            (1 | 2, false) if first == "shared" || roots.contains(&first) || domain => Err(fail(
                format!("`use {folder}` names nothing to bring in"),
                "no names",
                format!(
                    "A folder's `use` line lists the names the file takes from it, in braces: `use {folder} {{ Name }}`."
                ),
                format!("List the names after `{folder}`, in braces"),
            )),
            _ if first == "shared" || roots.contains(&first) || domain => Err(fail(
                format!("`{folder}` isn't a folder Jadpo imports from"),
                "not a folder",
                "A `use` line names a domain (`use <domain>`), a domain's folder (`use <domain>/types { ... }`), a folder of `shared/` (`use shared/types { ... }`) or a root file (`use app { ... }`).".to_string(),
                "Name the folder that holds the names".to_string(),
            )),
            _ => {
                let all = self.table.all();
                let mut starts: Vec<String> = all.domains.iter().cloned().collect();
                starts.push("shared".to_string());
                starts.extend(roots.iter().map(|root| root.to_string()));
                let near = nearest(first, starts.iter().map(String::as_str)).map(str::to_string);
                let domains: Vec<String> =
                    all.domains.iter().map(|domain| format!("`{domain}`")).collect();
                let listed = match domains.len() {
                    0 => String::new(),
                    1 => format!(" This project's one domain is {}.", domains[0]),
                    _ => format!(" This project's domains are {}.", crate::and_list(&domains)),
                };
                let problem = fail(
                    format!("`{first}` isn't a domain"),
                    "not a domain",
                    format!(
                        "A `use` line starts with a domain, `shared` or a root file such as `app`.{listed}{}",
                        did_you_mean(near.as_deref())
                    ),
                    match &near {
                        Some(near) => format!("Use `{near}` instead of `{first}`"),
                        None => "Import from a domain, `shared/` or a root file".to_string(),
                    },
                );
                Err(edit(problem, 0, near.as_deref()))
            }
        }
    }

    /// One name on a folder's line.
    fn check_name(
        &self,
        index: usize,
        entry: usize,
        folder: &str,
        name: &str,
        (start, end): (u32, u32),
        used: &BTreeSet<&str>,
    ) -> Option<Diagnostic> {
        let span = self.span(start, end);
        if self.std.is_type(name) || self.std.reserved(name) {
            let what = if self.std.is_type(name) {
                "a built-in type"
            } else {
                "a standard-library namespace"
            };
            return Some(self.unneeded(
                index,
                entry,
                format!("`{name}` is built in"),
                format!(
                    "`{name}` is {what}: built-ins are part of the language and are never imported."
                ),
            ));
        }
        let declared = self.table.declared(name);
        if let Some(symbol) = declared.iter().find(|symbol| self.declared_here(symbol)) {
            let (message, reason) = if symbol.path == self.path {
                (
                    format!("`{name}` is declared in this file"),
                    "A file sees what it declares without importing it.".to_string(),
                )
            } else {
                let subject = symbol.path.rsplit('/').next().unwrap_or(&symbol.path);
                (
                    format!("`{name}` is declared in this test's subject"),
                    format!(
                        "A test file sees everything its subject declares without importing it, and `{name}` is in `{subject}`."
                    ),
                )
            };
            return Some(self.unneeded(index, entry, message, reason));
        }
        if declared.is_empty() {
            if self.table.is_connection(name) {
                if folder == "app" {
                    return (!used.contains(name)).then(|| self.unused_name(index, entry, name));
                }
                return Some(
                    Diagnostic::new(&rule::IMPORT_UNKNOWN, format!("`{name}` isn't in `{folder}`"))
                        .at(span, "not in this folder")
                        .reason(format!(
                            "`{name}` is a connection, declared in `app.jadpo`, so it comes in from `app`."
                        ))
                        .next(format!("Import `{name}` from `app`")),
                );
            }
            let all = self.table.all();
            let near = nearest(
                name,
                all.declarations
                    .iter()
                    .filter(|(_, found)| found.iter().any(|s| folder_of(s).is_some()))
                    .map(|(name, _)| name.as_str()),
            )
            .map(str::to_string);
            let problem = Diagnostic::new(&rule::IMPORT_UNKNOWN, format!("`{name}` isn't declared"))
                .at(span.clone(), "not declared")
                .reason(format!(
                    "Nothing in this project is called `{name}`, so this line brings in nothing by that name.{}",
                    did_you_mean(near.as_deref())
                ));
            return Some(match near {
                Some(near) => problem
                    .next(format!("Use `{near}` instead of `{name}`"))
                    .edit(span, near),
                None => problem.next(format!("Remove `{name}` from this line")),
            });
        }
        let Some(symbol) = declared.iter().find(|symbol| symbol.library.is_none()) else {
            let library = declared
                .iter()
                .find_map(|symbol| symbol.library.as_ref())
                .map(|(library, _)| library.clone())
                .unwrap_or_default();
            return Some(
                Diagnostic::new(
                    &rule::IMPORT_UNKNOWN,
                    format!("`{name}` is a function in library `{library}`"),
                )
                .at(span.clone(), "a library function")
                .reason(format!(
                    "A library comes in whole, by its name, and its functions are called through it: `{library}.{name}(...)`."
                ))
                .next(format!("Import `{library}` instead"))
                .edit(span, library),
            );
        };
        match folder_of(symbol) {
            Some(home) if home == folder => {
                (!used.contains(name)).then(|| self.unused_name(index, entry, name))
            }
            Some(home) => Some(self.wrong_folder(index, entry, name, folder, &home, symbol)),
            None => Some(
                Diagnostic::new(
                    &rule::IMPORT_UNKNOWN,
                    format!("`{name}` can't be imported"),
                )
                .at(span, "not importable")
                .reason(format!(
                    "Names come in from a domain's folders, `shared/` and the root files; `{name}` is {} in `{}`, which nothing imports from.",
                    symbol.kind.with_a(),
                    symbol.path
                ))
                .next(format!("Remove `{name}` from this line"))
                .edit(self.span_of(&self.remove_entry(index, entry)), ""),
            ),
        }
    }

    fn missing(&self, written: &Written, folder: &str, symbol: Option<&Symbol>) -> Diagnostic {
        let name = &written.name;
        let what = match symbol {
            Some(symbol) => format!("{} in `{}`", symbol.kind.with_a(), symbol.path),
            None => "a connection in `app.jadpo`".to_string(),
        };
        let (at, insert) = self.add(folder, Some(name));
        let line = format!("use {folder} {{ {name} }}");
        let next = if self.line_for(folder).is_some() {
            format!(
                "Add `{name}` to `use {folder} {{ ... }}`, or run `jadpo fmt`, which adds every missing import"
            )
        } else {
            format!("Add `{line}`, or run `jadpo fmt`, which adds every missing import")
        };
        Diagnostic::new(&rule::IMPORT_MISSING, format!("`{name}` isn't imported"))
            .at(self.span(written.start, written.end), "not imported")
            .reason(format!(
                "Every name a file uses that it doesn't declare comes in on a `use` line, so a reader sees where it lives; `{name}` is {what}."
            ))
            .next(next)
            .edit(self.span(at.0, at.1), insert)
    }

    fn missing_domain(&self, written: &Written, domain: &str) -> Diagnostic {
        let (at, insert) = self.add(domain, None);
        Diagnostic::new(&rule::IMPORT_MISSING, format!("`{domain}` isn't imported"))
            .at(self.span(written.start, written.end), "not imported")
            .reason(format!(
                "A call into another domain names it, and the domain comes in on a `use` line of its own: `use {domain}`."
            ))
            .next(format!(
                "Add `use {domain}`, or run `jadpo fmt`, which adds every missing import"
            ))
            .edit(self.span(at.0, at.1), insert)
    }

    fn unused_name(&self, index: usize, entry: usize, name: &str) -> Diagnostic {
        let (_, start, end) = self.entry(index, entry);
        let only = self.entries(index).len() == 1;
        Diagnostic::new(
            &rule::IMPORT_UNUSED,
            format!("`{name}` is imported but not used"),
        )
        .at(self.span(start, end), "not used")
        .reason(format!(
            "A `use` line lists only the names its file uses, so each says where it comes from; nothing here uses `{name}`."
        ))
        .next(if only {
            "Remove this line".to_string()
        } else {
            format!("Remove `{name}` from this line")
        })
        .edit(self.span_of(&self.remove_entry(index, entry)), "")
    }

    /// What a name written through package `name` needs: the package's
    /// `use` line, unless the file is the package's own code, which writes
    /// its names bare.
    fn package_needed(&self, name: &str) -> Option<Need> {
        if self
            .location
            .ownership
            .package()
            .is_some_and(|home| home.code == name)
        {
            return None;
        }
        // The built-in `Matter` package is written through its name with
        // no `use` line, as a type built into Jadpo is (area 19, "Matter
        // types").
        if self
            .table
            .all()
            .homes
            .get(name)
            .is_some_and(|homes| homes.iter().any(|home| home.builtin))
        {
            return None;
        }
        Some(Need::Package(name.to_string()))
    }

    /// The package `name`'s `use` path: where it is installed, or the
    /// app's own integration.
    fn package_path(&self, name: &str) -> String {
        self.table
            .all()
            .homes
            .get(name)
            .and_then(|homes| homes.first())
            .map_or_else(
                || format!("{}/{}", jadpo_db::PACKAGES, crate::case::to_snake(name)),
                |home| home.use_path(),
            )
    }

    /// A `use` line naming a package, `use packages/postcodes` or `use
    /// shared/providers/acme_couriers`: the package, or why it names none.
    /// `None` for a line that doesn't start like one.
    #[allow(clippy::type_complexity)]
    fn package_target(
        &self,
        line: &UseLine,
        parts: &[&str],
        span: &Span,
    ) -> Option<Result<Target, Box<Diagnostic>>> {
        let (installed, name) = match parts {
            [jadpo_db::PACKAGES, rest @ ..] => (true, rest),
            ["shared", jadpo_db::PROVIDERS, rest @ ..] => (false, rest),
            _ => return None,
        };
        let folder = line.folder();
        let homes = &self.table.all().homes;
        let found = match name {
            [name] if line.names.is_none() => homes
                .values()
                .flatten()
                .find(|home| home.name == *name && home.installed == installed && !home.builtin),
            _ => None,
        };
        if let Some(home) = found {
            return Some(Ok(Target::Package(home.code.clone())));
        }
        let shape = match (name, line.names.is_some()) {
            ([_], false) => None,
            _ => Some(format!(
                "A package comes in whole, by its folder's name, `use {}`: what it offers is then written through its name, `<Package>.<name>`.",
                if installed {
                    "packages/<name>"
                } else {
                    "shared/providers/<name>"
                }
            )),
        };
        let reason = shape.unwrap_or_else(|| {
            let held: Vec<String> = homes
                .values()
                .flatten()
                .filter(|home| home.installed == installed && !home.builtin)
                .map(|home| format!("`{}`", home.use_path()))
                .collect();
            let listed = match held.len() {
                0 => String::new(),
                _ => format!(" This project has {}.", crate::and_list(&held)),
            };
            if installed {
                format!("`packages/` holds the installed packages, and none is in `{folder}/`.{listed}")
            } else {
                format!("`shared/providers/` holds the app's own integrations, and none is in `{folder}/`.{listed}")
            }
        });
        Some(Err(Box::new(
            Diagnostic::new(&rule::IMPORT_UNKNOWN, format!("`{folder}` isn't a package"))
                .at(span.clone(), "not a package")
                .reason(reason)
                .next("Name a package the project holds, or install it with `jadpo package add`"),
        )))
    }

    /// `package.reads_app` for a `use` line in a package's code that names
    /// anything but the package itself.
    fn reads_app_line(&self, index: usize, home: &jadpo_db::PackageHome) -> Diagnostic {
        let line = &self.lines[index];
        let (start, end) = line.path_span();
        let folder = line.folder();
        Diagnostic::new(
            &rule::PACKAGE_READS_APP,
            format!("`use {folder}` reads the app, outside package `{}`", home.code),
        )
        .at(self.span(start, end), "outside the package")
        .reason(format!(
            "A package reads only its own code, which it writes bare with no `use` line, so it means the same in every app that installs it, and the verifier, which checks it with no app, checks what each app runs. `{folder}` belongs to the app, not to `{}`.",
            home.folder
        ))
        .next(
            "Remove the line, and declare what the package needs in its own folders; a value of the app's comes in as an argument of one of the package's types",
        )
    }

    fn missing_package(&self, written: &Written, package: &str) -> Diagnostic {
        let path = self.package_path(package);
        let (at, insert) = self.add(&path, None);
        Diagnostic::new(&rule::IMPORT_MISSING, format!("`{package}` isn't imported"))
            .at(self.span(written.start, written.end), "not imported")
            .reason(format!(
                "A package's names are written through it, and the package comes in on a `use` line of its own, which says where it is: `use {path}`."
            ))
            .next(format!(
                "Add `use {path}`, or run `jadpo fmt`, which adds every missing import"
            ))
            .edit(self.span(at.0, at.1), insert)
    }

    fn unused_package(&self, index: usize, package: &str) -> Diagnostic {
        let line = &self.lines[index];
        let (start, end) = line.path_span();
        Diagnostic::new(
            &rule::IMPORT_UNUSED,
            format!("`{}` is imported but not used", line.folder()),
        )
        .at(self.span(start, end), "nothing written through it")
        .reason(format!(
            "`use {}` brings in package `{package}` for names such as `{package}.<name>`, and this file writes none.",
            line.folder()
        ))
        .next("Remove this line")
        .edit(self.span_of(&self.whole_line(index)), "")
    }

    fn unused_domain(&self, index: usize, domain: &str) -> Diagnostic {
        let line = &self.lines[index];
        let (start, end) = line.path_span();
        Diagnostic::new(
            &rule::IMPORT_UNUSED,
            format!("`{domain}` is imported but not used"),
        )
        .at(self.span(start, end), "no calls through it")
        .reason(format!(
            "`use {domain}` brings in a domain for calls such as `{domain}.<action>(...)`, and this file makes none."
        ))
        .next("Remove this line")
        .edit(self.span_of(&self.whole_line(index)), "")
    }

    fn own_domain_line(&self, index: usize, domain: &str) -> Diagnostic {
        let line = &self.lines[index];
        let (start, end) = line.path_span();
        Diagnostic::new(
            &rule::IMPORT_UNNEEDED,
            format!("`{domain}` is this file's own domain"),
        )
        .at(self.span(start, end), "own domain")
        .reason(format!(
            "Your own domain's actions and queries are called bare, so `use {domain}` brings in nothing; its names come in by folder, such as `use {domain}/types {{ ... }}`."
        ))
        .next("Remove this line")
        .edit(self.span_of(&self.whole_line(index)), "")
    }

    fn empty_line(&self, index: usize, folder: &str) -> Diagnostic {
        let line = &self.lines[index];
        let (start, end) = line.path_span();
        Diagnostic::new(
            &rule::IMPORT_UNUSED,
            format!("`use {folder}` brings in nothing"),
        )
        .at(self.span(start, end), "no names")
        .reason(format!(
            "The braces list the names the file takes from `{folder}`, and they're empty."
        ))
        .next("Remove this line")
        .edit(self.span_of(&self.whole_line(index)), "")
    }

    fn unneeded(&self, index: usize, entry: usize, message: String, reason: String) -> Diagnostic {
        let (name, start, end) = self.entry(index, entry);
        let only = self.entries(index).len() == 1;
        Diagnostic::new(&rule::IMPORT_UNNEEDED, message)
            .at(self.span(start, end), "needs no import")
            .reason(reason)
            .next(if only {
                "Remove this line".to_string()
            } else {
                format!("Remove `{name}` from this line")
            })
            .edit(self.span_of(&self.remove_entry(index, entry)), "")
    }

    fn duplicate_name(
        &self,
        index: usize,
        entry: usize,
        name: &str,
        first: (u32, u32),
    ) -> Diagnostic {
        let (_, start, end) = self.entry(index, entry);
        Diagnostic::new(
            &rule::IMPORT_DUPLICATE,
            format!("`{name}` is imported twice"),
        )
        .at(self.span(start, end), "imported again")
        .also(self.span(first.0, first.1), "first imported here")
        .reason("Each name is imported once, on the line of the folder that holds it.")
        .next(format!("Remove this `{name}`"))
        .edit(self.span_of(&self.remove_entry(index, entry)), "")
    }

    fn duplicate_line(&self, index: usize, first: usize) -> Diagnostic {
        let line = &self.lines[index];
        let folder = line.folder();
        let (start, end) = line.path_span();
        let (first_start, first_end) = self.lines[first].path_span();
        let problem = Diagnostic::new(
            &rule::IMPORT_DUPLICATE,
            format!("`{folder}` has two `use` lines"),
        )
        .at(self.span(start, end), "a second line")
        .also(self.span(first_start, first_end), "first line")
        .reason(format!(
            "Each folder has one `use` line, listing every name the file takes from it; `use {folder}` is written twice."
        ));
        let moved: Vec<&str> = self
            .entries(index)
            .iter()
            .map(|(name, _, _)| name.as_str())
            .filter(|name| !self.entries(first).iter().any(|(n, _, _)| n == name))
            .collect();
        let removal = self.span_of(&self.whole_line(index));
        if moved.is_empty() {
            return problem.next("Remove the second line").edit(removal, "");
        }
        let (at, insert) = self.insert_names(first, &moved);
        problem
            .next(format!("Move its names onto the first `{folder}` line"))
            .edit(self.span(at.0, at.1), insert)
            .edit(removal, "")
    }

    fn wrong_folder(
        &self,
        index: usize,
        entry: usize,
        name: &str,
        folder: &str,
        home: &str,
        symbol: &Symbol,
    ) -> Diagnostic {
        let (_, start, end) = self.entry(index, entry);
        let problem = Diagnostic::new(
            &rule::IMPORT_UNKNOWN,
            format!("`{name}` isn't in `{folder}`"),
        )
        .at(self.span(start, end), "not in this folder")
        .reason(format!(
            "A `use` line brings in names from the folder it names; `{name}` is {} in `{}`, so it comes in from `{home}`.",
            symbol.kind.with_a(),
            symbol.path
        ))
        .next(format!("Import `{name}` from `{home}`"));
        let only = self.entries(index).len() == 1;
        match self.line_for(home) {
            // Another line already names its folder: move it there.
            Some(target) => {
                let (at, insert) = self.insert_names(target, &[name]);
                problem
                    .edit(self.span(at.0, at.1), insert)
                    .edit(self.span_of(&self.remove_entry(index, entry)), "")
            }
            // It is this line's only name: the line names the right folder.
            None if only => {
                let (s, e) = self.lines[index].path_span();
                problem.edit(self.span(s, e), home)
            }
            None => {
                let after = self.line_end_before_newline(index);
                problem
                    .edit(self.span_of(&self.remove_entry(index, entry)), "")
                    .edit(
                        self.span(after, after),
                        format!("\nuse {home} {{ {name} }}"),
                    )
            }
        }
    }

    // --- edits ---------------------------------------------------------

    fn span_of(&self, range: &(u32, u32)) -> Span {
        self.span(range.0, range.1)
    }

    fn entries(&self, index: usize) -> &[(String, u32, u32)] {
        self.lines[index]
            .names
            .as_ref()
            .map_or(&[][..], |names| &names.entries[..])
    }

    fn entry(&self, index: usize, entry: usize) -> (String, u32, u32) {
        self.entries(index)[entry].clone()
    }

    /// The first line naming `folder` with braces.
    fn line_for(&self, folder: &str) -> Option<usize> {
        self.lines
            .iter()
            .position(|line| line.folder() == folder && line.names.is_some())
    }

    /// The range to remove for name `entry` of line `index`: the name and
    /// the comma beside it, or the whole line when it is the only name.
    fn remove_entry(&self, index: usize, entry: usize) -> (u32, u32) {
        let entries = self.entries(index);
        if entries.len() <= 1 {
            return self.whole_line(index);
        }
        if entry + 1 < entries.len() {
            (entries[entry].1, entries[entry + 1].1)
        } else {
            (entries[entry - 1].2, entries[entry].2)
        }
    }

    /// A whole line, from the start of its line to the start of the next.
    fn whole_line(&self, index: usize) -> (u32, u32) {
        whole_line(self.text, &self.lines[index])
    }

    /// The end of a line's last token: where a line inserted after it
    /// starts, with `\n`.
    fn line_end_before_newline(&self, index: usize) -> u32 {
        self.lines[index].end
    }

    /// The edit that adds `names` to line `index`'s braces.
    fn insert_names(&self, index: usize, names: &[&str]) -> ((u32, u32), String) {
        let line = &self.lines[index];
        let list = names.join(", ");
        match &line.names {
            Some(braces) => match braces.entries.last() {
                Some((_, _, end)) => ((*end, *end), format!(", {list}")),
                None => {
                    let end = braces.close.map_or(braces.open.1, |close| close.1);
                    ((braces.open.0, end), format!("{{ {list} }}"))
                }
            },
            None => ((line.end, line.end), format!(" {{ {list} }}")),
        }
    }

    /// The edit that brings `name` in from `folder`, or the domain
    /// `folder` when `name` is `None`: onto the folder's line when the file
    /// has one, otherwise on a new line after the last `use` line, or at
    /// the top of the file.
    fn add(&self, folder: &str, name: Option<&str>) -> ((u32, u32), String) {
        if let Some(name) = name
            && let Some(index) = self.line_for(folder)
        {
            return self.insert_names(index, &[name]);
        }
        let line = match name {
            Some(name) => format!("use {folder} {{ {name} }}"),
            None => format!("use {folder}"),
        };
        match self.lines.last() {
            Some(last) => ((last.end, last.end), format!("\n{line}")),
            None => ((self.top, self.top), format!("{line}\n\n")),
        }
    }
}

/// The edits that move declaration `decl` of `file`, called `name`, to a
/// new file at `target` (area 1, "Sharing and promotion"): chosen out of
/// its file with the comments attached to it, written into the new file
/// below the `use` lines it needs, and imported back into its old file
/// when that still uses it. Files that import it from its old folder are
/// `jadpo fmt`'s to update, as for any name imported from the wrong
/// folder.
pub(crate) fn move_edits(
    db: &dyn Db,
    project: Project,
    file: File,
    decl: &SyntaxNode,
    name: &str,
    target: &str,
) -> Vec<(Span, String)> {
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let path = file.path(db);
    let text = file.text(db);
    let tokens: Vec<SyntaxToken> = decl
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia())
        .collect();
    let (Some(first), Some(last)) = (tokens.first(), tokens.last()) else {
        return Vec::new();
    };
    let start = attached_start(first);
    let end = u32::from(last.text_range().end());
    let moved = &text[start as usize..end as usize];
    // Up to whatever follows, a comment of its own included, or, for the
    // last declaration, back to the end of the line before it. A comment
    // after its last token on the same line goes with it.
    let mut after = None;
    let mut same_line = true;
    let mut current = last.next_token();
    while let Some(token) = current {
        match token.kind() {
            WHITESPACE => same_line &= !token.text().contains('\n'),
            COMMENT | DOC_COMMENT if same_line => {}
            _ => {
                after = Some(u32::from(token.text_range().start()));
                break;
            }
        }
        current = token.next_token();
    }
    let removal = match after {
        Some(next) => (start, next),
        None => {
            let before = first
                .prev_token()
                .into_iter()
                .flat_map(|token| std::iter::successors(Some(token), SyntaxToken::prev_token))
                .find(|token| !token.kind().is_trivia());
            match before {
                Some(before) => {
                    let after = u32::from(before.text_range().end()) as usize;
                    let line_end = text[after..]
                        .find('\n')
                        .map_or(text.len(), |i| after + i + 1);
                    ((line_end as u32).min(start), text.len() as u32)
                }
                None => (start, text.len() as u32),
            }
        }
    };
    let new_location = jadpo_db::locate(target, Layout::Project);
    let lookup = Lookup::within(db, project, &new_location.ownership);
    let old_lookup = Lookup::for_file(db, project, file);
    let new_here = Here {
        path: target,
        text: "",
        location: &new_location,
        subject: None,
        table: &lookup,
        std: StdNames::get(),
        lines: Vec::new(),
        top: 0,
    };
    let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut domains: BTreeSet<String> = BTreeSet::new();
    for written in written(decl) {
        match new_here.need(&written) {
            Some(Need::Name(symbol)) if symbol.name != name && new_here.may_use(&symbol) => {
                if let Some(folder) = folder_of(&symbol) {
                    wanted
                        .entry(folder)
                        .or_default()
                        .insert(symbol.name.clone());
                }
            }
            Some(Need::Connection(connection)) => {
                wanted
                    .entry("app".to_string())
                    .or_default()
                    .insert(connection);
            }
            Some(Need::Domain(domain)) if new_here.own_domain() != Some(domain.as_str()) => {
                domains.insert(domain);
            }
            _ => {}
        }
    }
    let mut lines: Vec<String> = wanted
        .iter()
        .map(|(folder, names)| {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            format!("use {folder} {{ {} }}", names.join(", "))
        })
        .collect();
    lines.extend(domains.iter().map(|domain| format!("use {domain}")));
    let mut created = String::new();
    if !lines.is_empty() {
        created.push_str(&lines.join("\n"));
        created.push_str("\n\n");
    }
    created.push_str(moved);
    created.push('\n');
    let created = jadpo_fmt::format_file(&created).unwrap_or(created);
    let mut edits = vec![(Span::new(target, 0, 0), created)];
    // The old file keeps using it: import it from where it now lives.
    let still_used = source.syntax().descendants().any(|node| {
        node.kind() == NAME_REF && !node.ancestors().any(|a| a.kind() == USE_DECL) && {
            let range = node.text_range();
            let (s, e) = (u32::from(range.start()), u32::from(range.end()));
            (e <= start || s >= end) && named(&node).is_some_and(|(n, _, _)| n == name)
        }
    });
    let folder = match (&new_location.ownership, &new_location.place) {
        (Ownership::Domain(domain), Place::Folder(inner)) => {
            Some(format!("{domain}/{}", inner.name()))
        }
        (Ownership::Shared, Place::Folder(inner)) => Some(format!("shared/{}", inner.name())),
        _ => None,
    };
    let old_location = location(db, project, file);
    let old_here = Here {
        path,
        text,
        location: old_location,
        subject: None,
        table: &old_lookup,
        std: StdNames::get(),
        lines: use_lines(source.syntax()),
        top: top(source.syntax()),
    };
    if still_used && let Some(folder) = folder {
        let ((at, until), insert) = old_here.add(&folder, Some(name));
        if at == removal.0 && at == until {
            edits.push((Span::new(path, removal.0, removal.1), insert));
            return edits;
        }
        edits.push((Span::new(path, at, until), insert));
    }
    edits.push((Span::new(path, removal.0, removal.1), String::new()));
    edits
}

/// Where the comments attached to `token` start: those directly above
/// it, with no blank line between.
fn attached_start(token: &SyntaxToken) -> u32 {
    let mut at = u32::from(token.text_range().start());
    let mut current = token.prev_token();
    while let Some(trivia) = current {
        match trivia.kind() {
            WHITESPACE if trivia.text().matches('\n').count() >= 2 => break,
            WHITESPACE => {}
            COMMENT | DOC_COMMENT => {
                // A comment trailing the previous token's line is that
                // token's.
                let own_line = trivia.prev_token().is_none_or(|before| {
                    before.kind() == WHITESPACE && before.text().contains('\n')
                });
                if !own_line {
                    break;
                }
                at = u32::from(trivia.text_range().start());
            }
            _ => break,
        }
        current = trivia.prev_token();
    }
    at
}

#[cfg(test)]
mod tests {
    use jadpo_db::{Folder, RootFile};

    #[test]
    fn the_formatter_sorts_by_the_layouts_folders_and_root_files() {
        let folders: Vec<&str> = Folder::DOMAIN.iter().map(|folder| folder.name()).collect();
        assert_eq!(folders, jadpo_fmt::FOLDERS);
        let roots: Vec<&str> = RootFile::ALL
            .iter()
            .map(|root| root.file_name().trim_end_matches(".jadpo"))
            .collect();
        assert_eq!(roots, jadpo_fmt::ROOT_FILES);
    }
}
