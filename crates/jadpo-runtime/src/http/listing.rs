//! What a general page draws besides its words (area 22, "General pages";
//! chunk PG7): what it is searched by, the rows of its list, and the pages
//! it leads to. Everything someone searched by is in the page's address, so
//! it can be shared, kept and gone back to, and all of it is links and a
//! form, which need no script.

use jadpo_std::email::escape_html;
use jadpo_std::http::CodecId;
use jadpo_std::pages::{PageFact, PageFind, PageList, PageOpens, PagePlan, PageSegment, PageWords};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::Value;
use jadpo_value::json::Path;

use super::forms::{Answers, Listed, Reader, Wrong};
use super::pages::{Row, Shown, called, field, row_buttons};
use super::photo;
use super::{Request, percent_encode};

/// What `request`'s address says `page` is searched by, and where in the
/// list it starts. Anything else there, such as what a mail program adds to
/// a link, is nobody's mistake to be told of.
pub(super) struct Searched {
    pub answers: Answers,
    /// The value of what a board counts by whose cards alone are shown.
    pub only: Option<String>,
    /// The order a board is in, by name.
    pub sort: Option<String>,
    after: Option<(String, String)>,
}

impl Searched {
    pub fn of(page: &PagePlan, request: &Request) -> Searched {
        let sent = super::pages::pairs(request.query.as_deref().unwrap_or_default());
        let fields = page.find.iter().flat_map(|find| &find.fields);
        let more = page.list.as_ref().and_then(|list| list.more.as_ref());
        let more = more.or_else(|| page.board.as_ref()?.more.as_ref());
        let more = more.or_else(|| page.component.as_ref()?.more.as_ref());
        let of = |name: &str| {
            let held = sent.iter().find(|(held, _)| held == name)?;
            Some(held.1.clone())
        };
        let board = page.board.as_ref();
        Searched {
            only: of(ONLY).filter(|only| {
                let count = board.and_then(|board| board.count.as_ref());
                count.is_some_and(|count| count.values.contains(only))
            }),
            sort: of(SORT).filter(|sort| {
                let orders = board.and_then(|board| board.sort.as_ref());
                orders.is_some_and(|(_, orders)| orders.iter().any(|held| held.name == *sort))
            }),
            after: more.and_then(|(name, _)| {
                sent.iter()
                    .find(|(held, value)| held == name && !value.is_empty())
                    .cloned()
            }),
            answers: Answers::of(&sent, fields),
        }
    }

    /// The query its route is asked with: only what was answered.
    pub fn query(&self, page: &PagePlan) -> Option<String> {
        let mut out = self.kept(page);
        if let Some((name, value)) = &self.after {
            out.push(pair(name, value));
        }
        (!out.is_empty()).then(|| out.join("&"))
    }

    fn kept(&self, page: &PagePlan) -> Vec<String> {
        page.find
            .iter()
            .flat_map(|find| &find.fields)
            .map(|asked| (&asked.name, self.answers.get(&asked.name)))
            .filter(|(_, answer)| !answer.is_empty())
            .map(|(name, answer)| match answer {
                // As the route reads a yes or no.
                "yes" if flag(page, name) => pair(name, "true"),
                "no" if flag(page, name) => pair(name, "false"),
                answer => pair(name, answer),
            })
            .collect()
    }

    /// What follows the page's path to open it as it is.
    pub fn address(&self, page: &PagePlan) -> String {
        let mut out = self.said(page);
        out.extend(self.after.iter().map(|(name, value)| pair(name, value)));
        match out.is_empty() {
            true => String::new(),
            false => format!("?{}", out.join("&")),
        }
    }

    /// The address of the rows after those shown, `next` their cursor.
    fn on(&self, page: &PagePlan, name: &str, next: &str) -> String {
        let mut out = self.said(page);
        out.push(pair(name, next));
        format!("?{}", out.join("&"))
    }

    /// The address of the same board with the cards at `only`, in the order
    /// `sort`.
    pub fn board(&self, page: &PagePlan, only: Option<&str>, sort: Option<&str>) -> String {
        let other = Searched {
            answers: self.answers.clone(),
            only: only.map(ToString::to_string),
            sort: sort.map(ToString::to_string),
            after: None,
        };
        // An empty one would be read as the page's own address, query and
        // all.
        format!("?{}", other.said(page).join("&"))
    }

