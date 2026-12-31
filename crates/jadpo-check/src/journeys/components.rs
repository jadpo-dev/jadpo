//! An app's own components (area 22, "An app's own components"; chunk
//! PG8): a `component` in a domain's `components/` folder says what a part
//! of a page is given, which calls it makes and what can be set about it,
//! with its script in `<name>.js` and its template in `<name>.html` beside
//! it. A page uses one with `component:`.

pub mod parts;
pub mod read_aloud;
pub mod script;
pub mod template;
pub mod uses;

use std::collections::BTreeSet;
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Ownership, Project, item_tree, location};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::Key;
use jadpo_syntax::ast::{self, Decl, Expr, MemberItem};
use sha2::{Digest, Sha256};

use super::Reader;
use super::platforms::{self, Platform};
use crate::case::{is_lower_snake, to_camel, to_snake};
use crate::emails::{Host, Swap, TemplateHost};
use crate::lookups::{Lookup, Name};
use crate::tree;
use crate::types::{Const, FieldsBase, Prim, Ty, TypeRef, TypeView};
use parts::Part;

/// What a `component` holds.
pub const ITEMS: [&str; 6] = [
    "replaces",
    "takes",
    "calls",
    "settings",
    platforms::SUPPORTED,
    platforms::OVERRIDES,
];

/// The largest whole number a script reads exactly, 2^53 - 1.
const LARGEST: i128 = 9_007_199_254_740_991;

/// What something that can be set about a component is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingValue {
    Int(i64),
    Text(String),
    Bool(bool),
}

impl SettingValue {
    /// What kind of value it is, in the reader's words.
    pub fn kind(&self) -> &'static str {
        match self {
            SettingValue::Int(_) => "a whole number",
            SettingValue::Text(_) => "text",
            SettingValue::Bool(_) => "`true` or `false`",
        }
    }

    fn read(value: &Expr) -> Option<SettingValue> {
        match Const::from_expr(value) {
            Const::Number {
                value,
                decimal: false,
            } if value.scale == 0 && value.mantissa.abs() <= LARGEST => {
                i64::try_from(value.mantissa).ok().map(SettingValue::Int)
            }
            Const::Str(text) => Some(SettingValue::Text(text)),
            Const::Bool(held) => Some(SettingValue::Bool(held)),
            _ => None,
        }
    }
}

/// One component, without positions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ComponentModel {
    pub name: String,
    /// The domain it belongs to.
    pub domain: String,
    /// What it is given: an `Output`, or a list of them; an enum for a tag,
    /// and nothing, which is empty, for a part no record is drawn in.
    pub item: String,
    pub many: bool,
    /// The part of Jadpo's own it draws in place of (`replaces: Part.card`);
    /// `None` for a part of one page.
    pub replaces: Option<Part>,
    /// Each call it makes, and the names it sends with it.
    pub calls: Vec<(String, Vec<String>)>,
    /// What can be set about it, each with what it is when a page doesn't
    /// say.
    pub settings: Vec<(String, SettingValue)>,
    /// The platforms it is on.
    pub on: Vec<Platform>,
    /// What it is instead on one of them.
    pub differs: Vec<(Platform, String, SettingValue)>,
}

impl ComponentModel {
    /// The type of the data it is given.
    pub fn takes(&self) -> Ty {
        let item = Ty::Named(self.item.clone());
        match self.many {
            true => Ty::List(Box::new(item)),
            false => item,
        }
    }
}

/// One component read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentRead {
    pub name: String,
    /// `None` when anything in its declaration is wrong.
    pub model: Option<Arc<ComponentModel>>,
    /// Where it is named.
    pub at: Span,
    /// Its script and its template, when they are there.
    pub script: Option<String>,
    pub template: Option<String>,
    /// What the script does with what it is given, once the declaration
    /// says what that is.
    pub uses: script::ScriptRead,
    /// What its template is, besides its expressions.
    pub drawn: template::TemplateRead,
    /// The app's own pictures that shows, by path.
    pub pictures: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

