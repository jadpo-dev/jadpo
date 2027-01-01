//! What every page of an app has around it, once `application { site: }`
//! says (area 22, "On every page"): first what it says, which holds no HTML,
//! then that as HTML. It is outside `main`, so a page brought up to date by
//! its script leaves it be.

use jadpo_std::http::RouteTable;
use jadpo_std::pages::{PageCard, PageLink, PagePlan, PageSegment, PageSite};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::Value;

use super::counts;
use super::html::{Esc, drawn, put};
use super::language;
use super::opens::opens;
use super::pages::{CSRF, KEY, PRESS, tag, translated};

/// What `main` is called, for the link past what every page has.
pub(super) const MAIN: &str = "main";

/// What is around a page, as its reader has it.
pub(super) struct Frame<'p> {
    /// The site's name, and whether the app has a page there that it leads
    /// to.
    pub name: String,
    pub home: bool,
    /// What is said above it, unless a link is: `stop` is what keeps several
    /// of those from taking turns.
    pub notice: Option<String>,
    pub notices: Vec<FrameLink<'p>>,
    pub stop: Option<String>,
    pub search: Option<Search<'p>>,
    pub header: Vec<FrameLink<'p>>,
    pub sidebar: Vec<FrameLink<'p>>,
    /// The footer's links under each of its headings, and those under none.
    pub groups: Vec<(String, Vec<FrameLink<'p>>)>,
    pub footer: Vec<FrameLink<'p>>,
    pub languages: Option<Languages<'p>>,
    /// The pages above this one, and what those are called together.
    pub above: Option<(String, Vec<Above>)>,
    /// What the links are called, for a menu that folds them away, and the
    /// link past them all.
    pub menu: Option<String>,
    pub skip: Option<String>,
}

pub(super) struct FrameLink<'p> {
    pub to: &'p str,
    pub words: String,
    /// Whether it leads to the page it is on.
    pub here: bool,
    /// Whether it counts something.
    pub counts: bool,
    pub icon: Option<&'p str>,
    /// What it is pressed as, for one that is a button.
    pub press: Option<&'p str>,
}

pub(super) struct Search<'p> {
    pub to: &'p str,
    pub answer: &'p str,
    pub words: String,
}

pub(super) struct Languages<'p> {
    pub called: String,
    /// Each one's tag, what it calls itself, and whether the page is in it.
    pub all: Vec<(&'static str, &'p str, bool)>,
}

pub(super) struct Above {
    pub to: String,
    pub words: String,
}

/// One of Jadpo's own words for getting around; `None` when the site has no
/// use for it.
fn own(site: &PageSite, key: &str, locale: u32) -> Option<String> {
    let words = &site.own;
    let mut entries = words.entries.iter();
    let entry = entries.find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))?;
    // It may name the app, as any of Jadpo's words may, and nothing else.
    let args: Vec<Value> = entry
        .params
        .iter()
        .map(|_| Value::text(&words.app_name))
        .collect();
    translated(entry, &args, locale, &site.locales).ok()
}

/// The links to the pages above `page`, told by its address: those at its
/// start that are pages too, whose names need no record.
fn above(
    table: &RouteTable,
    site: &PageSite,
    page: &PagePlan,
    locale: u32,
    here: &str,
) -> Option<(String, Vec<Above>)> {
    let path = here.split('?').next()?;
    let given: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut out = Vec::new();
    for upto in 0..page.segments.len() {
        let start = page.segments.get(..upto)?;
        let Some(held) = table.pages.iter().find(|held| held.segments == start) else {
            continue;
        };
        let to = format!("/{}", given.get(..upto)?.join("/"));
        // What the links on every page call it, or its own title, which on a
        // front page is a line about the app.
        let link = site
            .links()
            .find(|link| link.press.is_none() && link.to == to);
        let words = match (link, held.stages.as_slice()) {
            (Some(link), _) => &link.words,
            (None, _) if start.is_empty() => {
                let words = own(site, "page_home", locale)?;
                out.push(Above { to, words });
                continue;
            }
            (None, [only]) => &only.words.title,
            _ => continue,
        };
        if let Ok(words) = translated(words, &[], locale, &site.locales) {
            out.push(Above { to, words });
        }
    }
    if out.is_empty() {
        return None;
    }
    Some((own(site, "page_breadcrumbs", locale)?, out))
}