    /// What was picked on a board, by the name its address has it under.
    fn picked(&self) -> impl Iterator<Item = (&'static str, &String)> {
        let only = self.only.iter().map(|only| (ONLY, only));
        only.chain(self.sort.iter().map(|sort| (SORT, sort)))
    }

    /// What was answered, as the page's own form sends it.
    fn said(&self, page: &PagePlan) -> Vec<String> {
        page.find
            .iter()
            .flat_map(|find| &find.fields)
            .map(|asked| (&asked.name, self.answers.get(&asked.name)))
            .filter(|(_, answer)| !answer.is_empty())
            .map(|(name, answer)| pair(name, answer))
            .chain(self.picked().map(|(name, value)| pair(name, value)))
            .collect()
    }
}

/// What a board's address holds of its own. No field an app declares starts
/// with `_`.
const ONLY: &str = "_only";
const SORT: &str = "_sort";

fn flag(page: &PagePlan, name: &str) -> bool {
    let mut fields = page.find.iter().flat_map(|find| &find.fields);
    fields.any(|asked| asked.name == name && asked.asks == jadpo_std::pages::Asks::Flag)
}

fn pair(name: &str, value: &str) -> String {
    format!("{name}={}", percent_encode(value))
}

/// The form a page is searched with.
pub(super) fn find(
    reader: Reader<'_>,
    find: &PageFind,
    searched: &Searched,
    wrong: &[Wrong],
    listed: &Listed,
) -> Option<String> {
    let answers = &searched.answers;
    let mut out = "<form method=\"get\" class=\"find\">".to_string();
    for (name, value) in searched.picked() {
        out.push_str(&super::forms::hidden(name, value));
    }
    for asked in &find.fields {
        let any = find.any.iter().find(|(name, _)| *name == asked.name);
        let any = match any {
            Some((_, words)) => Some(reader.says(words)?),
            None => None,
        };
        out.push_str(&reader.picked("find-", asked, answers, wrong, listed, any)?);
    }
    out.push_str(&format!(
        "<button type=\"submit\" class=\"secondary\">{}</button></form>",
        escape_html(&reader.says(&find.find)?)
    ));
    Some(out)
}

/// A list's rows, each opening its own page, and the way to the rest;
/// `card` is the board's card that holds them.
pub(super) fn rows(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    list: &PageList,
    answered: &serde_json::Value,
    card: Option<Row<'_>>,
) -> Option<String> {
    let rows = match &list.field {
        Some(field) => answered.get(field)?,
        None => answered.get("items").unwrap_or(answered),
    };
    let rows = rows.as_array()?;
    let mut out = String::new();
    if let (true, Some(none)) = (rows.is_empty(), &list.none) {
        out.push_str(&format!(
            "<p class=\"none\">{}</p>",
            escape_html(&reader.says(none)?)
        ));
    } else if !rows.is_empty() {
        out.push_str("<ul class=\"rows\">");
        for (at, sent) in rows.iter().enumerate() {
            let at = match card {
                Some(card) => format!("{}-{at}", card.at),
                None => at.to_string(),
            };
            let item = item(reader, list.item, sent)?;
            let row = Row {
                at: &at,
                item: &item,
                sent,
            };
            out.push_str("<li>");
            if let Some(photo) = &list.photo {
                out.push_str(&photo::drawn(reader, photo, &item, true)?);
            }
            out.push_str(&name(reader, &list.each, list.opens.as_ref(), row, "span")?);
            out.push_str(&facts(reader, &list.facts, &item)?);
            out.push_str(&row_buttons(reader, shown, &list.buttons, row, card)?);
            out.push_str("</li>");
        }
        out.push_str("</ul>");
    }
    out.push_str(&more(reader, shown, list.more.as_ref(), answered)?);
    Some(out)
}

/// One row, read as its route wrote it.
pub(super) fn item(reader: Reader<'_>, codec: CodecId, sent: &serde_json::Value) -> Option<Value> {
    let codecs = reader.app.codecs;
    codecs.read(codec, sent, &Path::default(), &mut Vec::new())
}

/// What `row` is called, a link when it opens a page and in `element` when
/// it doesn't, and the text under that.
pub(super) fn name(
    reader: Reader<'_>,
    each: &PageWords,
    opens: Option<&PageOpens>,
    row: Row<'_>,
    element: &str,
) -> Option<String> {
    let words = |entry| reader.said(entry, row.item);
    let title = escape_html(&words(&each.title)?);
    let mut out = match opens {
        Some(opens) => {
            let to = escape_html(&address(&opens.segments, &opens.from, row.sent)?);
            let link = format!("<a href=\"{to}\">{title}</a>");
            match element {
                "span" => link,
                _ => format!("<{element}>{link}</{element}>"),
            }
        }
        None => format!("<{element}>{title}</{element}>"),
    };
    if let Some(say) = &each.say {
        out.push_str(&format!("<p>{}</p>", escape_html(&words(say)?)));
    }
    Some(out)
}

