//! What `jadpo pages android` makes an app of (area 22, "An app for
//! Android"; chunk PG24): what the phone calls it, its colours and icon, what
//! it says around the pages, and the page it opens on. It is read when that
//! runs and is in no plan, so a server carries none of it.

use jadpo_check::theme::theme;
use jadpo_db::{Db, Project};
use jadpo_std::LocalePlan;
use jadpo_std::http::RouteTable;
use jadpo_std::jadpo_text::{Feature, MESSAGES};
use jadpo_std::pages::{AppLinks, PageForm, PagePlan, PageSegment, SIGN_IN};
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
    /// The links to the site that open in it, for one that says what it is
    /// signed with.
    pub links: Option<AppLinks>,
    /// Whether someone signs in to it with a provider, whose page opens in
    /// the phone's browser and leads back.
    pub with_provider: bool,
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
        links: table.android.clone(),
        with_provider: {
            let apps = table.apps.iter().filter(|apps| apps.platform == "android");
            let pages = apps.map(|apps| &apps.sign_in).chain([&table.sign_in]);
            pages.flatten().any(|page| page.android.is_some())
        },
    })
}

/// The app that links to the pages of `table` open in: the one for Android,
/// once it says what it is signed with. Somewhere the web has a page and the
/// app doesn't is told apart, and so is signing in, which is each one's own.
pub(crate) fn links(db: &dyn Db, project: Project, table: &RouteTable) -> Option<AppLinks> {
    let app = jadpo_check::phone_apps::phone_apps(db, project)
        .android
        .as_ref()
        .filter(|app| !app.certificates.is_empty())?;
    let addresses = |pages: &[PagePlan], forms: &[PageForm]| -> Vec<Vec<PageSegment>> {
        let fixed = |path: &Vec<String>| path.iter().cloned().map(PageSegment::Fixed).collect();
        let pages = pages.iter().map(|page| page.segments.clone());
        pages
            .chain(forms.iter().map(|form| fixed(&form.path)))
            .collect()
    };
    let web = addresses(&table.pages, &table.forms);
    let own = table.apps.iter().find(|apps| apps.platform == "android");
    let has = own.map_or_else(|| web.clone(), |own| addresses(&own.pages, &own.forms));
    let mut pages: Vec<(Vec<PageSegment>, bool)> = Vec::new();
    let signing_in = table.sign_in.iter().flat_map(|page| {
        let link = page.email.iter().map(|email| email.link.clone());
        link.chain([vec![SIGN_IN.to_string()]])
    });
    let signing_in = signing_in.map(|path| path.into_iter().map(PageSegment::Fixed).collect());
    let all = signing_in
        .map(|path: Vec<PageSegment>| (path, false))
        .chain(has.into_iter().map(|path| (path, true)))
        .chain(web.into_iter().map(|path| (path, false)));
    for (path, has) in all {
        if !pages.iter().any(|(held, _)| alike(held, &path)) {
            pages.push((path, has));
        }
    }
    // The earliest fixed part wins, as it does when a page is asked for.
    let blanks = |path: &[PageSegment]| -> Vec<bool> {
        path.iter()
            .map(|segment| matches!(segment, PageSegment::Param(_)))
            .collect()
    };
    pages.sort_by_key(|(path, _)| blanks(path));
    Some(AppLinks {
        application_id: app.application_id.clone(),
        certificates: app.certificates.clone(),
        passkeys: jadpo_check::phone_apps::takes_passkeys(db, project),
        pages,
    })
}

/// Whether two addresses are the same but for what their placeholders are
/// called.
fn alike(one: &[PageSegment], other: &[PageSegment]) -> bool {
    one.len() == other.len()
        && one.iter().zip(other).all(|pair| match pair {
            (PageSegment::Fixed(one), PageSegment::Fixed(other)) => one == other,
            (PageSegment::Param(_), PageSegment::Param(_)) => true,
            _ => false,
        })
}

/// What the app says in each language it is finished in.
fn words(db: &dyn Db, project: Project) -> Vec<(String, Vec<(String, String)>)> {
    let plan = jadpo_check::locales::locales(db, project).plan.as_ref();
    let mut out: Vec<(u32, Vec<(String, String)>)> = Vec::new();
    for entry in &jadpo_check::translations::jadpo::analysis(db, project).entries {
        let key = entry.key.strip_prefix("jadpo.").unwrap_or_default();
        // What a browser says of the app isn't the app's to say.
        let own = key.starts_with("app_");
        let ours = MESSAGES
            .iter()
            .any(|message| message.feature == Feature::PhoneApp && message.key == key);
        if !(own && ours) {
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
