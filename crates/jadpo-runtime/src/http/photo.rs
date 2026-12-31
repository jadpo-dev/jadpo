//! The picture a page shows of a record (area 22, "Photos"): the `File` its
//! route returned, by the link the route gave, and what its words say it
//! shows.

use jadpo_std::email::escape_html;
use jadpo_std::files::{DOWNLOADS, shown_inline};
use jadpo_std::pages::{PagePhoto, PagePhotos};
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{Card, field};
use super::parts::Shot;
use super::signed::unbase64url;

/// `record`'s picture. When it has none, or its file isn't one a browser
/// draws, nothing, or an empty place where `one_of_many` are lined up.
///
/// It is loaded at once, never as someone scrolls to it: its link may have
/// expired by then.
#[allow(clippy::option_option)]
pub(super) fn of(
    reader: Reader<'_>,
    photo: &PagePhoto,
    record: &Value,
    one_of_many: bool,
) -> Option<Option<Shot>> {
    let Some((url, file)) = picture(field(record, &photo.field)?) else {
        // Their name is beside it, so nobody needs the letters read out.
        let letters = match photo.person {
            true => initials(&whose(reader, photo, record)?),
            false => String::new(),
        };
        return Some(match letters.is_empty() {
            false => Some(Shot::Letters(letters)),
            true => one_of_many.then_some(Shot::Space),
        });
    };
    Some(Some(Shot::Photo {
        url: url.to_string(),
        shows: reader.said(&photo.words, record)?,
        file,
        person: photo.person,
    }))
}

/// The same where many are lined up, for a list that shows one.
#[allow(clippy::option_option)]
pub(super) fn of_many(
    reader: Reader<'_>,
    photo: Option<&PagePhoto>,
    record: &Value,
) -> Option<Option<Shot>> {
    match photo {
        Some(photo) => of(reader, photo, record, true),
        None => Some(None),
    }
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

/// Those `more` lists after the page's own picture.
pub(super) fn rest(reader: Reader<'_>, more: &PagePhotos, record: &Value) -> Option<Vec<Shot>> {
    let Value::List(rest) = field(record, &more.field)? else {
        return None;
    };
    let shots = rest
        .iter()
        .map(|one| of(reader, &more.photo, one, false))
        .collect::<Option<Vec<_>>>()?;
    Some(shots.into_iter().flatten().collect())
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