/// The link to the rows after those `answered` holds.
pub(super) fn more(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    more: Option<&(String, TranslationEntry)>,
    answered: &serde_json::Value,
) -> Option<String> {
    let next = answered.get("next").and_then(|next| next.as_str());
    let Some(((name, words), next)) = more.zip(next) else {
        return Some(String::new());
    };
    Some(format!(
        "<p class=\"more\"><a href=\"{}\" rel=\"next\">{}</a></p>",
        escape_html(&shown.searched.on(shown.page, name, next)),
        escape_html(&reader.says(words)?)
    ))
}

/// A value a row sent, as an address writes it.
pub(super) fn text(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), ToString::to_string)
}

/// A page's address, each placeholder filled from the field of `row` that
/// `from` names, as it was sent.
pub(super) fn address(
    segments: &[PageSegment],
    from: &[(String, String)],
    row: &serde_json::Value,
) -> Option<String> {
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        match segment {
            PageSegment::Fixed(fixed) => out.push_str(fixed),
            PageSegment::Param(name) => {
                let (_, held) = from.iter().find(|(param, _)| param == name)?;
                out.push_str(&percent_encode(&text(row.get(held)?)));
            }
        }
    }
    if out.is_empty() {
        out.push('/');
    }
    Some(out)
}

/// The fields a page shows beside their names; one with nothing in it is
/// left out.
pub(super) fn facts(reader: Reader<'_>, facts: &[PageFact], record: &Value) -> Option<String> {
    let mut out = String::new();
    for fact in facts {
        let value = match field(record, &fact.field)? {
            Value::None => continue,
            Value::Bool(true) => reader.own("page_yes", &[])?,
            Value::Bool(false) => reader.own("page_no", &[])?,
            Value::Variant(at) => {
                called(fact.values.as_ref()?, &at.name, reader.locale, reader.plan)?
            }
            value => reader.shows(value)?,
        };
        out.push_str(&format!(
            "<div><dt>{}</dt><dd>{}</dd></div>",
            escape_html(&reader.says(&fact.label)?),
            escape_html(&value)
        ));
    }
    Some(match out.is_empty() {
        true => out,
        false => format!("<dl class=\"facts\">{out}</dl>"),
    })
}

/// The other pages `page` leads to: those that look like buttons first,
/// unless it is `empty`, when there is nothing yet to go on with.
pub(super) fn links(reader: Reader<'_>, page: &PagePlan, empty: bool) -> Option<String> {
    let (buttons, links) = link_parts(reader, page, empty)?;
    Some(buttons + &links)
}

/// Those that look like buttons, and the rest.
pub(super) fn link_parts(
    reader: Reader<'_>,
    page: &PagePlan,
    empty: bool,
) -> Option<(String, String)> {
    let (mut buttons, mut links) = (String::new(), String::new());
    for link in &page.links {
        let to = escape_html(&link.to);
        let words = escape_html(&reader.says(&link.words)?);
        match link.primary.filter(|_| !empty) {
            Some(primary) => {
                let look = if primary { "primary" } else { "secondary" };
                buttons.push_str(&format!("<a class=\"{look}\" href=\"{to}\">{words}</a>"));
            }
            None => links.push_str(&format!("<li><a href=\"{to}\">{words}</a></li>")),
        }
    }
    if !buttons.is_empty() {
        buttons = format!("<div class=\"buttons\">{buttons}</div>");
    }
    if !links.is_empty() {
        links = format!("<ul class=\"links\">{links}</ul>");
    }
    Some((buttons, links))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_address_holds_only_what_the_row_says() {
        let segments = [
            PageSegment::Fixed("styles".into()),
            PageSegment::Param("style_id".into()),
        ];
        let from = [("style_id".to_string(), "id".to_string())];
        let row = serde_json::json!({ "id": "a/../b?c" });
        assert_eq!(
            address(&segments, &from, &row).as_deref(),
            Some("/styles/a%2F..%2Fb%3Fc")
        );
        assert_eq!(address(&segments, &from, &serde_json::json!({})), None);
        assert_eq!(address(&[], &[], &row).as_deref(), Some("/"));
    }
}