/// The components one file declares.
#[salsa::tracked(returns(ref))]
pub fn components_in(db: &dyn Db, project: Project, file: File) -> Vec<ComponentRead> {
    let items = item_tree(db, file);
    let mut out = Vec::new();
    if !items.items.iter().any(|i| i.kind == ItemKind::Component) {
        return out;
    }
    let Some(source) = tree::source(db, file) else {
        return out;
    };
    // Anywhere else it is told where it goes (`crate::layout`).
    let ownership = &location(db, project, file).ownership;
    let Ownership::Domain(domain) = ownership else {
        return out;
    };
    let lookup = Lookup::within(db, project, ownership);
    for item in &items.items {
        if item.kind != ItemKind::Component {
            continue;
        }
        let Some(Decl::ComponentDecl(decl)) = tree::decl_at(&source, item.index) else {
            continue;
        };
        let mut reader = Reader::new(db, project, &lookup, file.path(db));
        let mut read = reader.component(&decl, &item.name, domain);
        read.model = read.model.filter(|_| reader.out.is_empty());
        reader.files(&mut read);
        if let (Some(model), Some(path)) = (&read.model, &read.script) {
            let calls: Vec<&str> = model.calls.iter().map(|(name, _)| name.as_str()).collect();
            let settings: Vec<&str> = model
                .settings
                .iter()
                .map(|(name, _)| name.as_str())
                .collect();
            let mut uses = script::read(path, record(db, project, path), &calls, &settings);
            reader.out.append(&mut uses.problems);
            read.uses = uses;
        }
        if let Some(path) = &read.template {
            let mut drawn = template::read(path, record(db, project, path));
            let read_whole = drawn.problems.is_empty();
            reader.out.append(&mut drawn.problems);
            let mut at_once = Vec::new();
            for shown in &drawn.pictures {
                let folder = format!("domains/{domain}/pictures/");
                let at = shown.at.clone();
                let lazy = shown.lazy;
                match super::front::find_picture(
                    db,
                    project,
                    &folder,
                    &shown.name,
                    at,
                    str::to_string,
                ) {
                    Ok(path) => {
                        if !lazy && !at_once.iter().any(|(held, _)| *held == path) {
                            at_once.push((path.clone(), shown.at.clone()));
                        }
                        reader.pictures.push(path);
                    }
                    Err(wrong) => {
                        let (problem, named) = *wrong;
                        reader.pictures.extend(named);
                        reader.out.push(problem);
                    }
                }
            }
            reader
                .out
                .extend(pictures_weight(db, project, &read.name, &at_once));
            read.drawn = drawn;
            if let Some(model) = read.model.clone().filter(|_| read_whole) {
                reader.pieces(&read, &model);
            }
        }
        read.problems = reader.out;
        read.pictures = reader.pictures;
        out.push(read);
    }
    out
}

/// Told of the largest of the pictures `name` has a page load `at_once`,
/// before anyone scrolls, when together they are more than one picture may
/// be (area 22, "Made for everyone"; chunk PG19).
fn pictures_weight(
    db: &dyn Db,
    project: Project,
    name: &str,
    at_once: &[(String, Span)],
) -> Option<Diagnostic> {
    let sizes = at_once
        .iter()
        .filter_map(|(path, at)| Some((super::front::picture(db, project, path)?.len(), at)));
    let whole: usize = sizes.clone().map(|(size, _)| size).sum();
    let (largest, at) = sizes.max_by_key(|(size, _)| *size)?;
    (whole > super::front::PICTURE_LIMIT).then(|| {
        Diagnostic::new(
            &rule::COMPONENT_TEMPLATE_INVALID,
            format!("`{name}` loads {} KB of pictures at once, and the most is 1,000 KB", whole.div_ceil(1000)),
        )
        .at(at.clone(), format!("{} KB of it", largest.div_ceil(1000)))
        .reason("Everyone who opens the page is sent all of them before they scroll, and someone on a phone would wait.")
        .next("Add `loading=\"lazy\"` to each picture that is lower down the page, or make them smaller")
    })
}

/// The text of a component's script or template; empty when it can't be
/// read, which loading reports.
pub fn record<'db>(db: &'db dyn Db, project: Project, path: &str) -> &'db str {
    project
        .records(db)
        .iter()
        .find(|held| held.path == path)
        .and_then(|held| held.text.as_deref().ok())
        .unwrap_or_default()
}

/// Every component of the project whose declaration reads.
pub fn reads(db: &dyn Db, project: Project) -> impl Iterator<Item = &ComponentRead> {
    project
        .files(db)
        .iter()
        .flat_map(move |file| components_in(db, project, *file))
}

/// How a component's template's callable is named: `component errands.Piles`.
pub const LABEL: &str = "component ";

/// The name a component's template's callable is given a word's text by,
/// which no declaration can take.
pub fn word_param(word: &str) -> String {
    format!("words.{word}")
}

/// The words a component's template reads, each once, in the order its
/// callable is given them after `data` and `locale`.
pub fn template_words(read: &ComponentRead) -> Vec<&str> {
    let names: BTreeSet<&str> = read
        .drawn
        .words
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    names.into_iter().collect()
}

