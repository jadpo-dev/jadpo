//! Components in the runtime plan (area 22, "An app's own components";
//! chunk PG8): what each page that uses one draws it from, and the scripts
//! of those a deployable's pages use, so every host sends the same bytes.

use std::cell::RefCell;

use jadpo_check::journeys::SettingValue;
use jadpo_check::journeys::components::{
    self,
    parts::{self, Part},
    uses::UseModel,
};
use jadpo_check::journeys::platforms::Platform;
use jadpo_check::lookups::Name;
use jadpo_check::translations::{page_key, words_on};
use jadpo_db::{Db, Project};
use jadpo_graph::Key;
use jadpo_std::components::{ComponentScript, PageCall, PageComponent, Setting};
use jadpo_std::pages::{PageCard, component_class};

pub(crate) struct Components<'a> {
    db: &'a dyn Db,
    project: Project,
    /// A callable's number by its key.
    callable: &'a dyn Fn(&Key) -> Option<u32>,
    /// The scripts of those used so far.
    scripts: RefCell<Vec<ComponentScript>>,
}

impl<'a> Components<'a> {
    pub(crate) fn new(
        db: &'a dyn Db,
        project: Project,
        callable: &'a dyn Fn(&Key) -> Option<u32>,
    ) -> Components<'a> {
        Components {
            db,
            project,
            callable,
            scripts: RefCell::default(),
        }
    }

    /// The scripts of the components used, each once.
    pub(crate) fn scripts(self) -> Vec<ComponentScript> {
        self.scripts.into_inner()
    }

    /// The component `used` as a page draws it, each route by its number;
    /// `None` where one isn't served.
    pub(crate) fn used(
        &self,
        platform: Platform,
        used: &UseModel,
        route: &dyn Fn(&str) -> Option<u32>,
    ) -> Option<PageComponent> {
        let (db, project) = (self.db, self.project);
        let read = components::find(db, project, &used.domain, &used.name)?;
        let calls = used
            .calls
            .iter()
            .map(|call| {
                Some(PageCall {
                    name: call.name.clone(),
                    route: route(&call.route)?,
                    path: call.path.clone(),
                    fields: call.fields.clone(),
                })
            })
            .collect::<Option<_>>()?;
        let template = Name::new(db, read.template.clone()?);
        let checked = jadpo_check::types::template_body(db, project, template);
        let template = (self.callable)(checked.key.as_ref()?)?;
        let words = words_on(db, project, Name::new(db, used.domain.clone()), platform);
        let word = |name: &str| {
            let key = format!("{}.{name}", page_key(&used.name));
            words.iter().find(|entry| entry.key == key).cloned()
        };
        let mut read_by_script: Vec<&str> = read
            .uses
            .words
            .iter()
            .map(|word| word.name.as_str())
            .collect();
        read_by_script.sort_unstable();
        read_by_script.dedup();
        Some(PageComponent {
            class: component_class(&used.name),
            template,
            written: components::template_words(read)
                .into_iter()
                .map(word)
                .collect::<Option<_>>()?,
            data: read.uses.data,
            words: read_by_script
                .into_iter()
                .map(|name| Some((name.to_string(), word(name)?)))
                .collect::<Option<_>>()?,
            settings: used
                .settings
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        SettingValue::Int(value) => Setting::Int(*value),
                        SettingValue::Text(text) => Setting::Text(text.clone()),
                        SettingValue::Bool(held) => Setting::Bool(*held),
                    };
                    (name.clone(), value)
                })
                .collect(),
            more: None,
            none: None,
            calls,
            script: match read.script {
                Some(_) => Some(self.script(used, read)?),
                None => None,
            },
        })
    }

    /// The app's own `part` for each `item`, which is empty for one that is
    /// given nothing; `None` when Jadpo draws it, or nothing this deployable
    /// serves shows it.
    pub(crate) fn part(&self, platform: Platform, part: Part, item: &str) -> Option<PageCard> {
        let (db, project) = (self.db, self.project);
        let read = parts::part_of(db, project, part, item)?;
        let model = read.model.as_ref()?;
        let template = Name::new(db, read.template.clone()?);
        let checked = jadpo_check::types::template_body(db, project, template);
        let words = words_on(db, project, Name::new(db, model.domain.clone()), platform);
        let word = |name: &str| {
            let key = format!("{}.{name}", page_key(&model.name));
            words.iter().find(|entry| entry.key == key).cloned()
        };
        Some(PageCard {
            class: component_class(&model.name),
            template: (self.callable)(checked.key.as_ref()?)?,
            given: part.takes(),
            written: components::template_words(read)
                .into_iter()
                .map(word)
                .collect::<Option<_>>()?,
            pieces: parts::pieces(read)
                .into_iter()
                .map(str::to_string)
                .collect(),
        })
    }

    /// The place of a component's script among those served.
    fn script(&self, used: &UseModel, read: &components::ComponentRead) -> Option<u32> {
        let own = page_key(&used.name);
        let name = format!("{}.{own}", used.domain);
        let mut scripts = self.scripts.borrow_mut();
        let at = match scripts.iter().position(|held| held.name == name) {
            Some(at) => at,
            None => {
                let (text, hash) = components::served(self.db, self.project, &name, read);
                let short: String = hash.iter().take(4).map(|b| format!("{b:02x}")).collect();
                let dashed = |name: &str| name.replace('_', "-");
                scripts.push(ComponentScript {
                    path: format!(
                        "/_jadpo/{}-{}-{short}.js",
                        dashed(&used.domain),
                        dashed(&own)
                    ),
                    name,
                    hash,
                    text,
                });
                scripts.len() - 1
            }
        };
        u32::try_from(at).ok()
    }
}
