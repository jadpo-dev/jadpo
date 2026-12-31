//! `application { site: }` (area 22, "On every page"; chunk PG13): the
//! links at the top and the foot of every page the app draws. What the
//! site and its links are called is in `shared/translations/`, under
//! `site`, since no one domain has every page.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_std::AuthenticationMethod;
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::platforms::{self, Platform};
use super::{Link, Opens, Reader};
use crate::emails::application;
use crate::lookups::Lookup;
use crate::routes::{Segment, path_text};
use crate::tree::{dotted, name_ref_text, name_text, node_span, written};
use crate::types::{Prim, TypeView};

/// What `site:` holds, and what nests its words in the language files.
pub const PLACES: [&str; 4] = ["header", "sidebar", "footer", "notices"];

/// The rest of what `site:` holds.
const ITEMS: [&str; 8] = [
    "origin",
    "header",
    "sidebar",
    "footer",
    "breadcrumbs",
    "search",
    "notices",
    platforms::OVERRIDES,
];

/// `site:` as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The setting that holds the app's own address, when it is said here.
    pub origin: Option<String>,
    /// Its links at the top of a page, in order.
    pub header: Vec<Link>,
    /// Its links down the side.
    pub sidebar: Vec<Link>,
    /// Its links at the foot of a page.
    pub footer: Vec<Link>,
    /// The headings some of those are under; the name of each such link is
    /// `<heading>.links.<name>`, as its words nest.
    pub groups: Vec<String>,
    /// What is above the site's name, each a link.
    pub notices: Vec<Link>,
    /// Whether a page leads to those above it.
    pub breadcrumbs: bool,
    /// The page that shows what is searched for, and where that is written.
    pub search: Option<(Vec<Segment>, Span)>,
    pub at: Span,
    /// Every address it leads to and where that is written.
    pub leads: Vec<(Opens, Option<String>, Span)>,
    /// The app's own pictures it names, by path.
    pub pictures: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

impl Site {
    /// Whether the links at the top go behind a menu on a narrow screen: one
    /// alone is as short as the menu's name would be, and those that count
    /// something stay in view.
    pub fn folds(&self) -> bool {
        self.header
            .iter()
            .chain(&self.sidebar)
            .filter(|link| link.count.is_none())
            .count()
            > 1
    }

    /// Every link, in the order a page has them.
    pub fn links(&self) -> impl Iterator<Item = &Link> {
        let sides = self.header.iter().chain(&self.sidebar);
        sides.chain(&self.footer).chain(&self.notices)
    }
}

/// Whether the app says what its pages all have. Reading that reads its
/// routes, which what a language file nests never has to.
pub fn has_site(db: &dyn Db, project: Project) -> bool {
    application(db, project)
        .iter()
        .any(|(_, key, _)| name_text(key).as_deref() == Some("site"))
}

/// What the app's pages all have, when it says, as the web has it.
pub fn site(db: &dyn Db, project: Project) -> &Option<Site> {
    site_on(db, project, Platform::Web)
}

/// What is wrong with `site:`.
pub fn site_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    let mut out = platforms::merged(db, project, |platform| {
        let site = site_on(db, project, platform).iter();
        site.flat_map(|site| site.problems.iter().cloned())
            .collect()
    });
    let sections = application(db, project);
    let site = sections
        .iter()
        .find(|(_, key, _)| name_text(key).as_deref() == Some("site"));
    if let Some((path, _, member)) = site {
        out.extend(platforms::said(path, "site", platforms::Of::Site, member.block()).problems);
    }
    out
}

