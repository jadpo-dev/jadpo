//! The words of a journey (area 22, "Words"): a page holds none, so each
//! stage's title and text are in its domain's language files, nested under
//! the journey's name as the journey nests them:
//!
//! ```text
//! place_order: {
//!     stages: {
//!         placed: "We've got your order" {
//!             say: "We'll start packing soon."
//!         }
//!     }
//! }
//! ```
//!
//! Each wording is one [`Subject`] with a dotted key,
//! `place_order.stages.placed` and `place_order.stages.placed.say`, so what
//! every translation has is theirs too: each supported locale words them,
//! a stale one is found, and a translation service is sent them.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, ItemKind, Project, Symbol, symbols};
use jadpo_std::translation::ParamKind;

use super::declared::{Class, Kind, Mode, Subject, Subjects, classify, scope_of, subjects};
use super::exchange::string_literal;
use super::language::{LanguageFile, Member};
use crate::case::to_snake;
use crate::journeys::{FieldModel, FormModel, journeys_in};
use crate::lookups::{Lookup, Name, file_at};
use crate::types::TypeView;

/// The block that holds what a journey says at each stage.
const STAGES: &str = "stages";

/// The member that holds a stage's text, under its title.
pub(super) const SAY: &str = "say";

/// The member that nests the words of the journey called `name`.
pub fn page_key(name: &str) -> String {
    to_snake(name)
}

/// A scope's journeys, in path order.
fn journeys<'a>(db: &'a dyn Db, project: Project, scope: &str) -> Vec<&'a Symbol> {
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| symbol.kind == ItemKind::Journey && !symbol.test)
        .filter(|symbol| scope_of(&symbol.ownership).as_deref() == Some(scope))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    found
}

/// The scopes with a journey, whose words need language files.
pub(super) fn scopes(db: &dyn Db, project: Project) -> BTreeSet<String> {
    symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| symbol.kind == ItemKind::Journey && !symbol.test)
        .filter_map(|symbol| scope_of(&symbol.ownership))
        .collect()
}

/// The members of a scope's language files that nest a journey's words.
#[salsa::tracked(returns(ref))]
pub(super) fn journey_keys<'db>(
    db: &'db dyn Db,
    project: Project,
    scope: Name<'db>,
) -> BTreeSet<String> {
    journeys(db, project, scope.text(db))
        .into_iter()
        .map(|symbol| to_snake(&symbol.name))
        .collect()
}

/// Everything a scope's language files word: its [`subjects`], and its
/// journeys' words. Code calls only the first, and reading a journey reads
/// the routes, so what one call asks never depends on these.
#[salsa::tracked(returns(ref))]
pub fn worded<'db>(db: &'db dyn Db, project: Project, scope: Name<'db>) -> Subjects {
    let mut out = subjects(db, project, scope).clone();
    for symbol in journeys(db, project, scope.text(db)) {
        let key = to_snake(&symbol.name);
        // A name another subject of the scope took is the naming rules' to
        // report; the first is kept.
        if out.get(&key).is_some() {
            continue;
        }
        let read = file_at(db, project, Name::new(db, symbol.path.clone())).and_then(|file| {
            journeys_in(db, project, file)
                .iter()
                .find(|read| read.name == symbol.name)
        });
        let Some((read, model)) = read.and_then(|read| Some((read, read.model.as_ref()?))) else {
            out.unread.push(key);
            continue;
        };
        let lookup = Lookup::within(db, project, &symbol.ownership);
        let mut say = |key: String, kind: Kind, shown: &Shown, what: String| {
            out.list.push(Subject {
                key,
                type_name: shown.of.clone(),
                kind,
                symbol: symbol.clone(),
                name_span: read.stages_span.clone(),
                params: Vec::new(),
                placeholders: shown.fields.clone(),
                mode: Mode::Plain,
                formats: Vec::new(),
                broken: false,
                builtin: None,
                description: Some(what),
            });
        };
        if let Some(form) = &model.form {
            form_words(&lookup, &key, &symbol.name, form, &mut say);
        }
        let shown = written(&lookup, &model.output);
        for stage in &model.stages {
            let buttons = &stage.buttons;
            let next = &stage.next;
            let stage = &stage.name;
            let title = format!("{key}.{STAGES}.{stage}");
            let when = format!(
                "of the page `{}` when its record is at `{stage}`",
                symbol.name
            );
            say(
                title.clone(),
                Kind::PageWords,
                &shown,
                format!("The title {when}."),
            );
            say(
                format!("{title}.{SAY}"),
                Kind::PageText,
                &shown,
                format!("The text under the title {when}."),
            );
            let (turn, rest, others) = model.people.seen_by(next);
            let each = turn
                .iter()
                .map(|person| (person.name.as_str(), person.written.as_str(), true))
                .chain(
                    rest.iter()
                        .map(|p| (p.name.as_str(), p.written.as_str(), false)),
                )
                .chain(others.then_some(("others", "everyone else", true)));
            for (name, who, needed) in each {
                let own = format!("{title}.seen_by.{name}");
                say(
                    own.clone(),
                    if needed {
                        Kind::PageWords
                    } else {
                        Kind::PageText
                    },
                    &shown,
                    format!("The title {when}, for {who}."),
                );
                say(
                    format!("{own}.{SAY}"),
                    Kind::PageText,
                    &shown,
                    format!("The text under the title {when}, for {who}."),
                );
            }
            for button in buttons {
                let label = format!("{title}.actions.{}", button.name);
                let of = format!("the button `{}` {when}", button.name);
                say(
                    label.clone(),
                    Kind::PageWords,
                    &shown,
                    format!("What {of} says."),
                );
                if button.needs.is_some() {
                    say(
                        format!("{label}.needs"),
                        Kind::PageWords,
                        &shown,
                        format!("Why {of} can't be pressed yet."),
                    );
                }
                field_words(&lookup, &label, &symbol.name, &button.fields, &mut say);
            }
        }
    }
    out
}

