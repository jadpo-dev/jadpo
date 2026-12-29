//! `application { site: }` (area 22, "On every page"; chunk PG13): the
//! links at the top and the foot of every page the app draws. What the
//! site and its links are called is in `shared/translations/`, under
//! `site`, since no one domain has every page.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::AstNode;

use super::{Link, Opens, Reader};
use crate::emails::application;
use crate::lookups::Lookup;
use crate::tree::{name_text, node_span};

/// What `site:` holds, and what nests its words in the language files.
pub const PLACES: [&str; 2] = ["header", "footer"];

/// `site:` as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// Its links at the top of a page, in order.
    pub header: Vec<Link>,
    /// Its links at the foot of a page.
    pub footer: Vec<Link>,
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
            .filter(|link| link.count.is_none())
            .count()
            > 1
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
    let (mut header, mut footer) = (Vec::new(), Vec::new());
    for (place, entry, span) in reader.items(member.block(), "a site", &PLACES, &[]) {
        let links = reader.links(&entry, true);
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
            _ => footer = links,
        }
    }
    Some(Site {
        header,
        footer,
        at,
        leads: reader.leads,
        problems: reader.out,
    })
}
