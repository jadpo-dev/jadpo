//! Which platforms a page is on, and what differs there (area 22, "On phones
//! and the web"; chunk PG21): `supported_platforms:` lists them, and
//! `platform_overrides:` replaces a part of the page on one, or takes it
//! away. Everything a page is checked for is then checked once for each
//! platform, on what that platform ends up with.
//!
//! A page's syntax stays as it is written: [`Change`] says which entry of
//! which block another stands in for, and [`Reader`](super::Reader) looks
//! there whenever it reads a block. So a problem in either is where it is
//! written.

use jadpo_db::{Db, File, ItemKind, Project, item_tree};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::SyntaxNode;
use jadpo_syntax::ast::{self, AstNode, Decl, Expr, MemberItem};

use crate::emails::application;
use crate::lookups::{Name, file_at};
use crate::tree::{self, name_text, node_span, written};

/// Where a page can be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Platform {
    Web,
    Ios,
    Android,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Web, Platform::Ios, Platform::Android];

    /// As it is written, after `Platform.` or as a name.
    pub fn name(self) -> &'static str {
        match self {
            Platform::Web => "web",
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }

    /// As a sentence has it.
    pub fn called(self) -> &'static str {
        match self {
            Platform::Web => "the web",
            Platform::Ios => "iOS",
            Platform::Android => "Android",
        }
    }

    fn from_name(name: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|held| held.name() == name)
    }
}

pub(super) const SUPPORTED: &str = "supported_platforms";
pub(crate) const OVERRIDES: &str = "platform_overrides";

/// What of a journey, a page or a board may differ, `*` being any name: what
/// it shows and asks. Never where it is, what it loads or who may open it,
/// since those are the same page's wherever it is opened.
const PAGE: [&str; 32] = [
    "actions",
    "actions.*",
    "chart",
    "component",
    "each",
    "each.actions",
    "each.actions.*",
    "each.chosen",
    "each.goes_to",
    "each.map",
    "each.photo",
    "each.price",
    "each.show",
    "form.if_refused",
    "form.if_refused.*",
    "form.steps",
    "form.steps.*",
    "goes_to",
    "layout",
    "links",
    "links.*",
    "map",
    "photo",
    "picture",
    "price",
    "rows",
    "sections",
    "show",
    "stages.*.actions",
    "stages.*.actions.*",
    "stages.*.map",
    "timeline",
];

/// What of `site:` may differ: its links.
const SITE: [&str; 9] = [
    "footer",
    "footer.*",
    "footer.*.links.*",
    "header",
    "header.*",
    "notices",
    "notices.*",
    "sidebar",
    "sidebar.*",
];

/// What of a component may differ: what is set about it.
const COMPONENT: [&str; 1] = ["settings.*"];

/// What a declaration is, for what may differ in it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Of {
    Page,
    Site,
    Component,
}

impl Of {
    fn parts(self) -> &'static [&'static str] {
        match self {
            Of::Page => &PAGE,
            Of::Site => &SITE,
            Of::Component => &COMPONENT,
        }
    }

    fn differs(self) -> &'static str {
        match self {
            Of::Page => {
                "What a page shows, the steps and refusals of its form, its buttons and its links may differ. Its address, what it loads and who may open it are the same everywhere."
            }
            Of::Site => "The links on every page may differ, and the rest is the same everywhere.",
            Of::Component => {
                "What is set about a component may differ. What it takes and calls is the same everywhere, so one page can use it on each platform."
            }
        }
    }

    fn next(self) -> &'static str {
        match self {
            Of::Page => {
                "Remove it, or write a page of its own for that platform with `supported_platforms:`"
            }
            Of::Site => "Remove it",
            Of::Component => "Remove it, or change something in `settings:`",
        }
    }

    /// Whether `at` is a part, or `inside` one.
    fn has(self, at: &[String], inside: bool) -> bool {
        self.parts().iter().any(|part| {
            let part: Vec<&str> = part.split('.').collect();
            let long = match inside {
                true => part.len() > at.len(),
                false => part.len() == at.len(),
            };
            long && at.iter().zip(&part).all(|(a, b)| *b == "*" || a == b)
        })
    }
}

/// One entry of a block that differs on a platform.
#[derive(Clone, Debug)]
pub(super) struct Change {
    /// The block it is in, which nothing else has the place of.
    list: (u32, u32),
    name: String,
    /// What stands there instead; `None` when nothing does.
    part: Option<ast::Member>,
}