/// Whether `to` is the address of `page`.
fn leads_to(page: &PagePlan, to: &str) -> bool {
    let mut at = String::new();
    for segment in &page.segments {
        let PageSegment::Fixed(text) = segment else {
            return false;
        };
        at.push('/');
        at.push_str(text);
    }
    to == if at.is_empty() { "/" } else { &at }
}

/// What is around the page `name` for whoever `now` is of; `None` when the
/// app says nothing of it.
pub(super) fn of<'p>(
    table: &'p RouteTable,
    name: &str,
    locale: u32,
    now: &counts::Around,
) -> Option<Frame<'p>> {
    let site = table.site.as_ref()?;
    let says = |words: &TranslationEntry| translated(words, &[], locale, &site.locales).ok();
    let page = table.pages.iter().find(|page| page.name == name);
    // Those of `links`, the first of which is number `first` of all, that
    // whoever opened the page sees.
    let links = |links: &'p [PageLink], first: usize| {
        let seen = links.iter().zip(first..);
        seen.filter(|(link, _)| now.shows(link))
            .map(|(link, at)| {
                Some(FrameLink {
                    to: &link.to,
                    words: match now.counts.get(at) {
                        Some(Some(words)) => words.clone(),
                        _ => says(&link.words)?,
                    },
                    here: page.is_some_and(|page| leads_to(page, &link.to)),
                    counts: link.count.is_some(),
                    icon: link.icon.as_deref(),
                    press: link.press.map(|_| counts::pressed_as(link)),
                })
            })
            .collect::<Option<Vec<_>>>()
    };
    let before = site.header.len() + site.sidebar.len();
    let notices = links(&site.notices, before + site.footer.len())?;
    let mut groups = Vec::new();
    for words in &site.groups {
        groups.push((says(words)?, Vec::new()));
    }
    let mut footer = Vec::new();
    for (at, link) in site.footer.iter().enumerate() {
        let held = links(std::slice::from_ref(link), before + at)?;
        let group = link.group.and_then(|group| groups.get_mut(group as usize));
        group.map_or(&mut footer, |(_, held)| held).extend(held);
    }
    groups.retain(|(_, held)| !held.is_empty());
    let called = own(site, "page_language", locale).filter(|_| !site.languages.is_empty());
    Some(Frame {
        name: says(&site.name)?,
        home: table.pages.iter().any(|page| page.segments.is_empty()),
        notice: match &site.notice {
            Some(notice) if notices.is_empty() => Some(says(notice)?),
            _ => None,
        },
        stop: own(site, "page_notices_stop", locale).filter(|_| notices.len() > 1),
        notices,
        search: match &site.search {
            Some(search) => Some(Search {
                to: &search.to,
                answer: &search.answer,
                words: says(&search.words)?,
            }),
            None => None,
        },
        header: links(&site.header, 0)?,
        sidebar: links(&site.sidebar, site.header.len())?,
        groups,
        footer,
        languages: called.map(|called| Languages {
            called,
            all: site
                .languages
                .iter()
                .map(|(each, name)| (tag(*each), name.as_str(), *each == locale))
                .collect(),
        }),
        above: page
            .filter(|_| site.breadcrumbs)
            .and_then(|page| above(table, site, page, locale, &now.here)),
        menu: own(site, "page_menu", locale),
        skip: own(site, "page_skip", locale),
    })
}

/// A frame as HTML.
#[derive(Default)]
pub(super) struct Drawn {
    /// What follows a page's title in the browser's tab, escaped.
    pub named: String,
    /// The site's name, escaped.
    pub called: String,
    pub top: String,
    pub foot: String,
    /// The links to the pages above this one, which `main` starts with.
    pub trail: String,
}

