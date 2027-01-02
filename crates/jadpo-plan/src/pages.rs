//! Each journey's page in the route table (area 22, "Drawing pages"; chunk
//! PG6): its address, the route it reads by number, and its words with the
//! route's fields they write. A page whose route a declared deployable
//! doesn't serve isn't served there either.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use jadpo_check::graph::declaration_key;
use jadpo_check::journeys::components::parts::Part;
use jadpo_check::journeys::platforms::platforms;
use jadpo_check::journeys::{
    AtOnce, Becomes, Board, ButtonModel, DialogPlace, JourneyModel, Layout, LeadsOut, Link,
    Listing, Look, Next, Opens, PageModel, People, Person, Picture, Platform, Pressers, Price,
    Section, Shows, Timeline, Viewer, journeys_on, pages_on, site_on,
};
use jadpo_check::lookups::{Lookup, Name, file_at};
use jadpo_check::routes::Segment;
use jadpo_check::translations::failures::texts;
use jadpo_check::translations::{analyse, words_on};
use jadpo_check::types::{Ty, TypeView};
use jadpo_db::{Db, ItemKind, Project, Symbol, symbols};
use jadpo_graph::TypeRef;
use jadpo_std::http::{
    AppPages, Codec, CodecId, IdentityPlan, MagicLinkStep, PasskeyStep, PrincipalKind,
    ProviderStep, RouteTable, Run,
};
use jadpo_std::pages::{
    AppPicture, Asks, ButtonLook, FormWords, PageAgreed, PageAtOnce, PageBasket, PageBecomes,
    PageBoard, PageButton, PageCard, PageChart, PageChecked, PageChoices, PageCounts, PageDialog,
    PageFact, PageField, PageFind, PageForm, PageFound, PageKept, PageLayout, PageLeave, PageLeft,
    PageLink, PageLinkCount, PageList, PageMaps, PageNeed, PageOpens, PagePerson, PagePhoto,
    PagePhotos, PagePicture, PagePlan, PagePrice, PageRefusal, PageRows, PageSearch, PageSection,
    PageSegment, PageSite, PageSort, PageStage, PageStep, PageTimeline, PageTone, PageWords,
    SITE_ICONS, SignInByEmail, SignInPage, SignInWith, SignInWithPasskey,
};
use jadpo_std::translation::{ParamKind, TranslationEntry, TranslationParam, Wording};
use jadpo_std::{AuthenticationMethod, Builtin, Ending};

use crate::components::Components;
use crate::types::Types;

/// The project's journeys as `platform` has them, by path and place in the
/// file.
fn journeys(db: &dyn Db, project: Project, platform: Platform) -> Vec<(&Symbol, &JourneyModel)> {
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| symbol.kind == ItemKind::Journey && !symbol.test)
        .filter(|symbol| is_placed(symbol))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    found
        .into_iter()
        .filter_map(|symbol| {
            let file = file_at(db, project, Name::new(db, symbol.path.clone()))?;
            let read = journeys_on(db, project, file, platform)
                .iter()
                .find(|read| read.name == symbol.name)?;
            Some((symbol, &**read.model.as_ref()?))
        })
        .collect()
}

/// The project's general pages, the same way.
fn general(db: &dyn Db, project: Project, platform: Platform) -> Vec<(&Symbol, &PageModel)> {
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| symbol.kind == ItemKind::Page && !symbol.test)
        .filter(|symbol| is_placed(symbol))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    found
        .into_iter()
        .filter_map(|symbol| {
            let file = file_at(db, project, Name::new(db, symbol.path.clone()))?;
            let read = pages_on(db, project, file, platform)
                .iter()
                .find(|read| read.name == symbol.name)?;
            Some((symbol, &**read.model.as_ref()?))
        })
        .collect()
}

/// Whether `symbol` is in a folder whose language files can hold its words.
/// One anywhere else is in the wrong folder, which `jadpo check` says and
/// which stops nothing from running, so it is no page.
fn is_placed(symbol: &Symbol) -> bool {
    jadpo_check::translations::scope_of(&symbol.ownership).is_some()
}

/// Everyone a page tells apart: whom it is made for, the others, and those
/// only some of its buttons are for; no one when its words and its buttons
/// are the same for all and `only:` keeps nobody out.
fn told_apart(people: &People) -> Vec<&Person> {
    let mut out: Vec<&Person> = Vec::new();
    if people.made_for.is_some() || !people.only.is_empty() {
        out.extend(people.made_for.iter().chain(&people.others));
    }
    for pressers in people.pressers.iter().filter(|held| !held.everyone) {
        for person in &pressers.people {
            if !out.iter().any(|held| held.who == person.who) {
                out.push(person);
            }
        }
    }
    out
}

/// How each journey's page tells its readers apart, by the journey's name,
/// planned with the reads so their types are numbered with the rest.
pub(crate) fn people(
    db: &dyn Db,
    project: Project,
    types: &mut Types,
    json: &RefCell<Vec<TypeRef>>,
) -> BTreeMap<String, Vec<PagePerson>> {
    let mut out = BTreeMap::new();
    // Who may open it is the same on every platform.
    for platform in platforms(db, project) {
        for (symbol, model) in journeys(db, project, *platform) {
            if out.contains_key(&symbol.name) {
                continue;
            }
            let people = told_apart(&model.people);
            let plans =
                crate::queries::page_people(db, project, types, json, &model.entity, &people);
            out.extend(plans.map(|plans| (symbol.name.clone(), plans)));
        }
    }
    out
}

/// What an app's pages are planned from, whichever platform has them.
pub(crate) struct Pages<'a> {
    pub(crate) db: &'a dyn Db,
    pub(crate) project: Project,
    /// What [`people`] gives.
    pub(crate) people: &'a BTreeMap<String, Vec<PagePerson>>,
    pub(crate) components: &'a Components<'a>,
    /// The number of the setting of this name.
    pub(crate) setting: &'a dyn Fn(&str) -> Option<u32>,
    pub(crate) identity: Option<&'a IdentityPlan>,
    pub(crate) pruned: bool,
}

impl Pages<'_> {
    /// Gives `table` its pages, and all that is drawn or told with them.
    pub(crate) fn plan(&self, table: &mut RouteTable) {
        let (db, project) = (self.db, self.project);
        table.pictures = pictures(db, project);
        // The web's are the table's own, and another platform's are there
        // when they differ from them.
        for platform in platforms(db, project) {
            let own = self.on(table, *platform);
            if *platform == Platform::Web {
                *table = table.on(&own);
            } else if own != table.pages_of(platform.name()) {
                table.apps.push(own);
            }
        }
        table.form_words = form_words(db, project, table);
        if !has_any(table) {
            table.pictures.clear();
            return;
        }
        table.android = crate::phone_app::links(db, project, table);
        table.maps = maps(db, project, table);
        table.keeps = keeps(db, project, table);
        table.files = files(db, project);
        table.enums = enums(db, project, table);
        let theme = jadpo_check::theme::theme(db, project);
        table.look = theme.look;
        table.theme = crate::theme::look(
            theme,
            jadpo_check::app_css::app_css(db, project).text.as_deref(),
            &icons(db, project),
            &jadpo_check::journeys::components::moves(db, project),
        );
    }

    /// The pages as `platform` has them.
    fn on(&self, table: &RouteTable, platform: Platform) -> AppPages {
        let (db, project) = (self.db, self.project);
        let (pages, forms) = pages(self, table, platform);
        let app = jadpo_check::phone_apps::phone_apps(db, project)
            .android
            .as_ref()
            .map(|app| app.application_id.clone());
        let sign_in = sign_in(table, self.identity, &pages, &forms, app.as_deref());
        let refusals = refusals(
            db,
            project,
            platform,
            &pages,
            &forms,
            sign_in.as_ref(),
            table,
        );
        let around =
            [Part::Header, Part::Footer].map(|part| self.components.part(platform, part, ""));
        let any = !(pages.is_empty() && forms.is_empty());
        AppPages {
            platform: platform.name().to_string(),
            site: any
                .then(|| site(db, project, platform, table, around))
                .flatten(),
            script: any
                .then(|| crate::page_script::script(db, project, platform, &pages))
                .flatten(),
            pages,
            refusals,
            forms,
            sign_in,
        }
    }
}