/// What a declaration says of platforms.
#[derive(Default)]
pub(super) struct Said {
    /// Those it is on.
    pub on: Vec<Platform>,
    changes: Vec<(Platform, Change)>,
    pub problems: Vec<Diagnostic>,
}

impl Change {
    /// What stands in for what, when something does.
    pub fn replaced(&self) -> Option<(&str, &ast::Member)> {
        Some((&self.name, self.part.as_ref()?))
    }
}

impl Said {
    /// What differs on `platform`: nothing until all of it reads, since the
    /// rest would only be told about twice.
    pub fn changes_on(&self, platform: Platform) -> Vec<Change> {
        if !self.problems.is_empty() {
            return Vec::new();
        }
        self.changes
            .iter()
            .filter(|(held, _)| *held == platform)
            .map(|(_, change)| change.clone())
            .collect()
    }
}

/// Where a block is, from its start to its end.
fn place(list: &ast::MemberList) -> (u32, u32) {
    let range = list.syntax().text_range();
    (range.start().into(), range.end().into())
}

/// The entries of `list` once `changes` are made: one replaced keeps its
/// place, and one added comes last.
pub(super) fn members(
    changes: &[Change],
    list: Option<ast::MemberList>,
) -> Vec<(ast::Name, ast::Member)> {
    let Some(list) = list else {
        return Vec::new();
    };
    let range = place(&list);
    let changes = changes.iter().filter(|change| change.list == range);
    let mut out = tree::members(Some(list));
    for change in changes {
        let at = out
            .iter()
            .position(|(name, _)| name_text(name).as_deref() == Some(change.name.as_str()));
        let part = change
            .part
            .as_ref()
            .and_then(|part| Some((part.member_key()?.names().next()?, part.clone())));
        match (at, part) {
            (Some(at), Some(part)) => out[at] = part,
            (Some(at), None) => drop(out.remove(at)),
            (None, part) => out.extend(part),
        }
    }
    out
}

/// Every entry of `list` as it is written, with the changes made.
pub(super) fn member_items(changes: &[Change], list: Option<ast::MemberList>) -> Vec<MemberItem> {
    let Some(list) = list else {
        return Vec::new();
    };
    let range = place(&list);
    let mut out: Vec<MemberItem> = list.member_items().collect();
    for change in changes.iter().filter(|change| change.list == range) {
        let at = out.iter().position(|item| match item {
            MemberItem::Member(member) => member
                .member_key()
                .is_some_and(|key| written(key.syntax()) == change.name),
            _ => false,
        });
        let part = change.part.clone().map(MemberItem::Member);
        match (at, part) {
            (Some(at), Some(part)) => out[at] = part,
            (Some(at), None) => drop(out.remove(at)),
            (None, part) => out.extend(part),
        }
    }
    out
}

/// The block a member holds: `Order.stage { ... }` has one too.
fn inside(member: &ast::Member) -> Option<ast::MemberList> {
    match member.value() {
        Some(Expr::RecordExpr(record)) => record.member_list(),
        _ => member.block(),
    }
}

fn is_none(member: &ast::Member) -> bool {
    member
        .value()
        .is_some_and(|value| written(value.syntax()) == "none")
}

struct Walk<'w> {
    path: &'w str,
    /// What is differing, as a sentence has it.
    name: &'w str,
    of: Of,
    platform: Platform,
    out: &'w mut Said,
}

