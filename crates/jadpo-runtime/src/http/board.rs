//! What a board draws (area 22, "Boards"; chunk PG9): how many cards there
//! are at each stage, the orders they can be put in, and the cards. Which
//! are shown, and in what order, is in the page's address, so two people can
//! keep two views of one board open, and nothing here needs a script.

use jadpo_std::pages::{PageBoard, PageCounts};
use jadpo_value::Value;

use super::forms::Reader;
use super::pages::{CARD, Row, Shown, after, called, field, row_buttons};
use super::parts::{self, Count, Part};
use super::{listing, map, photo};

/// The cards of `board`, whose route `answered`.
pub(super) fn of<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    board: &'p PageBoard,
    answered: &serde_json::Value,
) -> Option<Vec<Part<'p>>> {
    let sent = listing::items(answered)?;
    let mut every = sent
        .iter()
        .map(|sent| Some((listing::item(reader, board.item, sent)?, sent)))
        .collect::<Option<Vec<_>>>()?;
    let mut out = Vec::new();
    let only = shown.searched.only.as_deref();
    if let Some(count) = &board.count {
        out.push(Part::Counts(counts(reader, shown, count, &every)?));
        if let Some(only) = only {
            every.retain(|(card, _)| at(card, &count.field) == Some(only));
        }
    }
    out.extend(listing::sorts(reader, shown)?);
    if every.is_empty() {
        out.push(Part::Nothing(reader.says(&board.none)?));
    } else {
        if let Some(held) = &board.map {
            let called = (&board.card.title, board.opens.as_ref());
            out.extend(map::of_rows(reader, held, called, &every)?.map(Part::Map));
        }
        let cards = every.iter().enumerate().map(|(place, (item, sent))| {
            let place = place.to_string();
            card(reader, shown, board, (&place, item, sent))
        });
        out.push(Part::Board(cards.collect::<Option<_>>()?));
    }
    out.extend(listing::more(reader, shown, board.more.as_ref(), answered)?);
    Some(out)
}

/// One card, at `place`.
fn card<'p>(
    reader: Reader<'_>,
    shown: &Shown<'p>,
    board: &'p PageBoard,
    (place, item, sent): (&str, &Value, &serde_json::Value),
) -> Option<parts::Row<'p>> {
    let row = Row {
        at: place,
        item,
        sent,
    };
    let drawn = shown.cards.of_record(board.card_drawn.as_ref(), sent);
    let mut name = listing::name(
        reader,
        &board.card,
        board.opens.as_ref(),
        row,
        !board.buttons.is_empty(),
    )?;
    // A template writes its own heading around what it is called.
    name.heading = drawn.is_none();
    let rows = match &board.rows {
        Some(rows) => {
            let more = listing::more(reader, shown, rows.more.as_ref(), sent)?;
            let laid = listing::of_card(reader, shown, rows, sent, row)?;
            Some((laid, more.map(Box::new)))
        }
        None => None,
    };
    Some(parts::Row {
        at: place.to_string(),
        own: false,
        photo: photo::of_many(reader, board.photo.as_ref(), item)?,
        name,
        say: listing::say(reader, &board.card, item)?,
        price: None,
        facts: listing::facts(reader, &board.facts, item, Some(shown.cards))?,
        cells: Vec::new(),
        rows,
        buttons: row_buttons(reader, shown, &board.buttons, row, None)?,
        drawn,
        after: after(shown, &board.buttons, CARD, row, row, &|shown, sent| {
            let item = listing::item(reader, board.item, sent)?;
            card(reader, shown, board, (place, &item, sent))
        })?,
    })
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
) -> Option<Vec<Count>> {
    let searched = shown.searched;
    let one = |only: Option<&str>, words: String, many: usize| {
        Some(Count {
            to: searched.board(shown.page, only, searched.sort.as_deref()),
            here: searched.only.as_deref() == only,
            words,
            many: reader.shows(&Value::Int(i64::try_from(many).ok()?))?,
        })
    };
    let mut out = vec![one(None, reader.says(&count.all)?, every.len())?];
    for value in &count.values {
        let many = every
            .iter()
            .filter(|(card, _)| at(card, &count.field) == Some(value.as_str()))
            .count();
        let words = called(&count.words, value, reader.locale, reader.plan)?;
        out.push(one(Some(value), words, many)?);
    }
    Some(out)
}