/// Every template of a component whose declaration reads.
pub fn template_paths(db: &dyn Db, project: Project) -> Vec<String> {
    reads(db, project)
        .filter(|read| read.model.is_some())
        .filter_map(|read| read.template.clone())
        .collect()
}

/// What a component's template at `path` is checked against.
pub fn template_host(db: &dyn Db, project: Project, path: &str) -> Option<TemplateHost> {
    let read = reads(db, project).find(|read| read.template.as_deref() == Some(path))?;
    let model = read.model.as_ref()?;
    let lookup = Lookup::new(db, project);
    let locale = lookup.resolve_std(&TypeRef::Path(
        vec![jadpo_std::LOCALE.to_string()],
        Vec::new(),
    ));
    let data = (!model.item.is_empty()).then(|| ("data".to_string(), model.takes()));
    let names = data
        .into_iter()
        .chain([("locale".to_string(), locale)])
        .chain(
            template_words(read)
                .into_iter()
                .map(|word| (word_param(word), Ty::Prim(Prim::Text))),
        )
        .chain(
            parts::pieces(read)
                .into_iter()
                .map(|piece| (parts::piece_param(piece), Ty::Prim(Prim::Text))),
        )
        .map(|(name, ty)| (name, ty, read.at.clone()))
        .collect();
    Some(TemplateHost {
        host: Host::Component(model.name.clone()),
        html: true,
        names,
        ownership: Ownership::Domain(model.domain.clone()),
        label: format!("{LABEL}{}.{}", model.domain, model.name),
        document: None,
        plain: Some(read.drawn.plain.clone()),
        links: read.drawn.links.clone(),
        swaps: swaps(db, project, model, read),
    })
}

/// Where each of the app's pictures in the template of `read` is served,
/// with its size, so that nothing moves as it arrives.
fn swaps(db: &dyn Db, project: Project, model: &ComponentModel, read: &ComponentRead) -> Vec<Swap> {
    let shown = read.drawn.pictures.iter().filter_map(|shown| {
        let path = format!("domains/{}/pictures/{}", model.domain, shown.name);
        let bytes = super::front::picture(db, project, &path)?;
        let mut text = super::front::served_picture(&path, &bytes)?;
        if let Some(quote) = shown.sized {
            let super::front::Drawing { width, height, .. } = super::front::drawing(&bytes)?;
            text.push_str(&format!(
                "{quote} width={quote}{width}{quote} height={quote}{height}"
            ));
        }
        Some(Swap {
            start: shown.at.start,
            end: shown.at.end,
            text,
        })
    });
    shown.collect()
}

/// Whether the component `used` names has something to do in the browser.
pub fn has_script(db: &dyn Db, project: Project, used: &uses::UseModel) -> bool {
    find(db, project, &used.domain, &used.name).is_some_and(|read| read.script.is_some())
}

/// What the app's components ask of its styles: whether one says how much of
/// something a value is, and the movements they use.
pub fn moves(db: &dyn Db, project: Project) -> (bool, BTreeSet<String>) {
    let mut out = (false, BTreeSet::new());
    for read in reads(db, project) {
        out.0 |= read.drawn.shares;
        out.1.extend(read.drawn.motions.iter().cloned());
    }
    out
}

/// Each word a component reads, and what is filled into it: what its
/// wording in the default language writes as `{name}`, since only the
/// script knows what it has to say.
pub fn words(
    db: &dyn Db,
    project: Project,
    scope: &str,
    read: &ComponentRead,
) -> Vec<(String, Vec<String>)> {
    let default = crate::locales::locales(db, project)
        .plan
        .as_ref()
        .map(|plan| plan.default);
    let file = crate::translations::language_files(db, project, scope)
        .into_iter()
        .filter_map(|file| crate::translations::language_file(db, project, file).as_ref())
        .find(|file| file.locale.is_some() && file.locale == default);
    let key = to_snake(&read.name);
    let names: BTreeSet<&str> = read
        .uses
        .words
        .iter()
        .map(|word| word.name.as_str())
        .chain(template_words(read))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let mut fills: Vec<String> = Vec::new();
            if let Some(member) = file.and_then(|file| file.member(&format!("{key}.{name}")))
                && let crate::translations::Body::Text(written) = &member.body
                && let Ok((template, _)) = &written.template
            {
                for field in template.fields() {
                    if !fills.iter().any(|held| held == field) {
                        fills.push(field.to_string());
                    }
                }
            }
            (name.to_string(), fills)
        })
        .collect()
}