/// Whether `table` has a page on any platform.
fn has_any(table: &RouteTable) -> bool {
    let apps = table.apps.iter();
    !(table.pages.is_empty() && table.forms.is_empty())
        || apps
            .into_iter()
            .any(|app| !(app.pages.is_empty() && app.forms.is_empty()))
}

/// Every page whose route is in `table`: every one the project has, unless
/// `pruned` for a deployable that serves less.
fn pages(of: &Pages<'_>, table: &RouteTable, platform: Platform) -> (Vec<PagePlan>, Vec<PageForm>) {
    let &Pages {
        db,
        project,
        people,
        components,
        setting,
        pruned,
        ..
    } = of;
    let mut pages = Vec::new();
    let mut forms = Vec::new();
    for (symbol, model) in journeys(db, project, platform) {
        let page = (|| {
            let load = table
                .routes
                .iter()
                .position(|route| route.label() == model.load)?;
            let scope = jadpo_check::translations::scope_of(&symbol.ownership)?;
            let (api, record) = read_from(db, project, model)?;
            Some(Page {
                db,
                project,
                platform,
                load: Some(u32::try_from(load).ok()?),
                api,
                record,
                table,
                setting,
                words: words_on(db, project, Name::new(db, scope), platform),
                components,
            })
        })()
        .and_then(|page| {
            Some((
                page.plan(model, people.get(&symbol.name)?.clone())?,
                page.form(model),
            ))
        });
        // A checked project's journey always reads, and its words are there.
        debug_assert!(page.is_some() || pruned, "no page for `{}`", symbol.name);
        if let Some((page, form)) = page {
            pages.push(page);
            forms.extend(form);
        }
    }
    for (symbol, model) in general(db, project, platform) {
        let page = (|| {
            let scope = jadpo_check::translations::scope_of(&symbol.ownership)?;
            let groups = jadpo_check::routes::groups(db, project);
            let (load, api) = match &model.load {
                Some(load) => {
                    let mut routes = groups.routes();
                    let (group, _) = routes.find(|(_, route)| route.label() == *load)?;
                    (Some(number(table, load)?), group.api.clone())
                }
                // One that serves a part of the app has it with the others.
                None if pruned && table.routes.is_empty() => return None,
                None => (None, String::new()),
            };
            Page {
                db,
                project,
                platform,
                load,
                api,
                record: 0,
                table,
                setting,
                words: words_on(db, project, Name::new(db, scope), platform),
                components,
            }
            .general(model)
        })();
        debug_assert!(page.is_some() || pruned, "no page for `{}`", symbol.name);
        pages.extend(page);
    }
    (pages, forms)
}

/// The app's own picture at `path`, as it is served.
fn served(db: &dyn Db, project: Project, path: &str) -> Option<AppPicture> {
    let bytes = jadpo_check::journeys::picture(db, project, path)?;
    let drawing = jadpo_check::journeys::drawing(&bytes)?;
    Some(AppPicture {
        path: jadpo_check::journeys::served_picture(path, &bytes)?,
        media: drawing.media.to_string(),
        width: drawing.width,
        height: drawing.height,
        bytes,
    })
}

/// The app's icon, in a folder of its own, by which its pages know it.
pub(crate) fn site_icon(db: &dyn Db, project: Project) -> Option<AppPicture> {
    let icon = served(db, project, jadpo_db::SITE_ICON)?;
    let path = icon.path.replace("/_jadpo/icon-", SITE_ICONS);
    Some(AppPicture { path, ..icon })
}

/// Every picture of its own the app's pages show, each once.
fn pictures(db: &dyn Db, project: Project) -> Vec<AppPicture> {
    let mut out: Vec<AppPicture> = Vec::new();
    let everywhere = platforms(db, project);
    let pages = everywhere
        .iter()
        .flat_map(|platform| general(db, project, *platform));
    for (_, model) in pages {
        let sections = match &model.shows {
            Shows::Words { sections } => sections.as_slice(),
            _ => &[],
        };
        let shown = sections
            .iter()
            .filter_map(|section| section.picture.as_ref());
        for picture in model.picture.iter().chain(shown) {
            for path in std::iter::once(&picture.file).chain(&picture.phone) {
                let held = served(db, project, path);
                out.extend(held.filter(|held| !out.iter().any(|own| own.path == held.path)));
            }
        }
    }
    let components = jadpo_check::journeys::components::reads(db, project);
    let site = everywhere
        .iter()
        .flat_map(|platform| site_on(db, project, *platform));
    for path in components
        .flat_map(|read| &read.pictures)
        .chain(site.flat_map(|site| &site.pictures))
    {
        let held = served(db, project, path);
        out.extend(held.filter(|held| !out.iter().any(|own| own.path == held.path)));
    }
    out.extend(site_icon(db, project));
    out
}

/// The icons of the links on every page: what each is known by in the
/// page's HTML, and where it is served.
fn icons(db: &dyn Db, project: Project) -> Vec<(String, String)> {
    let sites = platforms(db, project)
        .iter()
        .flat_map(|platform| site_on(db, project, *platform));
    let mut out: Vec<(String, String)> = Vec::new();
    for link in sites.flat_map(|site| site.links()) {
        let served = link.icon.as_ref().and_then(|path| {
            let served = served(db, project, path)?.path;
            Some((icon_name(&served)?, served))
        });
        out.extend(served.filter(|held| !out.contains(held)));
    }
    out
}

/// `basket-1f0c9a2e`, of the icon served at `path`.
fn icon_name(path: &str) -> Option<String> {
    let (name, _) = path.strip_prefix("/_jadpo/")?.rsplit_once('.')?;
    Some(name.to_string())
}

/// The number of the route `label` names.
fn number(table: &RouteTable, label: &str) -> Option<u32> {
    let at = table
        .routes
        .iter()
        .position(|route| route.label() == label)?;
    u32::try_from(at).ok()
}