/// One link in a list of them, `class` being its own when it has one.
fn link(out: &mut String, link: &FrameLink<'_>, now: &counts::Around, class: &str) {
    let icon = |out: &mut String| {
        // The page's styles draw it in the colour the words have.
        if let Some(name) = link.icon {
            put!(out, "<i class=\"icon\" data-icon=\"", name, "\"></i>");
        }
    };
    put!(out, "<li", class, ">");
    let Some(press) = link.press else {
        put!(out, "<a href=\"", Esc(link.to), "\"");
        if link.here {
            out.push_str(" aria-current=\"page\"");
        }
        out.push('>');
        icon(out);
        put!(out, Esc(&link.words), "</a></li>");
        return;
    };
    put!(
        out,
        "<form method=\"post\" action=\"",
        counts::PRESSED,
        "\">"
    );
    for (name, value) in [(KEY, &now.key), (CSRF, &now.csrf)] {
        if let Some(value) = value {
            put!(out, "<input type=\"hidden\" name=\"", name, "\" value=\"");
            put!(out, Esc(value), "\">");
        }
    }
    put!(
        out,
        "<button type=\"submit\" name=\"",
        PRESS,
        "\" value=\"",
        Esc(press),
        "\">"
    );
    icon(out);
    put!(out, Esc(&link.words), "</button></form></li>");
}

/// The header's links. On a narrow screen those that count nothing are behind
/// a button, when there is more than one: a `details`, which opens with no
/// script and by keyboard. Those that count something come after them, and
/// stay in view. It has no side either, so its menu holds those links too.
fn navigation(frame: &Frame<'_>, now: &counts::Around) -> String {
    let upper = frame.header.iter().map(|held| (held, "", held.counts));
    let side = frame.sidebar.iter();
    let all: Vec<_> = upper
        .chain(side.map(|held| (held, " class=\"aside\"", false)))
        .collect();
    if all.is_empty() {
        return String::new();
    }
    let list = |only: Option<bool>| {
        drawn(|out| {
            out.push_str("<ul class=\"nav\">");
            for (held, class, counts) in &all {
                if only.is_none_or(|only| only == *counts) {
                    link(out, held, now, class);
                }
            }
            out.push_str("</ul>");
        })
    };
    let many = all.iter().filter(|(_, _, counts)| !counts).count() > 1;
    let Some(menu) = frame.menu.as_ref().filter(|_| many) else {
        return format!("<nav>{}</nav>", list(None));
    };
    let menu = drawn(|out| put!(out, Esc(menu)));
    let kept = match all.iter().any(|(_, _, counts)| *counts) {
        true => list(Some(true)),
        false => String::new(),
    };
    format!(
        "<nav>{}{kept}</nav>",
        opens("menu", &menu, &list(Some(false)))
    )
}

/// `pieces` where the app's own `card` puts them, with its class; as Jadpo
/// has them, in a row, when it draws none.
fn placed(
    now: &counts::Around,
    card: Option<&PageCard>,
    pieces: &[(&str, String)],
) -> Option<(String, String)> {
    let html = now.drawn.part(card, pieces)?;
    Some((format!(" {}", card?.class), html))
}

/// What is above everything else on the page.
fn notice(out: &mut String, frame: &Frame<'_>, now: &counts::Around) {
    if let Some(words) = &frame.notice {
        put!(out, "<p class=\"notice\">", Esc(words), "</p>");
    }
    if frame.notices.is_empty() {
        return;
    }
    out.push_str("<section class=\"notice");
    match &frame.stop {
        Some(stop) => put!(
            out,
            " turns\"><input type=\"checkbox\" aria-label=\"",
            Esc(stop),
            "\"><ul>"
        ),
        None => out.push_str("\"><ul>"),
    }
    for held in &frame.notices {
        link(out, held, now, "");
    }
    out.push_str("</ul></section>");
}

