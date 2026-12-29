//! What a general page draws besides its words (area 22, "General pages";
//! chunk PG7): what it is searched by, the rows of its list, and the pages
//! it leads to. Everything someone searched by is in the page's address, so
//! it can be shared, kept and gone back to, and all of it is links and a
//! form, which need no script.

use jadpo_std::email::escape_html;
use jadpo_std::pages::{PageFact, PageFind, PageList, PagePlan, PageSegment};
use jadpo_value::Value;
use jadpo_value::json::Path;

use super::forms::{Answers, Listed, Reader, Wrong};
use super::pages::{Shown, called, field, row_buttons, said};
use super::{Request, percent_encode};

/// What `request`'s address says `page` is searched by, and where in the
/// list it starts. Anything else there, such as what a mail program adds to
/// a link, is nobody's mistake to be told of.
pub(super) struct Searched {
    pub answers: Answers,
    after: Option<(String, String)>,
}

impl Searched {
    pub fn of(page: &PagePlan, request: &Request) -> Searched {
        let sent = super::pages::pairs(request.query.as_deref().unwrap_or_default());
        let fields = page.find.iter().flat_map(|find| &find.fields);
        let more = page.list.as_ref().and_then(|list| list.more.as_ref());
        Searched {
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

    /// What was answered, as the page's own form sends it.
    fn said(&self, page: &PagePlan) -> Vec<String> {
        page.find
            .iter()
            .flat_map(|find| &find.fields)
            .map(|asked| (&asked.name, self.answers.get(&asked.name)))
            .filter(|(_, answer)| !answer.is_empty())
            .map(|(name, answer)| pair(name, answer))
            .collect()
    }
}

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
    answers: &Answers,
    wrong: &[Wrong],
    listed: &Listed,
) -> Option<String> {
    let mut out = "<form method=\"get\" class=\"find\">".to_string();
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

/// A list's rows, each opening its own page, and the way to the rest.
pub(super) fn rows(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    list: &PageList,
    answered: &serde_json::Value,
) -> Option<String> {
    let rows = match &list.field {
        Some(field) => answered.get(field)?,
        None => answered.get("items").unwrap_or(answered),
    };
    let rows = rows.as_array()?;
    let mut out = String::new();
    if rows.is_empty() {
        out.push_str(&format!(
            "<p class=\"none\">{}</p>",
            escape_html(&reader.says(&list.none)?)
        ));
    } else {
        out.push_str("<ul class=\"rows\">");
        for (at, row) in rows.iter().enumerate() {
            let item = reader
                .app
                .codecs
                .read(list.item, row, &Path::default(), &mut Vec::new())?;
            let words = |entry| said(entry, &item, reader.locale, reader.plan).ok();
            let title = escape_html(&words(&list.each.title)?);
            out.push_str("<li>");
            match &list.opens {
                Some(opens) => {
                    let to = escape_html(&address(&opens.segments, &opens.from, row)?);
                    out.push_str(&format!("<a href=\"{to}\">{title}</a>"));
                }
                None => out.push_str(&format!("<span>{title}</span>")),
            }
            if let Some(say) = &list.each.say {
                out.push_str(&format!("<p>{}</p>", escape_html(&words(say)?)));
            }
            out.push_str(&row_buttons(reader, shown, list, at, &item, row)?);
            out.push_str("</li>");
        }
        out.push_str("</ul>");
    }
    if let Some((name, words)) = &list.more
        && let Some(next) = answered.get("next").and_then(|next| next.as_str())
    {
        out.push_str(&format!(
            "<p class=\"more\"><a href=\"{}\" rel=\"next\">{}</a></p>",
            escape_html(&shown.searched.on(shown.page, name, next)),
            escape_html(&reader.says(words)?)
        ));
    }
    Some(out)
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

/// The app's other pages this one leads to.
pub(super) fn links(reader: Reader<'_>, page: &PagePlan) -> Option<String> {
    if page.links.is_empty() {
        return Some(String::new());
    }
    let mut out = "<ul class=\"links\">".to_string();
    for (words, path) in &page.links {
        out.push_str(&format!(
            "<li><a href=\"{}\">{}</a></li>",
            escape_html(path),
            escape_html(&reader.says(words)?)
        ));
    }
    out.push_str("</ul>");
    Some(out)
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