/// The key of the template of each component on a page whose routes are all
/// `served`.
pub fn drawn_by(db: &dyn Db, project: Project, served: impl Fn(&str) -> bool) -> Vec<Key> {
    let pages =
        super::models(db, project).filter_map(|page| Some((page.load.as_ref()?, &page.component)));
    let journeys = || {
        let files = project.files(db).iter();
        files
            .flat_map(|file| super::journeys_in(db, project, *file))
            .filter_map(|read| read.model.as_ref())
    };
    let forms = journeys().filter_map(|journey| journey.form.as_ref());
    let questions = forms
        .filter(|form| served(&form.on_submit))
        .flat_map(super::FormModel::components)
        .filter(|(_, from)| served(from))
        .map(|(used, _)| used);
    pages
        .chain(journeys().map(|journey| (&journey.load, &journey.component)))
        .filter(|(load, _)| served(load))
        .filter_map(|(_, component)| component.as_ref())
        .chain(questions)
        .filter(|used| used.calls.iter().all(|call| served(&call.route)))
        .filter_map(|used| {
            let read = find(db, project, &used.domain, &used.name)?;
            let path = Name::new(db, read.template.clone()?);
            crate::types::template_body(db, project, path).key.clone()
        })
        .chain(parts::drawn_by(db, project, &served))
        .collect()
}

/// The component `name` of `domain`, when its declaration reads.
pub fn find<'db>(
    db: &'db dyn Db,
    project: Project,
    domain: &str,
    name: &str,
) -> Option<&'db ComponentRead> {
    reads(db, project).find(|read| {
        read.model
            .as_ref()
            .is_some_and(|model| model.domain == domain && model.name == name)
    })
}

/// The script of the component `read` as it is served: the file as it is
/// written, in a function that hands its `start` to Jadpo's own script
/// under `name`.
pub fn served(
    db: &dyn Db,
    project: Project,
    name: &str,
    read: &ComponentRead,
) -> (String, [u8; 32]) {
    let file = read
        .script
        .as_deref()
        .map_or("", |path| record(db, project, path));
    let text = format!(
        "jadpo.component('{name}', (() => {{ 'use strict';\n{file}\nreturn start; }})());\n"
    );
    let hash = Sha256::digest(text.as_bytes()).into();
    (text, hash)
}

