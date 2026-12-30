//! The picture a page shows of a record (area 22, "Photos"): the `File` its
//! route returned, by the link the route gave, and what its words say it
//! shows.

use jadpo_std::email::escape_html;
use jadpo_std::files::{DOWNLOADS, shown_inline};
use jadpo_std::pages::PagePhoto;
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::field;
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
        return Some(match one_of_many {
            true => "<span class=\"photo\"></span>".to_string(),
            false => String::new(),
        });
    };
    let shows = reader.said(&photo.words, record)?;
    Some(format!(
        "<img class=\"photo\" src=\"{}\" alt=\"{}\" decoding=\"async\" data-file=\"{file}\">",
        escape_html(url),
        escape_html(&shows)
    ))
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