impl Walk<'_> {
    fn report(&mut self, message: String, at: Span, label: &str, next: impl Into<String>) {
        report(
            self.out,
            message,
            (at, label),
            self.of.differs(),
            next.into(),
        );
    }

    /// What `over` changes in `base`, which is at `at` in the declaration;
    /// `None` in what the shared page has none of.
    fn walk(&mut self, base: Option<&ast::MemberList>, over: &ast::MemberList, at: &[String]) {
        let mut seen: Vec<String> = Vec::new();
        for item in over.member_items() {
            let path = self.path;
            let span = |node: &SyntaxNode| node_span(path, node);
            let named = match &item {
                MemberItem::Member(member) => member
                    .member_key()
                    .map(|key| (written(key.syntax()), span(key.syntax()), member.clone())),
                _ => None,
            };
            let Some((text, key, entry)) = named else {
                let at = span(item.syntax());
                self.report(
                    "This doesn't name a part of the page".to_string(),
                    at,
                    "not `<part>: ...`",
                    "Write the part's name and what it is there, or remove this",
                );
                continue;
            };
            let here: Vec<String> = at.iter().cloned().chain([text.clone()]).collect();
            let dotted = here.join(".");
            if seen.contains(&text) {
                self.report(
                    format!("`{dotted}` is given twice"),
                    key,
                    "given again",
                    format!("Remove one `{text}`"),
                );
                continue;
            }
            seen.push(text.clone());
            let held = base.and_then(|base| {
                let mut entries = tree::members(Some(base.clone())).into_iter();
                let named = |name: &ast::Name| name_text(name).as_deref() == Some(text.as_str());
                entries.find(|(name, _)| named(name)).map(|(_, held)| held)
            });
            let (whole, deeper) = (self.of.has(&here, false), self.of.has(&here, true));
            let set = self.of == Of::Component;
            if is_none(&entry) {
                if !whole {
                    let message = format!("`{dotted}` can't differ between platforms");
                    self.report(message, key, "the same everywhere", self.of.next());
                } else if set && held.is_some() {
                    self.report(
                        format!("`{dotted}` can't be taken away"),
                        key,
                        "the script reads it",
                        "Write what it is there instead of `none`",
                    );
                } else if held.is_none() {
                    self.missing(&dotted, &text, base, key, "to take away");
                } else {
                    self.change(base, text, None);
                }
                continue;
            }
            let block = entry.block().filter(|_| entry.value().is_none());
            // A heading's links differ one by one, and a link is replaced
            // whole, though each may be written as a block.
            let block = block.filter(|block| {
                let fits = |(name, _): &(ast::Name, ast::Member)| {
                    let within = here.iter().cloned().chain(name_text(name));
                    let within: Vec<String> = within.collect();
                    self.of.has(&within, false) || self.of.has(&within, true)
                };
                deeper && (!whole || tree::members(Some(block.clone())).iter().all(fits))
            });
            match block {
                Some(block) => {
                    let below = held.as_ref().and_then(inside);
                    let before = self.out.problems.len();
                    self.walk(below.as_ref(), &block, &here);
                    if below.is_none() && self.out.problems.len() == before {
                        self.change(base, text, Some(entry));
                    }
                }
                None if whole && set && held.is_none() => {
                    self.missing(&dotted, &text, base, key, "to change");
                }
                None if whole => self.change(base, text, Some(entry)),
                None => {
                    let message = format!("`{dotted}` can't differ between platforms");
                    self.report(message, key, "the same everywhere", self.of.next());
                }
            }
        }
    }

    fn change(&mut self, base: Option<&ast::MemberList>, name: String, part: Option<ast::Member>) {
        // What is in a part that is itself added is added with it.
        if let Some(base) = base {
            let list = place(base);
            let change = Change { list, name, part };
            self.out.changes.push((self.platform, change));
        }
    }

    fn missing(
        &mut self,
        dotted: &str,
        text: &str,
        base: Option<&ast::MemberList>,
        key: Span,
        what: &str,
    ) {
        let names: Vec<String> = tree::members(base.cloned())
            .iter()
            .filter_map(|(name, _)| name_text(name))
            .collect();
        let next = match nearest(text, names.iter().map(String::as_str)) {
            Some(near) => format!("Use `{near}` instead of `{text}`"),
            None => format!("Remove `{text}`"),
        };
        let message = format!("`{}` has no `{dotted}` {what}", self.name);
        self.report(message, key, "not in what they share", next);
    }
}

fn report(out: &mut Said, message: String, at: (Span, &str), reason: &str, next: String) {
    out.problems.push(
        Diagnostic::new(&rule::PAGE_PLATFORM_INVALID, message)
            .at(at.0, at.1.to_string())
            .reason(reason)
            .next(next),
    );
}

const EACH: &str =
    "`supported_platforms:` lists where a page is, and one that leaves it out is on them all.";

/// `Platform.web, Platform.ios or Platform.android`.
fn use_one(prefix: &str) -> String {
    let names = Platform::ALL.map(|held| format!("`{prefix}{}`", held.name()));
    format!("Use {}", crate::or_list(&names))
}