/// The classes `app.css` may style in components: each component's own,
/// `component-<name>`, those its template writes, and any word its script
/// writes in quotes that could be one, since only running it would tell.
/// `None` when a component has a mistake, as what it writes after that may
/// not have been read.
pub fn classes(db: &dyn Db, project: Project) -> Option<Vec<String>> {
    if reads(db, project).any(|read| !read.problems.is_empty()) {
        return None;
    }
    let word = |word: &&str| {
        word.starts_with(|c: char| c.is_ascii_alphabetic())
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let all = reads(db, project).flat_map(|read| {
        let own = std::iter::once(jadpo_std::pages::component_class(&read.name));
        let drawn = read.drawn.classes.iter().cloned();
        let written = read
            .uses
            .texts
            .iter()
            .flat_map(|text| text.split_ascii_whitespace())
            .filter(word)
            .map(str::to_string);
        own.chain(drawn).chain(written)
    });
    Some(all.collect())
}

/// What is wrong with components beyond one file: what a template's
/// expressions do, a word used as what it isn't, and a script or a template
/// beside no component.
#[salsa::tracked(returns(ref))]
pub fn component_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for path in template_paths(db, project) {
        out.extend(
            crate::types::template_body(db, project, Name::new(db, path))
                .problems
                .iter()
                .cloned(),
        );
    }
    for read in reads(db, project) {
        if let Some(model) = &read.model {
            word_problems(db, project, &model.domain, read, &mut out);
        }
    }
    // A form that can't be read may use any of its domain's.
    let mut unread: Vec<&str> = Vec::new();
    let mut used: Vec<(&str, &str)> = project
        .files(db)
        .iter()
        .flat_map(|file| {
            let domain = match &location(db, project, *file).ownership {
                Ownership::Domain(domain) => domain.as_str(),
                _ => "",
            };
            let on = || platforms::platforms(db, project).iter();
            let pages =
                on().flat_map(|platform| super::general::pages_on(db, project, *file, *platform));
            let journeys =
                on().flat_map(|platform| super::journeys_on(db, project, *file, *platform));
            pages
                .map(|page| &page.uses)
                .chain(journeys.map(|journey| &journey.uses))
                .filter_map(move |used| Some((domain, used.as_deref()?)))
        })
        .collect();
    for file in project.files(db) {
        let Ownership::Domain(domain) = &location(db, project, *file).ownership else {
            continue;
        };
        let on = platforms::platforms(db, project).iter();
        for read in on.flat_map(|platform| super::journeys_on(db, project, *file, *platform)) {
            match &read.model {
                Some(model) => used.extend(
                    model
                        .form
                        .iter()
                        .flat_map(super::FormModel::components)
                        .map(|(used, _)| (domain.as_str(), used.name.as_str())),
                ),
                None => unread.push(domain),
            }
        }
    }
    parts::problems(db, project, &mut out);
    for read in reads(db, project) {
        let Some(model) = read.model.as_ref().filter(|model| model.replaces.is_none()) else {
            continue;
        };
        if unread.contains(&model.domain.as_str()) {
            continue;
        }
        if !used.contains(&(model.domain.as_str(), model.name.as_str())) {
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_UNUSED,
                    format!("No page uses `{}`", read.name),
                )
                .at(read.at.clone(), "drawn nowhere")
                .reason("A component is a part of its own domain's pages, so one no page uses is never seen, and what it shows and calls is checked against nothing.")
                .next(format!(
                    "Add `component: {}` to a page in `domains/{}/pages/`, or remove its files",
                    read.name, model.domain
                )),
            );
        }
    }
    for record in project.records(db) {
        let path = &record.path;
        if !jadpo_db::is_component_file(path)
            || reads(db, project)
                .any(|read| [&read.script, &read.template].contains(&&Some(path.clone())))
        {
            continue;
        }
        let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let first = record.text.as_deref().unwrap_or_default().lines().next();
        let end = u32::try_from(first.map_or(0, str::len)).unwrap_or(0);
        let name = to_camel(stem);
        out.push(
            Diagnostic::new(
                &rule::COMPONENT_FILE_MISSING,
                format!("`{file}` belongs to no component"),
            )
            .at(Span::new(path, 0, end), "no declaration beside it")
            .reason("A component's script and template sit beside its declaration and are named after it, so nothing uses a file without one.")
            .next(format!(
                "Declare `component {name}` in `{folder}/{stem}.jadpo`, or remove the file"
            )),
        );
    }
    out
}

/// A word with something to fill in is a function in the script and
/// nothing a template can write; any other is text.
fn word_problems(
    db: &dyn Db,
    project: Project,
    scope: &str,
    read: &ComponentRead,
    out: &mut Vec<Diagnostic>,
) {
    let words = words(db, project, scope, read);
    let fills = |name: &str| {
        words
            .iter()
            .find(|(held, _)| held == name)
            .map_or(&[][..], |(_, fills)| fills.as_slice())
    };
    for word in &read.uses.words {
        let (name, given) = (&word.name, fills(&word.name));
        if word.filled != given.is_empty() {
            continue;
        }
        let problem = match given {
            [] => Diagnostic::new(
                &rule::COMPONENT_SCRIPT_INVALID,
                format!("`words.{name}` has nothing to fill in"),
            )
            .at(word.at.clone(), "text, not a function")
            .reason("A word is a function in the script only when its wording in the default language has a `{placeholder}`.")
            .next(format!("Write `words.{name}`, or give its wording a `{{placeholder}}`")),
            _ => Diagnostic::new(
                &rule::COMPONENT_SCRIPT_INVALID,
                format!(
                    "`words.{name}` needs {}",
                    crate::and_list(&given.iter().map(|f| format!("`{f}`")).collect::<Vec<_>>())
                ),
            )
            .at(word.at.clone(), "a function, not text")
            .reason("Its wording in the default language has something to fill in, which only the script knows.")
            .next(format!("Write `words.{name}({{ {} }})`", given.join(", "))),
        };
        out.push(problem);
    }
    for (name, at) in &read.drawn.words {
        if !fills(name).is_empty() {
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_TEMPLATE_INVALID,
                    format!("`words.{name}` has something to fill in"),
                )
                .at(at.clone(), "nothing fills it in here")
                .reason("A component's own words are filled in by its script. A sentence about its data that the server writes is a message.")
                .next("Declare a `Message` and write `{{ translations.<domain>.<message>(...) }}`"),
            );
        }
    }
}