/// What a wording can write: the fields of the type of this name.
struct Shown {
    of: String,
    fields: Vec<(String, ParamKind)>,
}

/// The fields of an output that a wording can write.
fn written(lookup: &Lookup<'_>, output: &str) -> Shown {
    let fields = lookup
        .fields(output)
        .iter()
        .flat_map(|fields| fields.iter())
        .filter_map(|field| match classify(lookup, &field.declared) {
            Class::Kind(
                kind
                @ (ParamKind::Text | ParamKind::Number | ParamKind::Money | ParamKind::Percent),
            ) => Some((field.name.clone(), kind)),
            _ => None,
        })
        .collect();
    Shown {
        of: output.to_string(),
        fields,
    }
}

/// What the answers asked for under `above` are called, and what goes with
/// choosing one.
fn field_words(
    lookup: &Lookup<'_>,
    above: &str,
    page: &str,
    fields: &[FieldModel],
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
    };
    for field in fields {
        let label = format!("{above}.fields.{}", field.name);
        let of = format!("`{}` on the page `{page}`", field.name);
        say(
            label.clone(),
            Kind::PageWords,
            &nothing,
            format!("What the answer {of} is called."),
        );
        say(
            format!("{label}.hint"),
            Kind::PageText,
            &nothing,
            format!("Help with the answer {of}."),
        );
        let Some(choices) = &field.choices else {
            continue;
        };
        let item = written(lookup, &choices.item);
        let mut more = |name: &str, item: &Shown, what: &str| {
            say(
                format!("{label}.{name}"),
                Kind::PageWords,
                item,
                format!("{what}, for the answer {of}."),
            );
        };
        if field.many {
            more("none", &nothing, "What is said before anything is added");
            more("add", &item, "The button that adds one");
            more("count", &item, "What the number of one is called");
            more("remove", &item, "The button that takes one away");
            if choices.price.is_some() {
                more("total", &nothing, "What the price of them all is called");
            }
        } else {
            more(
                "none",
                &nothing,
                "What is said when there is nothing to choose",
            );
        }
        if choices.left.is_some() {
            more("left.some", &item, "How many are left");
            more("left.none", &item, "What is said when none are left");
            // Only a basket asks for more than one.
            if field.many {
                more("left.short", &item, "What is said when too few are left");
            }
        }
    }
}

