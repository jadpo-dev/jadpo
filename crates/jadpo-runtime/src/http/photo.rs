//! The picture a page shows of a record (area 22, "Photos"): the `File` its
//! route returned, by the link the route gave, and what its words say it
//! shows.

use jadpo_std::email::escape_html;
use jadpo_std::files::{DOWNLOADS, shown_inline};
use jadpo_std::pages::{PagePhoto, PagePhotos};
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{Card, field};
use super::signed::unbase64url;

/// `record`'s picture. When it has none, or its file isn't one a browser
/// draws, nothing, or an empty place where `one_of_many` are lined up.
///
/// It is loaded at once, never as someone scrolls to it: its link may have
/// expired by then.
pub(super) fn drawn(
    reader: Reader<'_>,
    photo: &PagePhoto,
    record: &Value,
    one_of_many: bool,
) -> Option<String> {
    let Some((url, file)) = picture(field(record, &photo.field)?) else {
        // Their name is beside it, so nobody needs the letters read out.
        let letters = match photo.person {
            true => initials(&whose(reader, photo, record)?),
            false => String::new(),
        };
        if !letters.is_empty() {
            return Some(format!(
                "<span class=\"photo person\" aria-hidden=\"true\">{}</span>",
                escape_html(&letters)
            ));
        }
        return Some(match one_of_many {
            true => "<span class=\"photo\"></span>".to_string(),
            false => String::new(),
        });
    };
    let shows = reader.said(&photo.words, record)?;
    Some(format!(
        "<img class=\"photo{}\" src=\"{}\" alt=\"{}\" decoding=\"async\" data-file=\"{file}\">",
        if photo.person { " person" } else { "" },
        escape_html(url),
        escape_html(&shows)
    ))
}

/// Whose picture it is: what its words write of `record`, without what they
/// say around it.
fn whose(reader: Reader<'_>, photo: &PagePhoto, record: &Value) -> Option<String> {
    let mut out = Vec::new();
    for param in &photo.words.params {
        match field(record, &param.name)? {
            Value::None => {}
            value => out.push(reader.shows(value)?),
        }
    }
    Some(out.join(" "))
}

/// What stands in for the picture of someone called `name`: the first
/// letters of their first and last names.
fn initials(name: &str) -> String {
    let mut firsts = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|held| held.is_alphanumeric()));
    let first = firsts.next();
    let last = firsts.next_back();
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
}

/// `lead`, the picture drawn already, and those `more` lists after it, in a
/// strip that is moved along by hand or by the small ones under it. `title`
/// is what the page is called, escaped. `lead` alone when there are no more.
pub(super) fn several(
    reader: Reader<'_>,
    more: &PagePhotos,
    record: &Value,
    lead: String,
    title: &str,
) -> Option<String> {
    let Value::List(rest) = field(record, &more.field)? else {
        return None;
    };
    let mut all = vec![lead];
    for one in rest.iter() {
        all.push(drawn(reader, &more.photo, one, false)?);
    }
    all.retain(|photo| !photo.is_empty());
    if all.len() < 2 {
        return Some(all.concat());
    }
    let (mut strip, mut small) = (String::new(), String::new());
    for (at, photo) in (1..).zip(&all) {
        strip.push_str(&format!("<div id=\"photo-{at}\">{photo}</div>"));
        small.push_str(&format!("<li><a href=\"#photo-{at}\">{photo}</a></li>"));
    }
    Some(format!(
        "<div class=\"photos\"><div id=\"photos\" role=\"region\" aria-label=\"{title}\" tabindex=\"0\">{strip}</div><ul>{small}</ul></div>"
    ))
}

/// The same picture for a card of the page, which is drawn long after the
/// link to it has ended: it is at `address`, which finds a new one.
pub(super) fn card(
    reader: Reader<'_>,
    photo: &PagePhoto,
    record: &Value,
    address: &str,
) -> Option<Option<Card>> {
    if picture(field(record, &photo.field)?).is_none() {
        return Some(None);
    }
    Some(Some(Card {
        address: escape_html(address),
        shows: escape_html(&reader.said(&photo.words, record)?),
        size: None,
    }))
}

/// The link of `record`'s picture, as `photo` names it.
pub(super) fn link<'v>(photo: &PagePhoto, record: &'v Value) -> Option<&'v str> {
    Some(picture(field(record, &photo.field)?)?.0)
}

/// The link of `file`, and which file it is: each link to one is different,
/// and the page's script keeps a picture it already has.
fn picture(file: &Value) -> Option<(&str, String)> {
    let Value::Record(link) = file else {
        return None;
    };
    crate::files::media_type(link.get("type")?).filter(|media| shown_inline(media))?;
    let Some(Value::Text(url)) = link.get("url") else {
        return None;
    };
    let which = own(url).unwrap_or_else(|| url.split('?').next().unwrap_or(url).to_string());
    let which = blake3::hash(which.as_bytes()).to_hex();
    Some((url, which.as_str().get(..16)?.to_string()))
}

/// The file a link of the app's own names ([`super::downloads`]).
fn own(url: &str) -> Option<String> {
    let link = url.strip_prefix('/')?.strip_prefix(DOWNLOADS)?;
    let payload = link.rsplit('/').next()?.split('.').next()?;
    let said: serde_json::Value = serde_json::from_slice(&unbase64url(payload)?).ok()?;
    Some(said.get("k")?.as_str()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_are_of_the_first_and_last_names() {
        for (name, wanted) in [
            ("Ann Mary Lee", "AL"),
            ("ann", "A"),
            ("  (Jo) de Souza ", "JS"),
            ("李 小龙", "李小"),
            ("", ""),
            ("…", ""),
        ] {
            assert_eq!(initials(name), wanted, "{name}");
        }
    }
}