impl Reader<'_> {
    fn component(&mut self, decl: &ast::ComponentDecl, name: &str, domain: &str) -> ComponentRead {
        let at = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let mut read = ComponentRead {
            name: name.to_string(),
            model: None,
            at: at.clone(),
            script: None,
            template: None,
            uses: Default::default(),
            drawn: Default::default(),
            pictures: Vec::new(),
            problems: Vec::new(),
        };
        let items = self.items(decl.member_list(), "a component", &ITEMS, &[]);
        let get = |item: &str| {
            items
                .iter()
                .find(|(held, _, _)| *held == item)
                .map(|(_, member, span)| (member, span.clone()))
        };
        let replaces = match get("replaces") {
            Some((member, key)) => match self.replaces(member, key) {
                None => return read,
                part => part,
            },
            None => None,
        };
        for item in ["calls", "settings"] {
            if let Some((_, key)) = get(item).filter(|_| replaces.is_some()) {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("A component with `replaces:` has no `{item}:`"),
                    (key, "for a component with a script"),
                    "It is a template alone. What can be done with a record is its page's `actions:`, and `{{ jadpo.buttons }}` puts them in its card or its row.",
                    format!("Remove `{item}:`"),
                );
                return read;
            }
        }
        let calls = get("calls").map(|(member, key)| self.calls(member, key));
        let settings = get("settings")
            .map(|(member, key)| self.settings(member, key))
            .unwrap_or_default();
        let said = platforms::said(
            self.path,
            name,
            platforms::Of::Component,
            decl.member_list(),
        );
        let differs = self.settings_on(&settings, &said);
        if let Some(part) = replaces.filter(|part| !part.takes()) {
            if let Some((_, key)) = get("takes") {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("{} is given nothing", part.called()),
                    (key, "nothing to take"),
                    "It is the same for every record, so its template has Jadpo's own pieces and its own words, and no `data`.",
                    "Remove `takes:`",
                );
                return read;
            }
            read.model = Some(Arc::new(ComponentModel {
                name: name.to_string(),
                domain: domain.to_string(),
                item: String::new(),
                many: false,
                replaces,
                calls: Vec::new(),
                settings: Vec::new(),
                on: said.on,
                differs: Vec::new(),
            }));
            return read;
        }
        let Some((member, key)) = get("takes") else {
            self.report(
                &rule::COMPONENT_DECLARATION_INVALID,
                format!("`{name}` has no `takes:`"),
                (at, "given nothing"),
                "A component shows what the page's route returns, and `takes:` says what that is, so its template and its page are checked against it.",
                match replaces {
                    Some(Part::Tag) => "Add `takes: <Enum>`, the enum whose values it draws",
                    Some(_) => "Add `takes: <Output>`",
                    None => "Add `takes: <Output>`, or `takes: [<Output>]` for a list",
                },
            );
            return read;
        };
        let held = match replaces {
            Some(Part::Tag) => self
                .takes_enum(member, key.clone())
                .map(|item| (item, false)),
            _ => self.takes(member, key.clone()),
        };
        if let Some((item, many)) = held {
            if let Some(part) = replaces.filter(|_| many) {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("{} is given one record, not a list", part.called()),
                    (key, "a list"),
                    "The template is drawn once for each record of a list.",
                    "Write `takes: <Output>`, without the brackets",
                );
                return read;
            }
            read.model = Some(Arc::new(ComponentModel {
                name: name.to_string(),
                domain: domain.to_string(),
                item,
                many,
                replaces,
                calls: calls.unwrap_or_default(),
                settings,
                on: said.on,
                differs,
            }));
        }
        read
    }

    /// `takes: PileView`, or `takes: [PileView]` for a list of them.
    fn takes(&mut self, member: &ast::Member, key: Span) -> Option<(String, bool)> {
        let value = member.value();
        let at = value.as_ref().map_or(key, |value| self.span(value));
        let (named, many) = match value {
            Some(Expr::ListExpr(list)) => {
                let mut held = list.exprs();
                let first = held.next().filter(|_| held.next().is_none());
                (first, true)
            }
            other => (other, false),
        };
        let ty = named
            .filter(|named| matches!(named, Expr::NameRef(_) | Expr::FieldExpr(_)))
            .map(|named| self.lookup.resolve(&TypeRef::from_expr(&named)));
        match ty {
            // An unknown name is reported by resolution.
            Some(Ty::Error) => None,
            Some(Ty::Named(name)) if self.lookup.base(&name) == Some(FieldsBase::Output) => {
                Some((name, many))
            }
            _ => {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    "`takes:` doesn't name an `Output`",
                    (at, "not what a route returns"),
                    "A component is given what its page's route returns: one `Output`, or a list of one.",
                    "Write `takes: <Output>`, or `takes: [<Output>]` for a list",
                );
                None
            }
        }
    }

    /// `takes: OrderStage`: the enum whose values a tag draws.
    fn takes_enum(&mut self, member: &ast::Member, key: Span) -> Option<String> {
        let value = member.value();
        let at = value.as_ref().map_or(key, |value| self.span(value));
        let ty = value
            .filter(|named| matches!(named, Expr::NameRef(_) | Expr::FieldExpr(_)))
            .map(|named| self.lookup.resolve(&TypeRef::from_expr(&named)));
        match ty {
            // An unknown name is reported by resolution.
            Some(Ty::Error) => None,
            Some(Ty::Named(name))
                if matches!(self.lookup.def(&name), Some(crate::types::Def::Enum { .. })) =>
            {
                Some(name)
            }
            _ => {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    "`takes:` doesn't name an enum",
                    (at, "not an enum"),
                    "A tag says which of an enum's values a record is at, so its component is given that value.",
                    "Write `takes: <Enum>`, the enum whose values it draws",
                );
                None
            }
        }
    }

    /// `calls: { move: [errand_id, pile_id] }`: each call and what it sends.
    fn calls(&mut self, member: &ast::Member, key: Span) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        for (name, held, span) in self.named(member, key, "calls") {
            let Some(Expr::ListExpr(list)) = held.value() else {
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("`{name}` doesn't list what it sends"),
                    (span, "not a list of names"),
                    "A page checks that its route takes what the component sends, so each call lists it.",
                    format!("Write `{name}: [<name>, <name>]`, or `{name}: []` when it sends nothing"),
                );
                continue;
            };
            let mut sent: Vec<String> = Vec::new();
            for value in list.exprs() {
                let written = tree::written(jadpo_syntax::ast::AstNode::syntax(&value));
                let plain = matches!(value, Expr::NameRef(_)) && is_lower_snake(&written);
                if !plain || sent.contains(&written) {
                    let span = self.span(&value);
                    let (message, label, next) = match plain {
                        true => (
                            format!("`{name}` sends `{written}` twice"),
                            "sent again",
                            format!("Remove one `{written}`"),
                        ),
                        false => (
                            format!("`{written}` isn't a name `{name}` can send"),
                            "not a name",
                            "Write the name of a field or of something in the route's path"
                                .to_string(),
                        ),
                    };
                    self.report(
                        &rule::COMPONENT_DECLARATION_INVALID,
                        message,
                        (span, label),
                        "A call lists each name it sends once: the fields of the route's input, and what its path asks for.",
                        next,
                    );
                    continue;
                }
                sent.push(written);
            }
            out.push((name, sent));
        }
        out
    }

    /// `settings: { piles_on_screen: 3 }`: what can be set, and what each is
    /// when a page doesn't say.
    fn settings(&mut self, member: &ast::Member, key: Span) -> Vec<(String, SettingValue)> {
        let mut out = Vec::new();
        for (name, held, span) in self.named(member, key, "settings") {
            if let Some(value) = self.setting(&name, &held, span) {
                out.push((name, value));
            }
        }
        out
    }

    /// What is set differently on a platform.
    fn settings_on(
        &mut self,
        settings: &[(String, SettingValue)],
        said: &platforms::Said,
    ) -> Vec<(Platform, String, SettingValue)> {
        let mut out = Vec::new();
        for platform in Platform::ALL {
            for change in said.changes_on(platform) {
                let Some((name, member)) = change.replaced() else {
                    continue;
                };
                let key = self.span(member);
                let held = settings.iter().find(|(held, _)| held == name);
                let Some((_, held)) = held else { continue };
                let Some(value) = self.setting(name, member, key.clone()) else {
                    continue;
                };
                if value.kind() != held.kind() {
                    let at = member.value().map_or(key, |value| self.span(&value));
                    self.report(
                        &rule::COMPONENT_DECLARATION_INVALID,
                        format!(
                            "{}, `{name}` is {}",
                            platforms::on_each(&[platform]),
                            held.kind()
                        ),
                        (at, "another kind of value"),
                        "The value in `settings:` says what kind of value the script expects.",
                        format!("Write {}", held.kind()),
                    );
                    continue;
                }
                out.push((platform, name.to_string(), value));
            }
        }
        out
    }

    /// One setting's value, which is sent to the browser as it is written.
    pub(super) fn setting(
        &mut self,
        name: &str,
        member: &ast::Member,
        key: Span,
    ) -> Option<SettingValue> {
        let value = member.value();
        let found = value.as_ref().and_then(SettingValue::read);
        if found.is_none() {
            let at = value.as_ref().map_or(key, |value| self.span(value));
            self.report(
                &rule::COMPONENT_DECLARATION_INVALID,
                format!("`{name}` isn't a whole number, text, `true` or `false`"),
                (at, "can't be set to this"),
                "A setting is sent to the browser as it is written here, so it is never worked out or read from `config`, which may hold a secret.",
                format!("Write the value itself, such as `{name}: 3`"),
            );
        }
        found
    }

    /// The names in a block, each once and in lower_snake_case.
    pub(super) fn named(
        &mut self,
        member: &ast::Member,
        key: Span,
        item: &str,
    ) -> Vec<(String, ast::Member, Span)> {
        let Some(block) = member.block().filter(|_| member.value().is_none()) else {
            self.report(
                &rule::COMPONENT_DECLARATION_INVALID,
                format!("`{item}:` isn't a block"),
                (key, "not `{ ... }`"),
                "Each has a name, which the script uses.",
                format!("Write `{item}: {{ <name>: ... }}`"),
            );
            return Vec::new();
        };
        let mut out: Vec<(String, ast::Member, Span)> = Vec::new();
        for held in block.member_items() {
            let name = match &held {
                MemberItem::Member(member) => member.member_key().map(|key| {
                    let written = tree::written(jadpo_syntax::ast::AstNode::syntax(&key));
                    (written, self.span(&key), member.clone())
                }),
                _ => None,
            };
            let Some((name, span, member)) = name.filter(|(name, _, _)| is_lower_snake(name))
            else {
                let span = self.span(&held);
                self.report(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("This isn't one of the `{item}:`"),
                    (span, "not `<name>: ...`"),
                    "Each is a name in lower_snake_case, which the script uses, and what it is.",
                    format!("Write `<name>: ...`, or remove it from `{item}:`"),
                );
                continue;
            };
            if let Some((_, _, first)) = out.iter().find(|(held, _, _)| *held == name) {
                self.out.push(
                    Diagnostic::new(
                        &rule::COMPONENT_DECLARATION_INVALID,
                        format!("`{name}` is given twice"),
                    )
                    .at(span, "given again")
                    .also(first.clone(), "first given here")
                    .reason("Each is given once, so there is never a question of which counts.")
                    .next(format!("Remove one `{name}`")),
                );
                continue;
            }
            out.push((name, member, span));
        }
        out
    }

    /// Finds the script and the template beside a component.
    fn files(&mut self, read: &mut ComponentRead) {
        let folder = self.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let stem = format!("{folder}/{}", to_snake(&read.name));
        // A declaration outside `components/` is told where it goes.
        if !jadpo_db::is_component_file(&format!("{stem}.js")) {
            return;
        }
        let records = self.project.records(self.db);
        let find = |extension: &str| {
            let path = format!("{stem}{extension}");
            records.iter().any(|held| held.path == path).then_some(path)
        };
        read.script = find(".js");
        read.template = find(".html");
        // One in a declaration that doesn't read may be meant for a card.
        let part = read.model.as_ref().map(|model| model.replaces);
        if let (Some(Some(part)), Some(path)) = (part, &read.script) {
            self.report(
                &rule::COMPONENT_DECLARATION_INVALID,
                format!("`{}` has a script, and {} has none", read.name, part.noun()),
                (read.at.clone(), "a template alone"),
                "A component with `replaces:` changes how a part of Jadpo's own looks. One with a script is a part of a page, named in its `component:`.",
                format!("Remove `{path}`, or remove `replaces:`"),
            );
        }
        // One that only draws needs none.
        let scripted = read.model.as_ref().is_some_and(|model| {
            model.replaces.is_none() && !(model.calls.is_empty() && model.settings.is_empty())
        });
        for (found, extension, what, why) in [
            (
                &read.script,
                ".js",
                "script",
                "`calls:` and `settings:` are for a component's script, which makes the calls and reads what is set. A component that only draws has neither, and needs no script.",
            ),
            (
                &read.template,
                ".html",
                "template",
                "The template is drawn on the server, so the page can be read before the script runs and without it.",
            ),
        ] {
            if found.is_none() && (extension == ".html" || scripted) {
                self.report(
                    &rule::COMPONENT_FILE_MISSING,
                    format!("`{}` has no {what}", read.name),
                    (read.at.clone(), "a file is missing"),
                    why,
                    format!("Create `{stem}{extension}`"),
                );
            }
        }
    }
}