/// What the app's pages all have, when it says, as `platform` has it.
#[salsa::tracked(returns(ref))]
pub fn site_on(db: &dyn Db, project: Project, platform: Platform) -> Option<Site> {
    let lookup = Lookup::new(db, project);
    let sections = application(db, project);
    // One given twice is the sections' own problem.
    let (path, key, member) = sections
        .iter()
        .find(|(_, key, _)| name_text(key).as_deref() == Some("site"))?;
    let said = platforms::said(path, "site", platforms::Of::Site, member.block());
    let mut reader = Reader {
        platform,
        changes: said.changes_on(platform),
        ..Reader::new(db, project, &lookup, path)
    };
    let at = node_span(path, key.syntax());
    let (mut header, mut sidebar, mut footer) = (Vec::new(), Vec::new(), Vec::new());
    let (mut groups, mut notices) = (Vec::new(), Vec::new());
    let (mut breadcrumbs, mut search, mut origin) = (false, None, None);
    for (place, entry, span) in reader.items(member.block(), "a site", &ITEMS, &[]) {
        match place {
            "origin" => {
                origin = reader.origin(&entry, span);
                continue;
            }
            "breadcrumbs" => {
                breadcrumbs = reader.breadcrumbs(&entry, span);
                continue;
            }
            "search" => {
                search = reader.leads_to("search", &entry, span);
                continue;
            }
            platforms::OVERRIDES => continue,
            _ => {}
        }
        let links = match place {
            "footer" => reader.footer(&entry, &mut groups),
            _ => {
                for (name, link) in reader.members(entry.block()) {
                    if held(&link).is_some() {
                        reader.report(
                            &rule::PAGE_LINK_INVALID,
                            format!(
                                "Only `footer:` has headings, and `{}` is one",
                                written(name.syntax())
                            ),
                            (node_span(path, name.syntax()), "holds links of its own"),
                            "The foot of a page has room for lists of links under headings.",
                            "Put its links where it is, each with a name of its own",
                        );
                    }
                }
                reader.links(&entry, true, None)
            }
        };
        if place == "notices" {
            reader.notices(&links, span.clone());
        }
        if let Some(link) = links.iter().find(|link| link.look.is_some()) {
            reader.report(
                &rule::PAGE_LINK_INVALID,
                format!("`{}` can't look like a button here", link.name),
                (span, "on every page"),
                "A page draws people to what it is for, and the same button on every page would draw them away from it.",
                format!("Write its address alone, as in `{}: /<path>`", link.name),
            );
        }
        match place {
            "header" => header = links,
            "sidebar" => sidebar = links,
            "notices" => notices = links,
            _ => footer = links,
        }
    }
    Some(Site {
        origin,
        header,
        sidebar,
        footer,
        groups,
        notices,
        breadcrumbs,
        search,
        at,
        leads: reader.leads,
        pictures: reader.pictures,
        problems: reader.out,
    })
}

/// The most notices there can be: each is there for a few seconds.
const NOTICES: usize = 4;

impl Reader<'_> {
    /// `footer: { shop: { links: { } } terms: /terms }`: its links, those
    /// under a heading first, and the `groups` they are in.
    fn footer(&mut self, member: &ast::Member, groups: &mut Vec<String>) -> Vec<Link> {
        let (mut under, mut loose) = (Vec::new(), Vec::new());
        loose.append(&mut self.links(member, true, None));
        for (name, entry) in self.members(member.block()) {
            let key = node_span(self.path, name.syntax());
            let (Some(name), Some(held)) = (name_text(&name), held(&entry)) else {
                continue;
            };
            if groups.contains(&name) || loose.iter().any(|link| link.name == name) {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    format!("`{name}` is given twice"),
                    (key, "given again"),
                    "Each link and each heading has its own name, which its words are kept under.",
                    format!("Rename one `{name}`"),
                );
                continue;
            }
            for mut link in self.links(&held, true, None) {
                link.name = format!("{name}.links.{}", link.name);
                under.push(link);
            }
            groups.push(name);
        }
        under.append(&mut loose);
        under
    }

    /// What is wrong with the `links` above the site's name.
    fn notices(&mut self, links: &[Link], at: Span) {
        let busy = links
            .iter()
            .find(|link| link.on_press.is_some() || link.count.is_some());
        if let Some(link) = busy {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("The notice `{}` is more than a link", link.name),
                (at, "a few words, and a page they open"),
                "A notice is there for a few seconds at a time, so it only leads to the page that says more.",
                "Put the button or the count in `header:`",
            );
        } else if links.len() > NOTICES {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!(
                    "There are {} notices, and at most {NOTICES} take turns",
                    links.len()
                ),
                (at, "too many to wait for"),
                "Each is there for a few seconds, so nobody would see the last of a long list.",
                "Keep the ones that matter most",
            );
        }
    }

    /// `origin: config.<name>`: where the app's pages are, which a browser
    /// session says when there is one.
    fn origin(&mut self, member: &ast::Member, key: Span) -> Option<String> {
        const NEXT: &str =
            "Declare `<name>: Url` in `config.jadpo`, and write `origin: config.<name>`";
        let value = member.value();
        let at = value
            .as_ref()
            .map_or_else(|| key.clone(), |value| node_span(self.path, value.syntax()));
        let read = value.as_ref().and_then(dotted).and_then(|(first, rest)| {
            let [name] = rest.as_slice() else {
                return None;
            };
            (name_ref_text(&first)? == "config").then_some(())?;
            name_ref_text(name)
        });
        let Some(name) = read else {
            let literal = matches!(value, Some(Expr::Literal(_)));
            let (message, label) = match literal {
                true => (
                    "The app's address is written in the source",
                    "written in source",
                ),
                false => ("`origin:` doesn't read a setting", "not `config.<name>`"),
            };
            self.report(
                &rule::PAGE_ORIGIN_INVALID,
                message,
                (at, label),
                "The address an app's pages are at differs from one deployment to the next, so it is a `Url` setting.",
                NEXT,
            );
            return None;
        };
        // One there isn't is `configuration.field_unknown`.
        let found = crate::config::config(self.db, self.project)
            .setting(&name)?
            .ty
            .clone();
        if self.lookup.base_prim(&found) != Some(Prim::Url) {
            self.report(
                &rule::PAGE_ORIGIN_INVALID,
                format!("`origin:` reads `{name}`, which isn't a `Url`"),
                (at, &format!("`{name}` is `{found}`")),
                "The address an app's pages are at is a scheme and a host, such as `https://recipes.example`.",
                NEXT,
            );
            return None;
        }
        let identity = crate::identity::identity(self.db, self.project);
        let session = identity.method(AuthenticationMethod::BrowserSession);
        if session.is_some_and(|session| session.origin.is_some()) {
            self.report(
                &rule::PAGE_ORIGIN_INVALID,
                "The app's address is said twice",
                (key, "`browser_session:` says it too"),
                "`browser_session: { origin: }` in `authentication { }` already says where the app's pages are, and two could differ.",
                "Remove `origin:` from `site:`",
            );
            return None;
        }
        Some(name)
    }

    /// `breadcrumbs: true`.
    fn breadcrumbs(&mut self, member: &ast::Member, key: Span) -> bool {
        match member
            .value()
            .map(|value| written(value.syntax()))
            .as_deref()
        {
            Some("true") => true,
            Some("false") => false,
            _ => {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    "`breadcrumbs:` is `true` or `false`",
                    (key, "neither"),
                    "Which pages are above another is told by their addresses, so there is nothing else to say.",
                    "Write `breadcrumbs: true`, or remove it",
                );
                false
            }
        }
    }
}