fn top(site: &PageSite, frame: &Frame<'_>, now: &counts::Around) -> String {
    let name = drawn(|out| {
        match frame.home {
            true => put!(out, "<a class=\"home\" href=\"/\">", Esc(&frame.name)),
            false => put!(out, "<span class=\"home\">", Esc(&frame.name)),
        }
        out.push_str(if frame.home { "</a>" } else { "</span>" });
    });
    let search = drawn(|out| {
        if let Some(held) = &frame.search {
            put!(out, "<form method=\"get\" action=\"", Esc(held.to));
            put!(out, "\" role=\"search\" class=\"search\"><input ");
            put!(out, "type=\"search\" name=\"", Esc(held.answer));
            put!(out, "\" aria-label=\"", Esc(&held.words));
            put!(out, "\" placeholder=\"", Esc(&held.words));
            put!(out, "\"><button type=\"submit\" aria-label=\"");
            put!(out, Esc(&held.words), "\"></button></form>");
        }
    });
    let pieces = [
        ("name", name),
        ("search", search),
        ("links", navigation(frame, now)),
    ];
    let (class, inside) = placed(now, site.header_drawn.as_ref(), &pieces).unwrap_or_else(|| {
        let all: String = pieces.iter().map(|(_, piece)| piece.as_str()).collect();
        (String::new(), format!("<div>{all}</div>"))
    });
    drawn(|out| {
        if let Some(skip) = &frame.skip {
            put!(out, "<a class=\"skip\" href=\"#", MAIN, "\">");
            put!(out, Esc(skip), "</a>");
        }
        put!(out, "<header class=\"site", class, "\">");
        notice(out, frame, now);
        put!(out, inside, "</header>");
        if frame.sidebar.is_empty() {
            return;
        }
        // The header may have links too, so a screen reader is told which
        // are these.
        out.push_str("<nav class=\"sidebar\"");
        if let Some(menu) = &frame.menu {
            put!(out, " aria-label=\"", Esc(menu), "\"");
        }
        out.push_str("><ul class=\"nav\">");
        for held in &frame.sidebar {
            link(out, held, now, "");
        }
        out.push_str("</ul></nav>");
    })
}

fn foot(site: &PageSite, frame: &Frame<'_>, now: &counts::Around) -> String {
    let links = drawn(|out| {
        if !frame.groups.is_empty() {
            out.push_str("<div class=\"groups\">");
            for (words, held) in &frame.groups {
                put!(out, "<section><h2>", Esc(words), "</h2><ul>");
                held.iter().for_each(|held| link(out, held, now, ""));
                out.push_str("</ul></section>");
            }
            out.push_str("</div>");
        }
        if !frame.footer.is_empty() {
            out.push_str("<ul>");
            let held = frame.footer.iter();
            held.for_each(|held| link(out, held, now, ""));
            out.push_str("</ul>");
        }
    });
    let languages = drawn(|out| {
        if let Some(held) = &frame.languages {
            language::list(out, held, &now.here);
        }
    });
    let pieces = [("links", links), ("languages", languages)];
    if let Some((class, html)) = placed(now, site.footer_drawn.as_ref(), &pieces) {
        return format!("<footer class=\"foot{class}\">{html}</footer>");
    }
    let all: String = pieces.iter().map(|(_, piece)| piece.as_str()).collect();
    match all.is_empty() {
        true => all,
        false => format!("<footer class=\"foot\">{all}</footer>"),
    }
}

/// `frame`, which is of `site`, drawn.
pub(super) fn html(site: &PageSite, frame: &Frame<'_>, now: &counts::Around) -> Drawn {
    let called = drawn(|out| put!(out, Esc(&frame.name)));
    Drawn {
        named: format!(" \u{b7} {called}"),
        called,
        top: top(site, frame, now),
        foot: foot(site, frame, now),
        trail: drawn(|out| {
            if let Some((called, all)) = &frame.above {
                put!(out, "<nav class=\"breadcrumbs\" aria-label=\"", Esc(called));
                out.push_str("\"><ol>");
                for held in all {
                    put!(out, "<li><a href=\"", Esc(&held.to), "\">");
                    put!(out, Esc(&held.words), "</a></li>");
                }
                out.push_str("</ol></nav>");
            }
        }),
    }
}
