//! The script some pages are sent, in the runtime plan (area 22, "Pages with
//! a script"; chunk PG8): which pages, and what it says in each language.

use jadpo_check::journeys::Platform;
use jadpo_db::{Db, Project};
use jadpo_std::jadpo_text::{Feature, MESSAGES, Message, SHIPS_IN, Shape};
use jadpo_std::page_script::{PageScript, ScriptWord};
use jadpo_std::pages::PagePlan;
use jadpo_std::translation::{Piece, Wording};

/// The script of `project`'s pages as `platform` has them; `None` when none of `served` needs it.
pub(crate) fn script(
    db: &dyn Db,
    project: Project,
    platform: Platform,
    served: &[PagePlan],
) -> Option<PageScript> {
    let mut journeys = jadpo_check::page_script::journeys_on(db, project, platform);
    journeys.retain(|name| served.iter().any(|page| page.name == *name));
    if journeys.is_empty() {
        return None;
    }
    let app_name = jadpo_check::emails::settings(db, project)
        .display_name
        .clone()
        .unwrap_or_default();
    let mut words: Vec<(u32, Vec<ScriptWord>)> = Vec::new();
    for entry in &jadpo_check::translations::jadpo::analysis(db, project).entries {
        let message = entry
            .key
            .strip_prefix("jadpo.")
            .and_then(|key| messages().find(|message| message.key == key));
        let Some(message) = message else {
            continue;
        };
        for (locale, wording) in &entry.wordings {
            let Wording::Plain(template) = wording else {
                continue;
            };
            // `{app_name}` is all any of them may write.
            let text = template
                .pieces
                .iter()
                .map(|piece| match piece {
                    Piece::Text(text) => text.as_str(),
                    _ => app_name.as_str(),
                })
                .collect();
            let said = word(message, text);
            match words.iter_mut().find(|(at, _)| at == locale) {
                Some((_, held)) => held.push(said),
                None => words.push((*locale, vec![said])),
            }
        }
    }
    Some(PageScript {
        journeys,
        words,
        store: jadpo_check::page_script::store(db, project),
    })
}

/// The script on the pages of `journeys`, in the words Jadpo ships: what
/// [`crate::Plan::with_page_script`] gives.
pub(crate) fn in_english<J: ToString>(journeys: &[J]) -> PageScript {
    let words = messages()
        .filter_map(|message| match message.shape {
            Shape::Plain(text) => Some(word(message, text.to_string())),
            Shape::Variants(_) => None,
        })
        .collect::<Vec<_>>();
    PageScript {
        journeys: journeys.iter().map(ToString::to_string).collect(),
        words: SHIPS_IN
            .iter()
            .filter_map(|locale| Some((jadpo_std::locale_ordinal(locale)?, words.clone())))
            .collect(),
        store: None,
    }
}

fn messages() -> impl Iterator<Item = &'static Message> {
    MESSAGES
        .iter()
        .filter(|message| message.feature == Feature::PageScript)
}

fn word(message: &Message, text: String) -> ScriptWord {
    ScriptWord {
        name: message.key.trim_start_matches("page_").to_string(),
        text,
    }
}