/// What `list`, the block of the declaration `name` in the file at `path`,
/// says of platforms.
pub(super) fn said(path: &str, name: &str, of: Of, list: Option<ast::MemberList>) -> Said {
    let mut out = Said::default();
    let entries = tree::members(list.clone());
    let find = |item: &str| {
        let mut held = entries.iter();
        held.find(|(name, _)| name_text(name).as_deref() == Some(item))
    };
    // A site is on whichever platforms the app is.
    if let Some((key, member)) = find(SUPPORTED).filter(|_| of != Of::Site) {
        supported(path, name, (key, member), &mut out);
    }
    // One that doesn't read says nothing about where the page is.
    if !out.problems.is_empty() || out.on.is_empty() {
        out.on = Platform::ALL.to_vec();
    }
    let Some((key, member)) = find(OVERRIDES) else {
        return out;
    };
    let platforms = tree::members(member.block());
    if platforms.is_empty() {
        report(
            &mut out,
            "`platform_overrides:` names no platform".to_string(),
            (node_span(path, key.syntax()), "nothing differs"),
            of.differs(),
            "Write `platform_overrides: { <platform>: { <part>: ... } }`, or remove it".to_string(),
        );
    }
    let mut seen: Vec<Platform> = Vec::new();
    for (key, member) in platforms {
        let at = node_span(path, key.syntax());
        let text = name_text(&key).unwrap_or_default();
        let Some(platform) = Platform::from_name(&text) else {
            report(
                &mut out,
                format!("`{text}` isn't a platform"),
                (at, "not one Jadpo has"),
                of.differs(),
                use_one(""),
            );
            continue;
        };
        if seen.contains(&platform) {
            report(
                &mut out,
                format!("`{text}` is given twice"),
                (at, "given again"),
                of.differs(),
                format!(
                    "Put what differs on {} under one `{text}`",
                    platform.called()
                ),
            );
            continue;
        }
        seen.push(platform);
        if !out.on.contains(&platform) {
            report(
                &mut out,
                format!(
                    "`{name}` isn't on {}, so nothing differs there",
                    platform.called()
                ),
                (at, "not in `supported_platforms:`"),
                EACH,
                format!("Remove `{text}`, or add `Platform.{text}` to `supported_platforms:`"),
            );
            continue;
        }
        let Some(block) = member.block().filter(|_| member.value().is_none()) else {
            report(
                &mut out,
                format!(
                    "`platform_overrides:` doesn't say what differs on {}",
                    platform.called()
                ),
                (at, "not a block"),
                of.differs(),
                format!("Write `{text}: {{ <part>: ... }}`, or remove it"),
            );
            continue;
        };
        let mut walk = Walk {
            path,
            name,
            of,
            platform,
            out: &mut out,
        };
        walk.walk(list.as_ref(), &block, &[]);
    }
    out
}

fn supported(path: &str, name: &str, (key, member): (&ast::Name, &ast::Member), out: &mut Said) {
    let at = node_span(path, key.syntax());
    let Some(Expr::ListExpr(list)) = member.value() else {
        let value = member.value().map(|value| written(value.syntax()));
        report(
            out,
            "`supported_platforms:` is a list".to_string(),
            (at, "not a list"),
            EACH,
            match value {
                Some(value) if value.starts_with("Platform.") => {
                    format!("Write `supported_platforms: [{value}]`")
                }
                _ => "Write `supported_platforms: [Platform.web]`".to_string(),
            },
        );
        return;
    };
    let mut none = true;
    for value in list.exprs() {
        none = false;
        let text = written(value.syntax());
        let at = node_span(path, value.syntax());
        match text.strip_prefix("Platform.").and_then(Platform::from_name) {
            None => report(
                out,
                format!("`{text}` isn't a platform"),
                (at, "not one Jadpo has"),
                EACH,
                use_one("Platform."),
            ),
            Some(platform) if out.on.contains(&platform) => report(
                out,
                format!("`{text}` is given twice"),
                (at, "given again"),
                EACH,
                format!("Remove one `{text}`"),
            ),
            Some(platform) => out.on.push(platform),
        }
    }
    if none {
        report(
            out,
            format!("`{name}` isn't on any platform"),
            (at, "nobody can open it"),
            EACH,
            "Name a platform, or remove the page".to_string(),
        );
    }
}

/// Each declaration of a file that is on platforms, with what it says of
/// them.
fn each_said(db: &dyn Db, file: File) -> Vec<(ast::Decl, Said)> {
    let items = item_tree(db, file);
    let drawn = |kind: &ItemKind| {
        matches!(
            kind,
            ItemKind::Journey | ItemKind::Page | ItemKind::Component
        )
    };
    if !items.items.iter().any(|item| drawn(&item.kind)) {
        return Vec::new();
    }
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let path = file.path(db);
    let items = items.items.iter().filter(|item| drawn(&item.kind));
    items
        .filter_map(|item| {
            let decl = tree::decl_at(&source, item.index)?;
            let (of, list) = match &decl {
                Decl::JourneyDecl(decl) => (Of::Page, decl.member_list()),
                Decl::PageDecl(decl) => (Of::Page, decl.member_list()),
                Decl::ComponentDecl(decl) => (Of::Component, decl.member_list()),
                _ => return None,
            };
            Some((decl, said(path, &item.name, of, list)))
        })
        .collect()
}

