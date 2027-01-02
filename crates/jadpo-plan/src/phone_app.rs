//! What `jadpo pages android` makes an app of (area 22, "An app for
//! Android"; chunk PG24): what the phone calls it, its colours and icon, what
//! it says around the pages, and the page it opens on. It is read when that
//! runs and is in no plan, so a server carries none of it.

use jadpo_check::theme::theme;
use jadpo_db::{Db, Project};
use jadpo_std::LocalePlan;
use jadpo_std::http::RouteTable;
use jadpo_std::jadpo_text::{Feature, MESSAGES};
use jadpo_std::pages::{PagePlan, PageSegment};
use jadpo_std::translation::{Piece, Wording};

use crate::theme::{Shades, hex};

/// An app for Android, as the application's source has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidApp {
    pub application_id: String,
    /// Under its icon.
    pub name: String,
    /// What it says around a page, by its key, in each finished language:
    /// its tag, `en-GB`, and its words. The application's own language is
    /// first.
    pub words: Vec<(String, Vec<(String, String)>)>,
    /// The brand's own shades on a light page and a dark one, by the names
    /// of `colors.xml`; none for an application with no brand colour.
    pub light: Vec<(&'static str, String)>,
    pub dark: Vec<(&'static str, String)>,
    /// `icon.png`, when there is one.
    pub icon: Option<Vec<u8>>,
    /// The address of the page it opens on.
    pub start: String,
}

/// The app for Android of `project`, whose pages are in `table`. `None` when
/// the application has none, or Android has no page to open it on.
pub fn android(db: &dyn Db, project: Project, table: &RouteTable) -> Option<AndroidApp> {
    let named = jadpo_check::phone_apps::phone_apps(db, project)
        .android
        .as_ref()?;
    let brand = theme(db, project).brand;
    let shades = |dark: bool| {
        brand.map_or_else(Vec::new, |brand| {
            let all = Shades::of(brand, dark);
            vec![
                ("brand", hex(all.button)),
                ("on_brand", hex(all.on_button)),
                ("mark", hex(all.mark)),
            ]
        })
    };
    let own = jadpo_check::emails::settings(db, project);
    Some(AndroidApp {
        application_id: named.application_id.clone(),
        name: own.display_name.clone()?,
        words: words(db, project),
        light: shades(false),
        dark: shades(true),
        icon: crate::pages::site_icon(db, project).map(|icon| icon.bytes),
        start: start(table)?,
    })
}

/// What the app says in each language it is finished in.
fn words(db: &dyn Db, project: Project) -> Vec<(String, Vec<(String, String)>)> {
    let plan = jadpo_check::locales::locales(db, project).plan.as_ref();
    let mut out: Vec<(u32, Vec<(String, String)>)> = Vec::new();
    for entry in &jadpo_check::translations::jadpo::analysis(db, project).entries {
        let key = entry.key.strip_prefix("jadpo.").unwrap_or_default();
        let ours = MESSAGES
            .iter()
            .any(|message| message.feature == Feature::PhoneApp && message.key == key);
        if !ours {
            continue;
        }
        for (locale, wording) in &entry.wordings {
            let Wording::Plain(template) = wording else {
                continue;
            };
            let in_progress = plan.is_some_and(|plan| plan.in_progress.contains(locale));
            if in_progress || LocalePlan::is_pseudo(*locale) {
                continue;
            }
            // None of them has a field to fill in.
            let text: String = template
                .pieces
                .iter()
                .filter_map(|piece| match piece {
                    Piece::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            let said = (key.to_string(), text);
            match out.iter_mut().find(|(held, _)| held == locale) {
                Some((_, held)) => held.push(said),
                None => out.push((*locale, vec![said])),
            }
        }
    }
    let first = plan.map(|plan| plan.default);
    out.sort_by_key(|(locale, _)| (Some(*locale) != first, *locale));
    let tag = |locale: u32| {
        jadpo_std::LOCALES
            .get(locale as usize)
            .map_or("en", |(_, tag)| *tag)
    };
    out.into_iter()
        .map(|(locale, words)| (tag(locale).to_string(), words))
        .collect()
}

/// The page the app opens on: the front page, or the first its header leads
/// to, or the first whose address is whole.
fn start(table: &RouteTable) -> Option<String> {
    let own = table.apps.iter().find(|apps| apps.platform == "android");
    let (pages, site) = match own {
        Some(own) => (&own.pages, &own.site),
        None => (&table.pages, &table.site),
    };
    let all: Vec<String> = pages.iter().filter_map(whole).collect();
    if let Some(front) = all.iter().find(|path| *path == "/") {
        return Some(front.clone());
    }
    let header = site.iter().flat_map(|site| &site.header);
    let mut led = header
        .filter(|link| link.press.is_none() && link.signed_in != Some(false))
        .map(|link| &link.to);
    led.find(|to| all.contains(to))
        .or_else(|| all.first())
        .cloned()
}

/// The address of `page`, unless it has a blank to fill in.
fn whole(page: &PagePlan) -> Option<String> {
    let parts = page.segments.iter().map(|segment| match segment {
        PageSegment::Fixed(text) => Some(text.as_str()),
        PageSegment::Param(_) => None,
    });
    Some(format!("/{}", parts.collect::<Option<Vec<_>>>()?.join("/")))
}