/// The words for each enum a route returns, which a page may write.
fn enums(db: &dyn Db, project: Project, table: &RouteTable) -> Vec<(String, TranslationEntry)> {
    let mut out: Vec<(String, TranslationEntry)> = table
        .codecs
        .iter()
        .filter_map(|codec| {
            let Codec::Enum { ty, .. } = codec else {
                return None;
            };
            let words = jadpo_check::translations::enum_words(db, project, ty)?;
            Some((ty.clone(), words.clone()))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// Where the app says its pages' maps come from, once any has one.
fn maps(db: &dyn Db, project: Project, table: &RouteTable) -> Option<PageMaps> {
    let apps = table.apps.iter().flat_map(|app| &app.pages);
    if !table.pages.iter().chain(apps).any(PagePlan::has_map) {
        return None;
    }
    let named = jadpo_check::maps::maps(db, project).service.as_ref()?;
    let scope = jadpo_check::translations::SHARED.to_string();
    let words = &analyse(db, project, Name::new(db, scope)).pages;
    // A checked project has the words of each.
    let credit = named.credit.iter().filter_map(|(name, address)| {
        let key = jadpo_check::maps::credit_key(name);
        let entry = words.iter().find(|entry| entry.key == key)?;
        Some((entry.clone(), address.clone()))
    });
    Some(PageMaps {
        light: named.light.clone(),
        dark: named.dark.clone(),
        sites: named.sites.clone(),
        credit: credit.collect(),
    })
}

/// What every page has at its top and its foot, when the app says.
fn site(
    db: &dyn Db,
    project: Project,
    platform: Platform,
    table: &RouteTable,
    [header_drawn, footer_drawn]: [Option<PageCard>; 2],
) -> Option<PageSite> {
    let site = site_on(db, project, platform).as_ref()?;
    let scope = jadpo_check::translations::SHARED.to_string();
    let words = words_on(db, project, Name::new(db, scope), platform);
    let word = |key: String| words.iter().find(|entry| entry.key == key).cloned();
    // A link whose route this deployable doesn't serve says no number.
    let counted = |place: &str, link: &Link| {
        let count = link.count.as_ref()?;
        let route = number(table, &count.from)?;
        Some(PageLinkCount {
            route,
            output: table.routes.get(route as usize)?.output?,
            shows: count.shows.clone(),
            words: word(format!("site.{place}.{}.count", link.name))?,
        })
    };
    let links = |place: &str, links: &[Link]| {
        links
            .iter()
            // Nor is a button there when its route isn't.
            .filter(|link| match &link.on_press {
                Some(route) => number(table, route).is_some(),
                None => true,
            })
            .map(|link| {
                Some(PageLink {
                    words: word(format!("site.{place}.{}", link.name))?,
                    to: match &link.away {
                        Some(away) => away.clone(),
                        None => jadpo_check::routes::path_text(&link.segments),
                    },
                    opens: link.opens.as_ref().map(opened),
                    primary: None,
                    count: counted(place, link),
                    press: link
                        .on_press
                        .as_ref()
                        .and_then(|route| number(table, route)),
                    signed_in: link.shown_to.map(|who| who == Viewer::SignedIn),
                    icon: match &link.icon {
                        Some(path) => Some(icon_name(&served(db, project, path)?.path)?),
                        None => None,
                    },
                    group: link.name.split_once(".links.").and_then(|(group, _)| {
                        let at = site.groups.iter().position(|held| held == group)?;
                        u32::try_from(at).ok()
                    }),
                })
            })
            .collect::<Option<Vec<_>>>()
    };
    let asks = site.links().any(|link| link.shown_to.is_some());
    let session = asks.then(|| {
        table.routes.iter().position(|route| {
            table
                .apis
                .get(route.api as usize)
                .is_some_and(|api| api.methods.contains(&AuthenticationMethod::BrowserSession))
        })
    });
    let search = site.search.as_ref().and_then(|(address, _)| {
        Some(PageSearch {
            to: jadpo_check::routes::path_text(address),
            answer: jadpo_check::journeys::searched_on(db, project, address, platform)?,
            words: word("site.search".to_string())?,
        })
    });
    Some(PageSite {
        origin: site.origin.clone(),
        name: word("site".to_string())?,
        notice: word("site.notice".to_string()),
        header_drawn,
        footer_drawn,
        header: links("header", &site.header)?,
        sidebar: links("sidebar", &site.sidebar)?,
        footer: links("footer", &site.footer)?,
        notices: links("notices", &site.notices)?,
        groups: site
            .groups
            .iter()
            .map(|group| word(format!("site.footer.{group}")))
            .collect::<Option<Vec<_>>>()?,
        breadcrumbs: site.breadcrumbs,
        search,
        languages: languages(db, project),
        own: own_words(db, project, |key| {
            matches!(
                key,
                "jadpo.page_menu"
                    | "jadpo.page_skip"
                    | "jadpo.page_language"
                    | "jadpo.page_breadcrumbs"
                    | "jadpo.page_home"
                    | "jadpo.page_notices_stop"
            )
        }),
        session: session.flatten().and_then(|at| u32::try_from(at).ok()),
        locales: jadpo_check::locales::locales(db, project).plan.clone()?,
    })
}

/// Each language a reader can pick, with what it calls itself: `Português`,
/// or `Português (Brasil)` beside another of the same language. None when
/// there is nothing to pick.
fn languages(db: &dyn Db, project: Project) -> Vec<(u32, String)> {
    let locales = jadpo_check::translations::jadpo::languages(db, project);
    if locales.len() < 2 {
        return Vec::new();
    }
    let names = |locale: &u32| jadpo_std::LANGUAGE_NAMES.get(*locale as usize);
    let own: Vec<(u32, &(&str, &str))> = locales
        .iter()
        .filter_map(|locale| Some((*locale, names(locale)?)))
        .collect();
    let alone = |name: &str| own.iter().filter(|(_, held)| held.0 == name).count() == 1;
    own.iter()
        .map(|(locale, (short, full))| {
            let name = if alone(short) { short } else { full };
            (*locale, (*name).to_string())
        })
        .collect()
}

/// The stores the app's records keep files in, in name order.
fn files(db: &dyn Db, project: Project) -> Vec<String> {
    let model = jadpo_check::data::data_model(db, project);
    let fields = model.entities.iter().flat_map(|entity| &entity.fields);
    let mut out: Vec<String> = fields
        .filter_map(|field| Some(field.file.as_ref()?.store.clone()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// What each browser holds for the pages `table` serves (area 22, "Kept
/// between visits").
fn keeps(db: &dyn Db, project: Project, table: &RouteTable) -> Vec<PageKept> {
    let code = |name: &String| {
        jadpo_check::lookups::failure_info(db, project, Name::new(db, name.clone()))
            .as_ref()
            .map_or_else(|| jadpo_db::to_snake(name), |info| info.code.clone())
    };
    jadpo_check::journeys::kept_records(db, project)
        .items
        .iter()
        .filter_map(|kept| {
            Some(PageKept {
                name: kept.name.clone(),
                made_by: number(table, &kept.made_by)?,
                seconds: kept.seconds,
                renewed_on: kept.renewed_on.iter().map(code).collect(),
            })
        })
        .collect()
}

/// The page that signs people in, when one of `pages` or `forms` may ask
/// for it and `table` has a way that needs no script.
fn sign_in(
    table: &RouteTable,
    identity: Option<&IdentityPlan>,
    pages: &[PagePlan],
    forms: &[PageForm],
    app: Option<&str>,
) -> Option<SignInPage> {
    let needs = |number: u32| {
        table
            .routes
            .get(number as usize)
            .is_some_and(|route| route.authentication.needs_caller())
    };
    if !pages.iter().filter_map(|page| page.load).any(needs)
        && !forms.iter().any(|form| needs(form.submit))
    {
        return None;
    }
    let identity = identity?;
    let runs = |wanted: &Run| {
        let at = table.routes.iter().position(|route| route.run == *wanted)?;
        u32::try_from(at).ok()
    };
    let email = identity.magic_links.as_ref().and_then(|links| {
        Some(SignInByEmail {
            ask: runs(&Run::MagicLink(MagicLinkStep::Request))?,
            confirm: runs(&Run::MagicLink(MagicLinkStep::Confirm))?,
            redeem: runs(&Run::MagicLink(MagicLinkStep::Redeem)),
            link: links
                .link
                .split('/')
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect(),
        })
    });
    let named = identity.providers.iter().flat_map(|plan| &plan.providers);
    let providers: Vec<SignInWith> = (0u32..)
        .zip(named)
        .filter_map(|(at, provider)| {
            Some(SignInWith {
                name: company(&provider.name),
                start: runs(&Run::Provider(at, ProviderStep::Start))?,
                callback: runs(&Run::Provider(at, ProviderStep::Callback))?,
            })
        })
        .collect();
    let first = email
        .as_ref()
        .map(|email| email.ask)
        .or_else(|| providers.first().map(|with| with.start))?;
    Some(SignInPage {
        api: table
            .apis
            .get(table.routes.get(first as usize)?.api as usize)?
            .name
            .clone(),
        email,
        android: app
            .filter(|_| identity.api_tokens && !providers.is_empty())
            .map(str::to_string),
        passkey: identity
            .passkeys
            .as_ref()
            .filter(|passkeys| !passkeys.app_certificates.is_empty())
            .and_then(|_| {
                Some(SignInWithPasskey {
                    options: runs(&Run::Passkey(PasskeyStep::SignInOptions))?,
                    answer: runs(&Run::Passkey(PasskeyStep::SignIn))?,
                })
            }),
        providers,
    })
}

/// A provider's connection, `google`, as people know the company.
fn company(connection: &str) -> String {
    match connection {
        "github" => "GitHub".to_string(),
        "gitlab" => "GitLab".to_string(),
        "linkedin" => "LinkedIn".to_string(),
        other => {
            let words = other.replace('_', " ");
            let mut letters = words.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        }
    }
}

/// What each failure says on a page, for the APIs `pages` read from.
fn refusals(
    db: &dyn Db,
    project: Project,
    platform: Platform,
    pages: &[PagePlan],
    forms: &[PageForm],
    sign_in: Option<&SignInPage>,
    table: &RouteTable,
) -> Vec<PageRefusal> {
    if pages.is_empty() {
        return Vec::new();
    }
    let lookup = Lookup::new(db, project);
    // Those of the buttons on every page.
    let site = site_on(db, project, platform).as_ref();
    let pressed: Vec<&str> = site
        .iter()
        .flat_map(|site| site.links())
        .filter_map(|link| {
            let route = number(table, link.on_press.as_ref()?)?;
            let route = table.routes.get(route as usize)?;
            Some(table.apis.get(route.api as usize)?.name.as_str())
        })
        .collect();
    let mut all = texts(db, project);
    if let Some(sign_in) = sign_in {
        let held = all.entry(sign_in.api.clone()).or_default();
        for text in jadpo_check::translations::jadpo::sign_in_texts(db, project) {
            if !held.iter().any(|seen| seen.code == text.code) {
                held.push(text);
            }
        }
    }
    all.into_iter()
        .filter(|(api, _)| {
            pages.iter().any(|page| page.api == *api)
                || forms.iter().any(|form| form.api == *api)
                || sign_in.is_some_and(|sign_in| sign_in.api == *api)
                || pressed.contains(&api.as_str())
        })
        .flat_map(|(api, texts)| texts.into_iter().map(move |text| (api.clone(), text)))
        .map(|(api, text)| {
            let fields: BTreeSet<&str> = text
                .wordings
                .iter()
                .flat_map(|(_, template)| template.fields())
                .collect();
            PageRefusal {
                api,
                failure: text
                    .name
                    .and_then(|name| declaration_key(&lookup, &name))
                    .map(|key| key.as_str().to_string()),
                words: TranslationEntry {
                    key: text.code.clone(),
                    params: fields
                        .into_iter()
                        .map(|name| TranslationParam {
                            name: name.to_string(),
                            kind: ParamKind::Text,
                        })
                        .collect(),
                    wordings: text
                        .wordings
                        .iter()
                        .map(|(locale, template)| (*locale, Wording::Plain(template.clone())))
                        .collect(),
                },
                code: text.code,
            }
        })
        .collect()
}

/// The API and the place, among its route's placeholders, of the one that is the
/// record's `id`: the first when none is, for a page that tells nobody
/// apart.
fn read_from(db: &dyn Db, project: Project, model: &JourneyModel) -> Option<(String, u32)> {
    let groups = jadpo_check::routes::groups(db, project);
    let (group, route) = groups
        .routes()
        .find(|(_, route)| route.label() == model.load)?;
    let at = route
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Param { ty, .. } => Some(ty),
            Segment::Fixed(_) => None,
        })
        .position(|ty| {
            matches!(ty, Ty::Field(entity, path)
                if *entity == model.entity && matches!(path.as_slice(), [id] if id == "id"))
        });
    let at = match at {
        Some(at) => u32::try_from(at).ok()?,
        None if told_apart(&model.people).is_empty() => 0,
        None => return None,
    };
    Some((group.api.clone(), at))
}

fn opened(opens: &Opens) -> PageOpens {
    PageOpens {
        segments: address(&opens.segments),
        from: opens.from.clone(),
        chosen: opens.chosen.clone(),
    }
}

fn address(segments: &[Segment]) -> Vec<PageSegment> {
    segments
        .iter()
        .map(|segment| match segment {
            Segment::Fixed(text) => PageSegment::Fixed(text.clone()),
            Segment::Param { name, .. } => PageSegment::Param(name.clone()),
        })
        .collect()
}

/// What Jadpo itself says on a page, when any of `table` asks for something
/// or leaves for another site.
fn form_words(db: &dyn Db, project: Project, table: &RouteTable) -> Option<FormWords> {
    let drawn = has_any(table);
    let asks = table.sign_in.is_some()
        || table.apps.iter().any(|app| app.sign_in.is_some())
        || (drawn
            && (jadpo_check::journeys::any_asks(db, project)
                || jadpo_check::journeys::any_leaves(db, project)
                || jadpo_check::journeys::models(db, project).any(|page| page.slides())
                || jadpo_check::journeys::any_map(db, project)
                || [LeadsOut::File, LeadsOut::Map]
                    .into_iter()
                    .any(|what| jadpo_check::journeys::any_leads_out(db, project, what))));
    asks.then(|| own_words(db, project, |key| key.starts_with("jadpo.page_")))
}

/// Jadpo's own messages whose keys are `wanted`, and what they may name.
fn own_words(db: &dyn Db, project: Project, wanted: impl Fn(&str) -> bool) -> FormWords {
    FormWords {
        app_name: jadpo_check::emails::settings(db, project)
            .display_name
            .clone()
            .unwrap_or_default(),
        entries: jadpo_check::translations::jadpo::analysis(db, project)
            .entries
            .iter()
            .filter(|entry| wanted(&entry.key))
            .cloned()
            .collect(),
    }
}

struct Page<'a> {
    db: &'a dyn Db,
    project: Project,
    platform: Platform,
    /// `None` on a page of words alone.
    load: Option<u32>,
    api: String,
    record: u32,
    table: &'a RouteTable,
    /// The number of the setting of this name.
    setting: &'a dyn Fn(&str) -> Option<u32>,
    words: &'a [TranslationEntry],
    components: &'a Components<'a>,
}

impl Page<'_> {
    fn entry(&self, key: &str) -> Option<TranslationEntry> {
        self.words.iter().find(|entry| entry.key == key).cloned()
    }

    /// The number of the route `label` names.
    fn route(&self, label: &str) -> Option<u32> {
        number(self.table, label)
    }

    /// The answers `fields` ask for the input of route `label`, worded
    /// under `above`; `None` when one can't be drawn yet.
    fn fields(
        &self,
        label: &str,
        above: &str,
        fields: &[jadpo_check::journeys::FieldModel],
    ) -> Option<Vec<PageField>> {
        if fields.is_empty() {
            return Some(Vec::new());
        }
        let groups = jadpo_check::routes::groups(self.db, self.project);
        let (_, route) = groups.routes().find(|(_, route)| route.label() == label)?;
        let name = route.input.as_deref()?;
        let input = self
            .table
            .routes
            .get(self.route(label)? as usize)?
            .input
            .as_ref()?;
        let lookup = Lookup::new(self.db, self.project);
        let declared = lookup.fields(name)?;
        let Codec::Object { fields: codecs, .. } = self.table.codecs.get(input.codec.0 as usize)?
        else {
            return None;
        };
        fields
            .iter()
            .map(|field| {
                let at = declared.iter().position(|held| held.name == field.name)?;
                let codec = *codecs.get(at)?;
                let key = format!("{above}.fields.{}", field.name);
                let ty = jadpo_check::journeys::asked_type(&lookup, name, &field.name)?;
                Some(PageField {
                    name: field.name.clone(),
                    codec,
                    label: self.entry(&key)?,
                    hint: self.entry(&format!("{key}.hint")),
                    starts_as: field.starts_as.clone(),
                    default: field.default.clone(),
                    limits: field.limits,
                    most: field.most,
                    shown_as: field.shown_as,
                    open: field.open,
                    digits: field.digits,
                    low: field.up_to.is_some(),
                    from: field.from.clone(),
                    asks: match &field.choices {
                        _ if field.file.is_some() => self.sent_to(field.file.as_ref()?)?,
                        choices if field.many => {
                            self.several(&lookup, &key, codec, &ty, field, choices.as_ref())?
                        }
                        Some(choices) => {
                            Asks::Record(Box::new(self.choices(&lookup, &key, &ty, choices)?))
                        }
                        None => self.asks(codec, &ty)?,
                    },
                })
            })
            .collect()
    }

    /// Where a file goes that an answer is.
    fn sent_to(&self, file: &jadpo_check::journeys::FileModel) -> Option<Asks> {
        let model = jadpo_check::data::data_model(self.db, self.project);
        let entity = model.entity(&file.entity)?;
        let mut fields = entity.fields.iter();
        let held = fields.find(|held| held.name == file.field)?.file.as_ref()?;
        Some(Asks::File(jadpo_std::pages::PageFile {
            route: self.route(&file.from)?,
            store: held.store.clone(),
            field: format!("{}.{}", entity.name, file.field),
            max_size: held.max_size,
            types: held.types.clone(),
        }))
    }

    /// How an answer that is several is given, `ty` being the list's.
    fn several(
        &self,
        lookup: &Lookup<'_>,
        key: &str,
        codec: CodecId,
        ty: &Ty,
        field: &jadpo_check::journeys::FieldModel,
        choices: Option<&jadpo_check::journeys::Choices>,
    ) -> Option<Asks> {
        let (Ty::List(item) | Ty::Set(item)) = ty else {
            return None;
        };
        let mut codec = codec;
        let row = loop {
            match self.table.codecs.get(codec.0 as usize)? {
                Codec::Nullable(inner) => codec = *inner,
                Codec::List { item, .. } | Codec::Set { item, .. } => break *item,
                _ => return None,
            }
        };
        let Some(choices) = choices else {
            return Some(Asks::Several(Box::new(self.asks(row, item)?)));
        };
        let Some(rows) = &field.rows else {
            let choices = self.choices(lookup, key, item, choices)?;
            return Some(Asks::Several(Box::new(Asks::Record(Box::new(choices)))));
        };
        let Ty::Named(named) = item.as_ref() else {
            return None;
        };
        let fields = lookup.fields(named)?;
        let id = fields.iter().find(|held| held.name == rows.id)?;
        let at = fields.iter().position(|held| held.name == rows.count)?;
        let Codec::Object { fields: codecs, .. } = self.table.codecs.get(row.0 as usize)? else {
            return None;
        };
        let Asks::Whole { number } = self.asks(*codecs.get(at)?, &fields.get(at)?.declared)? else {
            return None;
        };
        let word = |name: &str| self.entry(&format!("{key}.{name}"));
        Some(Asks::Basket(Box::new(PageBasket {
            choices: self.choices(lookup, key, &id.declared, choices)?,
            id: rows.id.clone(),
            count: rows.count.clone(),
            number,
            add: word("add")?,
            counted: word("count")?,
            remove: word("remove")?,
            total: word("total"),
            short: word("left.short"),
        })))
    }

    /// How an answer of this type is given; `None` for one that isn't drawn
    /// yet.
    fn asks(&self, codec: CodecId, ty: &Ty) -> Option<Asks> {
        Some(match self.table.codecs.get(codec.0 as usize)? {
            Codec::Nullable(inner) => return self.asks(*inner, ty),
            Codec::Scalar {
                builtin,
                int_as_number,
                ..
            } => match builtin {
                Builtin::Text | Builtin::SearchText => Asks::Text,
                Builtin::Email => Asks::Email,
                Builtin::Url => Asks::Url,
                Builtin::CalendarDate => Asks::Date,
                Builtin::Bool => Asks::Flag,
                Builtin::Decimal => Asks::Decimal,
                Builtin::Int => Asks::Whole {
                    number: *int_as_number,
                },
                _ => return None,
            },
            Codec::Standard { ty } if ty == "LocalTime" => Asks::Time,
            Codec::Standard { ty } if ty == "LocalDateTime" => Asks::Moment,
            Codec::Object { .. } if ty.strip_nullable().to_string() == "DateRange" => Asks::Dates,
            Codec::Enum { variants, .. } => {
                let Ty::Named(name) = ty else { return None };
                Asks::Value {
                    values: variants
                        .iter()
                        .map(|variant| variant.fields.is_none().then(|| variant.name.clone()))
                        .collect::<Option<_>>()?,
                    words: jadpo_check::translations::enum_words(self.db, self.project, name)?
                        .clone(),
                }
            }
            _ => return None,
        })
    }

    fn choices(
        &self,
        lookup: &Lookup<'_>,
        key: &str,
        ty: &Ty,
        choices: &jadpo_check::journeys::Choices,
    ) -> Option<PageChoices> {
        let route = self.route(&choices.from)?;
        let output = self.table.routes.get(route as usize)?.output?;
        let item = match self.table.codecs.get(output.0 as usize)? {
            Codec::List { item, .. } | Codec::Page { item } => *item,
            _ => return None,
        };
        let id = lookup
            .fields(&choices.item)?
            .iter()
            .find(|field| field.declared == *ty)?;
        Some(PageChoices {
            route,
            item,
            given: choices.given.clone(),
            id: id.name.clone(),
            name: choices.name.clone(),
            price: choices.price.clone(),
            left: match &choices.left {
                Some(field) => Some(PageLeft {
                    field: field.clone(),
                    some: self.entry(&format!("{key}.left.some"))?,
                    none: self.entry(&format!("{key}.left.none"))?,
                }),
                None => None,
            },
            photo: self.photo(key, &choices.item, choices.photo.as_ref())?,
            component: match &choices.component {
                Some(used) => Some(Box::new(self.components.used(
                    self.platform,
                    used,
                    &|_| None,
                )?)),
                None => None,
            },
            first: choices.first,
            none: self.entry(&format!("{key}.none"))?,
        })
    }

    /// The code clients are sent for the failure called `name`.
    fn code(&self, name: &str) -> String {
        jadpo_check::lookups::failure_info(
            self.db,
            self.project,
            Name::new(self.db, name.to_string()),
        )
        .as_ref()
        .map_or_else(|| jadpo_db::to_snake(name), |info| info.code.clone())
    }

    /// The journey's form; `None` when it has none, or it asks for
    /// something that isn't drawn yet.
    fn form(&self, model: &JourneyModel) -> Option<PageForm> {
        let form = model.form.as_ref()?;
        let key = format!("{}.form", jadpo_check::translations::page_key(&model.name));
        let groups = jadpo_check::routes::groups(self.db, self.project);
        let (group, _) = groups
            .routes()
            .find(|(_, route)| route.label() == form.on_submit)?;
        Some(PageForm {
            name: model.name.clone(),
            path: jadpo_check::journeys::form_address(&model.segments)
                .iter()
                .filter_map(|segment| match segment {
                    Segment::Fixed(text) => Some(text.clone()),
                    Segment::Param { .. } => None,
                })
                .collect(),
            opens: address(&model.segments),
            from: form.opens.clone(),
            chosen: self.chosen(jadpo_check::journeys::form_address(&model.segments)),
            submit: self.route(&form.on_submit)?,
            api: group.api.clone(),
            steps: form
                .steps
                .iter()
                .map(|step| {
                    let at = format!("{key}.steps.{}", step.name);
                    Some(PageStep {
                        name: step.name.clone(),
                        words: self.words(&at)?,
                        fields: self.fields(&form.on_submit, &at, &step.fields)?,
                    })
                })
                .collect::<Option<_>>()?,
            check: self.entry(&format!("{key}.check"))?,
            send: self.entry(&format!("{key}.check.send"))?,
            refused: form
                .refused
                .iter()
                .map(|(failure, field)| (self.code(failure), field.clone()))
                .collect(),
            agreed: form
                .agreed
                .iter()
                .map(|agreed| {
                    let route = self.route(&agreed.from)?;
                    Some(PageAgreed {
                        name: agreed.name.clone(),
                        route,
                        output: self.table.routes.get(route as usize)?.output?,
                        shows: agreed.shows.clone(),
                        given: agreed.given.clone(),
                        label: self.entry(&format!("{key}.agrees_to.{}", agreed.name))?,
                    })
                })
                .collect::<Option<_>>()?,
            shows: match &form.check {
                Some(check) => {
                    let route = self.route(&check.load)?;
                    let held = self.table.routes.get(route as usize)?.output?;
                    let at = format!("{key}.check");
                    let none = self.entry(&format!("{at}.none"))?;
                    Some(PageChecked {
                        route,
                        given: check.given.clone(),
                        list: self.list(&at, &check.output, &check.rows, held, Some(none), None)?,
                    })
                }
                None => None,
            },
        })
    }

    /// The button `button` at the stage worded under `at`; `None` for one
    /// that asks for something that isn't drawn yet.
    fn button(
        &self,
        at: &str,
        button: &ButtonModel,
        pressers: Option<&Pressers>,
        place: impl Fn(&Person) -> Option<u32>,
    ) -> Option<PageButton> {
        let key = format!("{at}.actions.{}", button.name);
        Some(PageButton {
            name: button.name.clone(),
            route: match &button.on_press {
                Some(route) => Some(self.route(route)?),
                None => None,
            },
            leaves_for: match &button.leaves_for {
                Some(leave) => Some(PageLeave {
                    field: leave.field.clone(),
                    only: (self.setting)(&leave.only)?,
                    setting: leave.only.clone(),
                }),
                None => None,
            },
            fields: match &button.on_press {
                Some(route) => self.fields(route, &key, &button.fields)?,
                None => Vec::new(),
            },
            refused: button
                .refused
                .iter()
                .filter_map(|(failure, field)| Some((self.code(failure), field.clone()?)))
                .collect(),
            look: match button.look {
                Look::Primary => ButtonLook::Primary,
                Look::Secondary => ButtonLook::Secondary,
                Look::Destructive => ButtonLook::Destructive,
            },
            dialog: match button.dialog {
                Some(place) => Some(PageDialog {
                    words: self.words(&format!("{key}.dialog"))?,
                    side: place == DialogPlace::Side,
                }),
                None => None,
            },
            people: pressers
                .filter(|pressers| !pressers.everyone)
                .map(|pressers| pressers.people.iter().filter_map(place).collect()),
            needs: match &button.needs {
                Some((list, field)) => Some(PageNeed {
                    list: list.clone(),
                    field: field.clone(),
                    words: self.entry(&format!("{key}.needs"))?,
                }),
                None => None,
            },
            words: self.entry(&key)?,
            done: self.entry(&format!("{key}.done")),
            from: button.from.clone(),
            above: button.above.clone(),
            at: button.at.clone(),
            goes_to: button.goes_to.as_deref().map(address),
            keep_offline: button.keep_offline,
            at_once: button.at_once.as_ref().map(|held| match held {
                AtOnce::Gone => PageAtOnce::Gone,
                AtOnce::Fields(fields) => PageAtOnce::Fields(
                    fields
                        .iter()
                        .map(|(field, becomes)| {
                            let becomes = match becomes {
                                Becomes::Nothing => PageBecomes::Nothing,
                                Becomes::Bool(yes) => PageBecomes::Bool(*yes),
                                Becomes::Variant(name) => PageBecomes::Variant(name.clone()),
                            };
                            (field.clone(), becomes)
                        })
                        .collect(),
                ),
            }),
        })
    }

    /// What the languages say under `key`; `None` when they say nothing.
    fn words(&self, key: &str) -> Option<PageWords> {
        Some(PageWords {
            title: self.entry(key)?,
            say: self.entry(&format!("{key}.say")),
        })
    }

    fn plan(&self, model: &JourneyModel, people: Vec<PagePerson>) -> Option<PagePlan> {
        let place = |person: &Person| {
            people
                .iter()
                .position(|known| known.written == person.written)
                .and_then(|at| u32::try_from(at).ok())
        };
        let key = jadpo_check::translations::page_key(&model.name);
        let stages = model
            .stages
            .iter()
            .map(|stage| {
                let at = format!("{key}.stages.{}", stage.name);
                let theirs = |name: &str| self.words(&format!("{at}.seen_by.{name}"));
                let (turn, rest, others) = model.people.seen_by(&stage.next);
                Some(PageStage {
                    name: stage.name.clone(),
                    words: self.words(&at)?,
                    turn: turn
                        .iter()
                        .map(|person| Some((place(person)?, theirs(&person.name)?)))
                        .collect::<Option<_>>()?,
                    // Words of their own are theirs to have or not: without
                    // them they read what everyone else does.
                    seen_by: rest
                        .iter()
                        .filter_map(|person| Some((place(person)?, theirs(&person.name)?)))
                        .collect(),
                    others: match others {
                        true => Some(theirs("others")?),
                        false => None,
                    },
                    buttons: stage
                        .buttons
                        .iter()
                        .filter_map(|button| {
                            let mut held = model.people.pressers.iter();
                            let pressers = match &button.on_press {
                                Some(route) => Some(held.find(|held| held.route == *route)?),
                                None => None,
                            };
                            self.button(&at, button, pressers, place)
                        })
                        .collect(),
                    map: stage.map.clone(),
                })
            })
            .collect::<Option<Vec<PageStage>>>()?;
        let made_for = match &model.people.made_for {
            Some(person) => Some(place(person)?),
            None => None,
        };
        let only = model
            .people
            .only
            .iter()
            .map(place)
            .collect::<Option<Vec<u32>>>()?;
        Some(PagePlan {
            name: model.name.clone(),
            segments: address(&model.segments),
            load: self.load,
            refresh_on: model.refresh_on.as_deref().map(address),
            chosen: self.chosen(&model.segments),
            stage: Some(model.field.clone()),
            stages,
            description: None,
            sections: Vec::new(),
            layout: None,
            picture: None,
            people,
            api: self.api.clone(),
            record: self.record,
            made_for,
            only,
            facts: self.facts(&key, &model.output, &model.facts)?,
            timeline: self.timeline(&key, model.timeline.as_ref())?,
            chart: None,
            photo: self.photo(&key, &model.output, model.photo.as_ref())?,
            price: None,
            map: model.map.clone(),
            list: match &model.rows {
                Some(rows) => {
                    let held = self.table.routes.get(self.load? as usize)?.output?;
                    let none = self.entry(&format!("{key}.none"))?;
                    Some(self.list(&key, &model.output, rows, held, Some(none), None)?)
                }
                None => None,
            },
            board: None,
            found: None,
            sort: None,
            nothing: None,
            component: match &model.component {
                Some(used) => Some(
                    self.components
                        .used(self.platform, used, &|label| self.route(label))?,
                ),
                None => None,
            },
            find: None,
            links: self.links(&key, &model.links)?,
        })
    }

    /// The picture `output` has in the field `named`, when there is one,
    /// worded under `key`; `None` when it has no words.
    #[allow(clippy::option_option)]
    fn photo(&self, key: &str, output: &str, named: Option<&String>) -> Option<Option<PagePhoto>> {
        let Some(field) = named else {
            return Some(None);
        };
        Some(Some(PagePhoto {
            field: field.clone(),
            words: self.entry(&format!("{key}.photo"))?,
            follows: None,
            more: None,
            person: self.is_user(output),
        }))
    }

    /// Whether each `output` is of someone who can sign in: its `id` is
    /// theirs.
    fn is_user(&self, output: &str) -> bool {
        let lookup = Lookup::new(self.db, self.project);
        let fields = lookup.fields(output).unwrap_or_default();
        let Some(Ty::Field(entity, named)) = fields
            .iter()
            .find(|field| field.name == "id")
            .map(|field| &field.declared)
        else {
            return false;
        };
        let callers = &jadpo_check::identity::identity(self.db, self.project).variants;
        *named == ["id"]
            && callers
                .iter()
                .any(|caller| caller.kind == PrincipalKind::User && caller.entity == *entity)
    }

    /// What each value of the enum `ty` means for a record that is at it, as
    /// the journeys that follow it say; nothing for one that is no stage, and
    /// no word of a value two of them say differently.
    fn tones(&self, ty: &str) -> Vec<(String, PageTone)> {
        let lookup = Lookup::new(self.db, self.project);
        let mut out: Vec<(String, Option<PageTone>)> = Vec::new();
        for (_, journey) in journeys(self.db, self.project, self.platform) {
            let of = jadpo_check::journeys::asked_type(&lookup, &journey.entity, &journey.field);
            if !matches!(of, Some(Ty::Named(held)) if held == ty) {
                continue;
            }
            for stage in &journey.stages {
                let tone = match &stage.next {
                    Next::Waits(_) => PageTone::Waits,
                    Next::Ends(Ending::Goal) => PageTone::Goal,
                    Next::Ends(Ending::Stopped) => PageTone::Stopped,
                };
                match out.iter_mut().find(|(name, _)| *name == stage.name) {
                    Some((_, held)) if *held != Some(tone) => *held = None,
                    Some(_) => {}
                    None => out.push((stage.name.clone(), Some(tone))),
                }
            }
        }
        out.into_iter()
            .filter_map(|(name, tone)| Some((name, tone?)))
            .collect()
    }

    /// The stages a record has been through, worded under `key`; `None` when
    /// they have no words.
    #[allow(clippy::option_option)]
    fn timeline(&self, key: &str, timeline: Option<&Timeline>) -> Option<Option<PageTimeline>> {
        let Some(held) = timeline else {
            return Some(None);
        };
        let lookup = Lookup::new(self.db, self.project);
        let ty = jadpo_check::journeys::asked_type(&lookup, &held.item, &held.stage)?;
        let Ty::Named(ty) = &ty else { return None };
        Some(Some(PageTimeline {
            field: held.field.clone(),
            stage: held.stage.clone(),
            at: held.at.clone(),
            words: self.entry(&format!("{key}.timeline"))?,
            tones: self.tones(ty),
        }))
    }

    /// What a record costs, worded under `key`; `None` when what is said of
    /// its old price has no words.
    #[allow(clippy::option_option)]
    fn price(&self, key: &str, price: Option<&Price>) -> Option<Option<PagePrice>> {
        let Some(price) = price else {
            return Some(None);
        };
        Some(Some(PagePrice {
            field: price.field.clone(),
            was: match &price.was {
                Some(was) => Some((was.clone(), self.entry(&format!("{key}.price.was"))?)),
                None => None,
            },
            drawn: self.components.part(self.platform, Part::Price, ""),
        }))
    }

    /// The fields `names` of `output`, worded under `key`.
    fn facts(&self, key: &str, output: &str, names: &[String]) -> Option<Vec<PageFact>> {
        let lookup = Lookup::new(self.db, self.project);
        names
            .iter()
            .map(|name| {
                let ty = jadpo_check::journeys::asked_type(&lookup, output, name)?;
                Some(PageFact {
                    field: name.clone(),
                    label: self.entry(&format!("{key}.show.{name}"))?,
                    values: match &ty {
                        Ty::Named(ty) => {
                            jadpo_check::translations::enum_words(self.db, self.project, ty)
                                .cloned()
                        }
                        _ => None,
                    },
                    hint: self.entry(&format!("{key}.show.{name}.hint")),
                    text: jadpo_check::journeys::is_text(&lookup, output, name),
                    tones: match &ty {
                        Ty::Named(ty) => self.tones(ty),
                        _ => Vec::new(),
                    },
                    drawn: match &ty {
                        Ty::Named(ty) => self.components.part(self.platform, Part::Tag, ty),
                        _ => None,
                    },
                })
            })
            .collect()
    }

    fn pressed(&self, key: &str, buttons: &[ButtonModel]) -> Vec<PageButton> {
        buttons
            .iter()
            .filter_map(|button| self.button(key, button, None, |_| None))
            .collect()
    }

    /// What each row of the list `held` is read with.
    fn item(&self, held: CodecId) -> Option<CodecId> {
        match self.table.codecs.get(held.0 as usize)? {
            Codec::List { item, .. } | Codec::Page { item } => Some(*item),
            _ => None,
        }
    }

    /// The cards of a board (area 22, "Boards").
    fn board(&self, key: &str, board: &Board) -> Option<PageBoard> {
        let word = |name: &str| self.entry(&format!("{key}.{name}"));
        let item = self.item(self.table.routes.get(self.load? as usize)?.output?)?;
        let lookup = Lookup::new(self.db, self.project);
        Some(PageBoard {
            item,
            card_drawn: self.components.part(self.platform, Part::Card, &board.item),
            card: self.words(&format!("{key}.card"))?,
            none: word("none")?,
            opens: board.opens.as_ref().map(opened),
            photo: self.photo(key, &board.item, board.photo.as_ref())?,
            facts: self.facts(key, &board.item, &board.facts)?,
            buttons: self.pressed(key, &board.buttons),
            map: board.map.clone(),
            rows: match &board.rows {
                Some(rows) => Some(self.list(key, &board.item, rows, item, None, None)?),
                None => None,
            },
            count: match &board.count {
                Some(field) => {
                    let ty = jadpo_check::journeys::asked_type(&lookup, &board.item, field)?;
                    let Ty::Named(ty) = &ty else { return None };
                    let Some(jadpo_check::types::Def::Enum { variants }) = lookup.def(ty) else {
                        return None;
                    };
                    Some(PageCounts {
                        field: field.clone(),
                        values: variants.iter().map(|held| held.name.clone()).collect(),
                        words: jadpo_check::translations::enum_words(self.db, self.project, ty)?
                            .clone(),
                        all: word("all")?,
                    })
                }
                None => None,
            },
            more: match &board.after {
                Some(after) => Some((after.clone(), word("more")?)),
                None => None,
            },
        })
    }

    /// The rows of the list `rows.field` of `output`, which `held` reads, or
    /// of `held` itself.
    fn list(
        &self,
        key: &str,
        output: &str,
        rows: &Listing,
        mut held: CodecId,
        none: Option<TranslationEntry>,
        after: Option<&String>,
    ) -> Option<PageList> {
        let codec = |id: CodecId| self.table.codecs.get(id.0 as usize);
        if let Some(field) = &rows.field {
            let Codec::Object { fields, .. } = codec(held)? else {
                return None;
            };
            let lookup = Lookup::new(self.db, self.project);
            let declared = lookup.fields(output)?;
            let at = declared.iter().position(|held| held.name == *field)?;
            held = *fields.get(at)?;
        }
        let item = self.item(held)?;
        let each = format!("{key}.each");
        Some(PageList {
            field: rows.field.clone(),
            item,
            card: self.components.part(self.platform, Part::Card, &rows.item),
            row: self.components.part(self.platform, Part::Row, &rows.item),
            laid_out: None,
            each: self.words(&each)?,
            none,
            opens: rows.opens.as_ref().map(opened),
            photo: self.photo(&each, &rows.item, rows.photo.as_ref())?,
            price: self.price(&each, rows.price.as_ref())?,
            map: rows.map.clone(),
            facts: self.facts(&each, &rows.item, &rows.facts)?,
            buttons: self.pressed(&each, &rows.buttons),
            more: match after {
                Some(after) => Some((after.clone(), self.entry(&format!("{key}.more"))?)),
                None => None,
            },
        })
    }

    /// The questions a link to the page at `segments` may answer.
    fn chosen(&self, segments: &[Segment]) -> Vec<String> {
        jadpo_check::journeys::chosen_at(self.db, self.project, segments)
    }

    /// A page that follows no record (area 22, "General pages"): it is
    /// always at its one stage, so its words and buttons are drawn as a
    /// journey's are.
    fn general(&self, model: &PageModel) -> Option<PagePlan> {
        let key = jadpo_check::translations::page_key(&model.name);
        let word = |name: &str| self.entry(&format!("{key}.{name}"));
        let load = match self.load {
            Some(load) => self.table.routes.get(load as usize)?.output,
            None => None,
        };
        let mut board = None;
        let mut photo = None;
        let (mut price, mut map) = (None, None);
        let (facts, buttons, mut list) = match &model.shows {
            Shows::Record {
                output,
                photo: held,
                follows,
                more,
                price: costs,
                map: place,
                facts,
                buttons,
                rows,
            } => {
                photo = self.photo(&key, output, held.as_ref())?;
                if let Some(photo) = &mut photo {
                    photo.follows.clone_from(follows);
                    if let Some(more) = more {
                        photo.more = Some(Box::new(PagePhotos {
                            field: more.field.clone(),
                            photo: PagePhoto {
                                field: more.photo.clone(),
                                words: word("photo.more")?,
                                follows: None,
                                more: None,
                                person: false,
                            },
                        }));
                    }
                }
                price = self.price(&key, costs.as_ref())?;
                map.clone_from(place);
                let list = match rows {
                    Some(rows) => {
                        Some(self.list(&key, output, rows, load?, Some(word("none")?), None)?)
                    }
                    None => None,
                };
                (
                    self.facts(&key, output, facts)?,
                    self.pressed(&key, buttons),
                    list,
                )
            }
            Shows::Drawn { .. } | Shows::Words { .. } => (Vec::new(), Vec::new(), None),
            Shows::List { rows, after } => (
                Vec::new(),
                Vec::new(),
                Some(self.list(
                    &key,
                    &rows.item,
                    rows,
                    load?,
                    Some(word("none")?),
                    after.as_ref(),
                )?),
            ),
            Shows::Board(held) => {
                board = Some(self.board(&key, held)?);
                (Vec::new(), Vec::new(), None)
            }
        };
        let component = match &model.component {
            Some(used) => {
                let mut held = self
                    .components
                    .used(self.platform, used, &|label| self.route(label))?;
                if let Shows::Drawn { after, .. } = &model.shows {
                    held.none = Some(word("none")?);
                    if let Some(after) = after {
                        held.more = Some((after.clone(), word("more")?));
                    }
                }
                Some(held)
            }
            None => None,
        };
        let picture = self.picture(&key, model.picture.as_ref())?;
        let sections = match &model.shows {
            Shows::Words { sections } => sections
                .iter()
                .map(|section| self.section(&key, section))
                .collect::<Option<Vec<_>>>()?,
            _ => Vec::new(),
        };
        let find = match model.find_by.is_empty() {
            true => None,
            false => Some(PageFind {
                fields: self.fields(model.load.as_ref()?, &key, &model.find_by)?,
                any: model
                    .find_by
                    .iter()
                    .filter_map(|field| {
                        let any = word(&format!("fields.{}.any", field.name))?;
                        Some((field.name.clone(), any))
                    })
                    .collect(),
                find: word("find")?,
            }),
        };
        if let Some(list) = &mut list {
            list.laid_out = match (model.layout, &model.written_by) {
                (Some(Layout::Grid), _) => Some(PageRows::Grid),
                (Some(Layout::Row), _) => Some(PageRows::Row),
                (Some(Layout::Messages), Some(by)) => Some(PageRows::Messages(by.clone())),
                _ => None,
            };
        }
        Some(PagePlan {
            name: model.name.clone(),
            segments: address(&model.segments),
            load: self.load,
            refresh_on: model.refresh_on.as_deref().map(address),
            chosen: self.chosen(&model.segments),
            stage: None,
            stages: vec![PageStage {
                name: String::new(),
                words: self.words(&key)?,
                turn: Vec::new(),
                seen_by: Vec::new(),
                others: None,
                buttons,
                map: None,
            }],
            people: Vec::new(),
            api: self.api.clone(),
            record: self.record,
            made_for: None,
            only: Vec::new(),
            description: word("description"),
            sections,
            layout: model.layout.and_then(|layout| match layout {
                Layout::Accordion => Some(PageLayout::Accordion),
                Layout::Tabs => Some(PageLayout::Tabs),
                Layout::Columns => Some(PageLayout::Columns),
                Layout::Grid | Layout::Row | Layout::Messages => None,
            }),
            picture,
            facts,
            timeline: self.timeline(&key, model.timeline.as_ref())?,
            chart: match &model.chart {
                Some(chart) => Some(PageChart {
                    across: chart.across.clone(),
                    up: chart.up.clone(),
                    words: word("chart")?,
                    across_words: word("chart.across")?,
                    up_words: word("chart.up")?,
                }),
                None => None,
            },
            photo,
            price,
            map,
            list,
            board,
            sort: match model.sort.is_empty() {
                true => None,
                false => Some((
                    word("sort")?,
                    model
                        .sort
                        .iter()
                        .map(|order| {
                            Some(PageSort {
                                name: order.name.clone(),
                                field: order.field.clone(),
                                desc: order.desc,
                                words: word(&format!("sort.{}", order.name))?,
                            })
                        })
                        .collect::<Option<_>>()?,
                )),
            },
            nothing: match model.keeps {
                true => Some(word("none")?),
                false => None,
            },
            component,
            find,
            found: match &model.found {
                Some(found) => {
                    let route = self.route(&found.load)?;
                    Some(PageFound {
                        route,
                        output: self.table.routes.get(route as usize)?.output?,
                        words: word("found")?,
                    })
                }
                None => None,
            },
            links: self.links(&key, &model.links)?,
        })
    }

    /// The links worded under `key`.
    fn links(&self, key: &str, links: &[Link]) -> Option<Vec<PageLink>> {
        links
            .iter()
            .map(|link| {
                Some(PageLink {
                    words: self.entry(&format!("{key}.links.{}", link.name))?,
                    to: jadpo_check::routes::path_text(&link.segments),
                    opens: link.opens.as_ref().map(opened),
                    primary: link.look.map(|look| look == Look::Primary),
                    count: None,
                    press: None,
                    signed_in: None,
                    icon: None,
                    group: None,
                })
            })
            .collect()
    }

    /// One part of the page of words `key` (area 22, "A front page").
    fn section(&self, key: &str, section: &Section) -> Option<PageSection> {
        let key = format!("{key}.sections.{}", section.name);
        Some(PageSection {
            words: self.words(&key)?,
            picture: self.picture(&key, section.picture.as_ref())?,
            list: match &section.list {
                Some((load, rows)) => {
                    let route = self.route(load)?;
                    let output = self.table.routes.get(route as usize)?.output?;
                    let none = Some(self.entry(&format!("{key}.none"))?);
                    let mut list = self.list(&key, &rows.item, rows, output, none, None)?;
                    list.laid_out = section.row.then_some(PageRows::Row);
                    Some((route, list))
                }
                None => None,
            },
            links: self.links(&key, &section.links)?,
        })
    }

    fn picture(&self, key: &str, named: Option<&Picture>) -> Option<Option<PagePicture>> {
        let Some(named) = named else {
            return Some(None);
        };
        let find = |path: &String| {
            let served = served(self.db, self.project, path)?.path;
            let mut held = self.table.pictures.iter();
            u32::try_from(held.position(|held| held.path == served)?).ok()
        };
        Some(Some(PagePicture {
            file: find(&named.file)?,
            phone: match &named.phone {
                Some(phone) => Some(find(phone)?),
                None => None,
            },
            words: self.entry(&format!("{key}.picture"))?,
        }))
    }
}