/// What is wrong with what a file's pages say of platforms.
#[salsa::tracked(returns(ref))]
pub(super) fn file_problems(db: &dyn Db, _project: Project, file: File) -> Vec<Diagnostic> {
    let said = each_said(db, file).into_iter();
    said.flat_map(|(_, said)| said.problems).collect()
}

/// Where each of a file's declarations is, from its start to its end, and
/// the platforms it is on.
#[salsa::tracked(returns(ref))]
fn declared_on(db: &dyn Db, _project: Project, file: File) -> Vec<(u32, u32, Vec<Platform>)> {
    let said = each_said(db, file).into_iter();
    said.map(|(decl, said)| {
        let range = decl.syntax().text_range();
        (range.start().into(), range.end().into(), said.on)
    })
    .collect()
}

/// Whether anything in a file is about one platform alone.
#[salsa::tracked]
fn names_platforms(db: &dyn Db, _project: Project, file: File) -> bool {
    let said = each_said(db, file);
    said.iter().any(|(_, said)| {
        said.on.len() != Platform::ALL.len()
            || !said.changes.is_empty()
            || !said.problems.is_empty()
    })
}

/// The platforms the app's pages are checked for: the web alone until
/// something says that another differs, since each would be told the same.
#[salsa::tracked(returns(ref))]
pub fn platforms(db: &dyn Db, project: Project) -> Vec<Platform> {
    let named = project.files(db).iter().any(|file| {
        *names_platforms(db, project, *file)
            || !crate::translations::pages::overrides_in(db, project, *file).is_empty()
    }) || application(db, project).iter().any(|(_, key, member)| {
        name_text(key).as_deref() == Some("site")
            && tree::members(member.block())
                .iter()
                .any(|(name, _)| name_text(name).as_deref() == Some(OVERRIDES))
    });
    match named {
        true => Platform::ALL.to_vec(),
        false => vec![Platform::Web],
    }
}

/// The problems `each` platform has, each said once: one that isn't on every
/// platform its page is on says which it is on.
pub(super) fn merged(
    db: &dyn Db,
    project: Project,
    each: impl Fn(Platform) -> Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let platforms = platforms(db, project);
    if let [only] = platforms.as_slice() {
        return each(*only);
    }
    let mut found: Vec<(Diagnostic, Vec<Platform>)> = Vec::new();
    for platform in platforms {
        for problem in each(*platform) {
            match found.iter_mut().find(|(held, _)| *held == problem) {
                // Twice on one platform is twice said.
                Some((_, on)) if !on.contains(platform) => on.push(*platform),
                _ => found.push((problem, vec![*platform])),
            }
        }
    }
    found
        .into_iter()
        .map(|(mut problem, on)| {
            let page = problem
                .primary
                .as_ref()
                .and_then(|label| platforms_at(db, project, &label.span));
            let all = page.unwrap_or(platforms);
            if !all.iter().all(|platform| on.contains(platform)) {
                problem.message = format!("{}, {}", on_each(&on), after_comma(&problem.message));
            }
            problem
        })
        .collect()
}

/// The platforms of the page `span` is in.
fn platforms_at<'db>(db: &'db dyn Db, project: Project, span: &Span) -> Option<&'db Vec<Platform>> {
    let file = file_at(db, project, Name::new(db, span.path.clone()))?;
    let (_, _, on) = declared_on(db, project, file)
        .iter()
        .find(|(start, end, _)| (*start..*end).contains(&span.start))?;
    Some(on)
}

/// `On iOS and Android`.
pub(super) fn on_each(on: &[Platform]) -> String {
    let names: Vec<String> = on.iter().map(|held| held.called().to_string()).collect();
    format!("On {}", crate::and_list(&names))
}

/// A sentence as it goes on after a comma: only a plain first word loses its
/// capital.
fn after_comma(message: &str) -> String {
    let mut chars = message.chars();
    let (first, rest) = (chars.next(), chars.as_str());
    let plain = rest.starts_with(|c: char| c == ' ' || c.is_ascii_lowercase());
    match first {
        Some(first) if plain && first.is_ascii_uppercase() && !message.starts_with("Jadpo") => {
            format!("{}{rest}", first.to_ascii_lowercase())
        }
        _ => message.to_string(),
    }
}