/// What a form says: each step's question, what each answer is called, and
/// the button that sends it. Nothing is known yet, so only a choice's words
/// can write anything: what its route returns for it.
fn form_words(
    lookup: &Lookup<'_>,
    journey: &str,
    page: &str,
    form: &FormModel,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
    };
    let form_key = format!("{journey}.form");
    for step in &form.steps {
        let title = format!("{form_key}.steps.{}", step.name);
        say(
            title.clone(),
            Kind::PageWords,
            &nothing,
            format!("What the step `{}` of the page `{page}` asks.", step.name),
        );
        say(
            format!("{title}.{SAY}"),
            Kind::PageText,
            &nothing,
            format!(
                "The text under what the step `{}` of the page `{page}` asks.",
                step.name
            ),
        );
        field_words(lookup, &title, page, &step.fields, say);
    }
    let check = format!("{form_key}.check");
    say(
        check.clone(),
        Kind::PageWords,
        &nothing,
        format!(
            "The title where the answers to the page `{page}` are checked before they are sent."
        ),
    );
    say(
        format!("{check}.send"),
        Kind::PageWords,
        &nothing,
        format!("The button that sends the answers to the page `{page}`."),
    );
}

/// The last name of a dotted key.
pub(super) fn last(key: &str) -> &str {
    key.rsplit_once('.').map_or(key, |(_, last)| last)
}

/// The name of the block a dotted key is in, `place_order.stages`.
pub(super) fn parent(key: &str) -> &str {
    key.rsplit_once('.').map_or("", |(parent, _)| parent)
}

/// A block of a language file that nests a journey's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The dotted name of what it is in.
    pub name: String,
    /// Its braces: where a title goes before it, and a member at its end.
    pub open: u32,
    pub close: u32,
}

/// Words to add below one place, as they nest.
#[derive(Debug, Default)]
struct Nest {
    text: Option<String>,
    inner: Vec<(String, Nest)>,
}

impl Nest {
    fn put(&mut self, path: &[&str], text: &str) {
        let Some((first, rest)) = path.split_first() else {
            self.text = Some(text.to_string());
            return;
        };
        let at = match self.inner.iter().position(|(name, _)| name == first) {
            Some(at) => at,
            None => {
                self.inner.push(((*first).to_string(), Nest::default()));
                self.inner.len() - 1
            }
        };
        self.inner[at].1.put(rest, text);
    }

    /// The members, each `name: "text" { ... }`.
    fn members(&self) -> String {
        let mut out = String::new();
        for (name, nest) in &self.inner {
            out.push_str(name);
            out.push(':');
            if let Some(text) = &nest.text {
                out.push(' ');
                out.push_str(&string_literal(text));
            }
            if !nest.inner.is_empty() {
                out.push_str(&format!(" {{\n{}}}", nest.members()));
            }
            out.push('\n');
        }
        out
    }
}

/// The edits that write a journey's words into a language file, each
/// `(start, end, replacement)`, and the members to add at its end.
pub(super) fn write(
    file: Option<&LanguageFile>,
    changes: &[(&str, &str)],
) -> (Vec<(usize, usize, String)>, Option<String>) {
    let member = |name: &str| -> Option<&Member> { file?.member(name) };
    let block = |name: &str| file?.blocks.iter().find(|block| block.name == name);
    let mut edits = Vec::new();
    let mut new = Nest::default();
    // Members to add at the end of a block, by where it closes, and blocks
    // to give a title that has none, by where it ends.
    let mut at_close: BTreeMap<u32, Nest> = BTreeMap::new();
    let mut after: BTreeMap<u32, Nest> = BTreeMap::new();
    for (key, text) in changes {
        if let Some(found) = member(key) {
            edits.push((
                found.span.start as usize,
                found.span.end as usize,
                string_literal(text),
            ));
            continue;
        }
        // A block with no title yet.
        if let Some(found) = block(key) {
            let open = found.open as usize;
            edits.push((open, open, format!("{} ", string_literal(text))));
            continue;
        }
        let path: Vec<&str> = key.split('.').collect();
        let place = (1..path.len()).rev().find_map(|depth| {
            let above = path[..depth].join(".");
            if let Some(found) = block(&above) {
                Some((depth, found.close, true))
            } else {
                member(&above).map(|found| (depth, found.span.end, false))
            }
        });
        match place {
            Some((depth, close, true)) => {
                at_close.entry(close).or_default().put(&path[depth..], text);
            }
            Some((depth, end, false)) => {
                after.entry(end).or_default().put(&path[depth..], text);
            }
            None => new.put(&path, text),
        }
    }
    for (close, nest) in at_close {
        edits.push((close as usize, close as usize, nest.members()));
    }
    for (end, nest) in after {
        edits.push((
            end as usize,
            end as usize,
            format!(" {{\n{}}}", nest.members()),
        ));
    }
    let new = new.members();
    let new = new.trim_end();
    (edits, (!new.is_empty()).then(|| new.to_string()))
}