/// The `links:` of a heading in the footer.
pub(super) fn held(entry: &ast::Member) -> Option<ast::Member> {
    let mut held = crate::tree::members(entry.block()).into_iter();
    let (name, links) = held.next()?;
    (name_text(&name)? == "links" && held.next().is_none()).then_some(links)
}

/// The answer that is typed on the page at `address`: the one text its
/// `find_by:` asks for. `None` when it isn't clear which that is.
pub fn searched_by(db: &dyn Db, project: Project, address: &[Segment]) -> Option<String> {
    searched_on(db, project, address, Platform::Web)
}

fn searched_on(
    db: &dyn Db,
    project: Project,
    address: &[Segment],
    platform: Platform,
) -> Option<String> {
    let lookup = Lookup::new(db, project);
    let at = path_text(address);
    let mut pages = project
        .files(db)
        .iter()
        .flat_map(|file| super::general::pages_on(db, project, *file, platform))
        .filter_map(|read| read.model.as_ref());
    let page = pages.find(|page| path_text(&page.segments) == at)?;
    let fields = lookup.fields(page.input.as_ref()?)?;
    let mut typed = page.find_by.iter().filter(|asked| {
        !asked.many
            && asked.choices.is_none()
            && fields.iter().any(|field| {
                field.name == asked.name
                    && lookup.representation(&field.declared) == Some(Prim::Text)
            })
    });
    let first = typed.next()?;
    typed.next().is_none().then(|| first.name.clone())
}

/// What is wrong with the page `search:` leads to.
pub(super) fn search_problem(
    db: &dyn Db,
    project: Project,
    platform: Platform,
) -> Option<Diagnostic> {
    let (address, span) = site_on(db, project, platform).as_ref()?.search.as_ref()?;
    if searched_on(db, project, address, platform).is_some() {
        return None;
    }
    Some(
        Diagnostic::new(
            &rule::PAGE_LINK_INVALID,
            format!("The page at `{}` can't be searched from the others", path_text(address)),
        )
        .at(span.clone(), "not one text to search by")
        .reason("What someone types is sent as the one text the page's `find_by:` asks for. It has none, or more than one.")
        .next("Lead to a page whose `find_by:` has one field that is text"),
    )
}
