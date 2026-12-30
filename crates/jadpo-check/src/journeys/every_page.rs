//! `application { site: }` (area 22, "On every page"; chunk PG13): the
//! links at the top and the foot of every page the app draws. What the
//! site and its links are called is in `shared/translations/`, under
//! `site`, since no one domain has every page.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_std::AuthenticationMethod;
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::{Link, Opens, Reader};
use crate::emails::application;
use crate::lookups::Lookup;
use crate::routes::{Segment, path_text};
use crate::tree::{dotted, name_ref_text, name_text, node_span, written};
use crate::types::{Prim, TypeView};

/// What `site:` holds, and what nests its words in the language files.
pub const PLACES: [&str; 3] = ["header", "sidebar", "footer"];

/// The rest of what `site:` holds.
const ITEMS: [&str; 6] = [
    "origin",
    "header",
    "sidebar",
    "footer",
    "breadcrumbs",
    "search",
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
    /// Whether a page leads to those above it.
    pub breadcrumbs: bool,
    /// The page that shows what is searched for, and where that is written.
    pub search: Option<(Vec<Segment>, Span)>,
    pub at: Span,
    /// Every address it leads to and where that is written.
    pub leads: Vec<(Opens, Option<String>, Span)>,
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
        self.header.iter().chain(&self.sidebar).chain(&self.footer)
    }
}

/// Whether the app says what its pages all have. Reading that reads its
/// routes, which what a language file nests never has to.
pub fn has_site(db: &dyn Db, project: Project) -> bool {
    application(db, project)
        .iter()
        .any(|(_, key, _)| name_text(key).as_deref() == Some("site"))
}

/// What the app's pages all have, when it says.
#[salsa::tracked(returns(ref))]
pub fn site(db: &dyn Db, project: Project) -> Option<Site> {
    let lookup = Lookup::new(db, project);
    let sections = application(db, project);
    // One given twice is the sections' own problem.
    let (path, key, member) = sections
        .iter()
        .find(|(_, key, _)| name_text(key).as_deref() == Some("site"))?;
    let mut reader = Reader {
        db,
        project,
        lookup: &lookup,
        path,
        out: Vec::new(),
        leads: Vec::new(),
        pictures: Vec::new(),
    };
    let at = node_span(path, key.syntax());
    let (mut header, mut sidebar, mut footer) = (Vec::new(), Vec::new(), Vec::new());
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
            _ => {}
        }
        let links = reader.links(&entry, true, None);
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
            _ => footer = links,
        }
    }
    Some(Site {
        origin,
        header,
        sidebar,
        footer,
        breadcrumbs,
        search,
        at,
        leads: reader.leads,
        problems: reader.out,
    })
}

impl Reader<'_> {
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

/// The answer that is typed on the page at `address`: the one text its
/// `find_by:` asks for. `None` when it isn't clear which that is.
pub fn searched_by(db: &dyn Db, project: Project, address: &[Segment]) -> Option<String> {
    let lookup = Lookup::new(db, project);
    let at = path_text(address);
    let mut pages = project
        .files(db)
        .iter()
        .flat_map(|file| super::pages_in(db, project, *file))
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
pub(super) fn search_problem(db: &dyn Db, project: Project) -> Option<Diagnostic> {
    let (address, span) = site(db, project).as_ref()?.search.as_ref()?;
    if searched_by(db, project, address).is_some() {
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
