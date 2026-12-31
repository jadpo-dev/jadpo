//! What a board draws (area 22, "Boards"; chunk PG9): how many cards there
//! are at each stage, the orders they can be put in, and the cards. Which
//! are shown, and in what order, is in the page's address, so two people can
//! keep two views of one board open, and nothing here needs a script.

use jadpo_std::email::escape_html;
use jadpo_std::pages::{PageBoard, PageCounts};
use jadpo_value::Value;

use super::forms::Reader;
use super::listing;
use super::pages::{CARD, Row, Shown, after, called, field, row_buttons};
use super::photo;

/// The cards of `board`, whose route `answered`.
pub(super) fn drawn(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    board: &PageBoard,
    answered: &serde_json::Value,
) -> Option<String> {
    let sent = listing::items(answered)?;
    let mut every = sent
        .iter()
        .map(|sent| Some((listing::item(reader, board.item, sent)?, sent)))
        .collect::<Option<Vec<_>>>()?;
    let mut out = String::new();
    let only = shown.searched.only.as_deref();
    if let Some(count) = &board.count {
        out.push_str(&counts(reader, shown, count, &every)?);
        if let Some(only) = only {
            every.retain(|(card, _)| at(card, &count.field) == Some(only));
        }
    }
    out.push_str(&listing::sorts(reader, shown)?);
    if every.is_empty() {
        out.push_str(&listing::none(reader, &board.none)?);
    } else {
        out.push_str("<ul class=\"board\">");
        for (place, (item, sent)) in every.iter().enumerate() {
            let place = place.to_string();
            out.push_str(&card(reader, shown, board, (&place, item, sent))?);
        }
        out.push_str("</ul>");
    }
    out.push_str(&listing::more(
        reader,
        shown,
        board.more.as_ref(),
        answered,
    )?);
    Some(out)
}

/// One card, at `place`.
fn card(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    board: &PageBoard,
    (place, item, sent): (&str, &Value, &serde_json::Value),
) -> Option<String> {
    let row = Row {
        at: place,
        item,
        sent,
    };
    let drawn = board.card_drawn.as_ref().map(|card| (card, shown.cards));
    // A template writes its own heading around what it is called.
    let heading = match drawn {
        Some((card, cards)) if cards.has(card, sent) => "span",
        _ => "h2",
    };
    let pieces = [
        (
            "photo",
            match &board.photo {
                Some(photo) => photo::drawn(reader, photo, item, true)?,
                None => String::new(),
            },
        ),
        (
            "name",
            listing::name(
                reader,
                &board.card,
                board.opens.as_ref(),
                row,
                (heading, !board.buttons.is_empty()),
            )?,
        ),
        ("say", listing::say(reader, &board.card, item)?),
        (
            "facts",
            listing::facts(reader, &board.facts, item, Some(shown.cards))?,
        ),
        (
            "rows",
            match &board.rows {
                Some(rows) => listing::rows(reader, shown, rows, sent, Some(row))?,
                None => String::new(),
            },
        ),
        (
            "buttons",
            row_buttons(reader, shown, &board.buttons, row, None)?,
        ),
    ];
    let ahead = after(shown, &board.buttons, CARD, row, row, &|shown, sent| {
        let item = listing::item(reader, board.item, sent)?;
        card(reader, shown, board, (place, &item, sent))
    })?;
    Some(listing::one(drawn, sent, false, &pieces, &ahead))
}

/// The value of the enum `card` holds in `name`.
fn at<'c>(card: &'c Value, name: &str) -> Option<&'c str> {
    match field(card, name)? {
        Value::Variant(at) => Some(&at.name),
        _ => None,
    }
}

/// How many cards there are, and how many at each value, each a link to
/// those alone.
fn counts(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    count: &PageCounts,
    every: &[(Value, &serde_json::Value)],
) -> Option<String> {
    let searched = shown.searched;
    let mut out = "<ul class=\"counts\">".to_string();
    let mut one = |only: Option<&str>, words: &str, many: usize| {
        let many = reader.shows(&Value::Int(i64::try_from(many).ok()?))?;
        out.push_str(&format!(
            "<li><a href=\"{}\"{}>{} <span>{}</span></a></li>",
            escape_html(&searched.board(shown.page, only, searched.sort.as_deref())),
            listing::current(searched.only.as_deref() == only),
            escape_html(words),
            escape_html(&many)
        ));
        Some(())
    };
    one(None, &reader.says(&count.all)?, every.len())?;
    for value in &count.values {
        let many = every
            .iter()
            .filter(|(card, _)| at(card, &count.field) == Some(value.as_str()))
            .count();
        let words = called(&count.words, value, reader.locale, reader.plan)?;
        one(Some(value), &words, many)?;
    }
    out.push_str("</ul>");
    Some(out)
}
