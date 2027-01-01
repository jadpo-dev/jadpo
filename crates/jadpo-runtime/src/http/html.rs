//! A page's parts as HTML (area 22, "Drawing pages"). What a page says is
//! decided before this, in `parts.rs`, and everything it says is escaped
//! here and nowhere else.

use std::fmt::Write as _;

use jadpo_std::pages::{BESIDE, ButtonLook, PageLayout, PageRows, PageTone};

use super::cards::{filled, in_columns};
use super::forms::{ADD, AGREED, BACK, CHANGE, GO, NEXT, REMOVE, SEND, STEP};
use super::pages::{Body, PRESS, REFUSED_HERE};
use super::parts::{
    After, Asked, At, Basket, Been, Button, Buttons, Choice, Column, Count, Fact, File, Find, Form,
    Held, Image, Kind, Line, Link, Map, Name, Order, Page, Part, Picture, Place, Price, Question,
    Room, Row, Rows, Said, Script, Section, Shot, Table, Waiting,
};
use super::{chart, map};

/// Writes each piece to the end of `out`.
macro_rules! put {
    ($out:expr, $($piece:expr),+ $(,)?) => {{
        $($crate::http::html::Piece::add(&$piece, $out);)+
    }};
}
pub(super) use put;

/// What `put!` writes.
pub(super) trait Piece {
    fn add(&self, out: &mut String);
}

impl Piece for &str {
    fn add(&self, out: &mut String) {
        out.push_str(self);
    }
}

impl Piece for String {
    fn add(&self, out: &mut String) {
        out.push_str(self);
    }
}

macro_rules! number {
    ($($ty:ty),+) => {
        $(impl Piece for $ty {
            fn add(&self, out: &mut String) {
                // A string takes whatever is written to it.
                let _ = write!(out, "{self}");
            }
        })+
    };
}
number!(usize, u32, u64, i64);

/// Text, escaped.
pub(super) struct Esc<T>(pub T);

impl<T: AsRef<str>> Piece for Esc<T> {
    fn add(&self, out: &mut String) {
        let text = self.0.as_ref();
        let mut from = 0;
        // Each is one byte, so what is between them is whole characters.
        for (at, byte) in text.bytes().enumerate() {
            let as_text = match byte {
                b'&' => "&amp;",
                b'<' => "&lt;",
                b'>' => "&gt;",
                b'"' => "&quot;",
                b'\'' => "&#39;",
                _ => continue,
            };
            out.push_str(text.get(from..at).unwrap_or_default());
            out.push_str(as_text);
            from = at + 1;
        }
        out.push_str(text.get(from..).unwrap_or_default());
    }
}

/// `yes` when it `is` so.
fn when(is: bool, yes: &'static str) -> &'static str {
    if is { yes } else { "" }
}

/// What `write` writes, by itself.
pub(super) fn drawn(write: impl FnOnce(&mut String)) -> String {
    let mut out = String::new();
    write(&mut out);
    out
}

/// What comes before the title of a page with a picture: the title is in the
/// same part as the picture beside it, which ends it.
const FRONT: &str = "<div class=\"front\"><div>";

/// What ends a question asked as several choices.
const FIELDSET_END: &str = "</fieldset>";

/// `page`, drawn.
pub(super) fn body(page: Page<'_>) -> Body {
    let mut above = drawn(|out| parts(out, &page.above));
    if page
        .inside
        .iter()
        .any(|part| matches!(part, Part::Beside(_)))
    {
        above.push_str(FRONT);
    }
    let escaped = |text: &String| drawn(|out| put!(out, Esc(text)));
    Body {
        about: escaped(&page.about),
        above,
        title: escaped(&page.title),
        inside: drawn(|out| {
            parts(out, &page.inside);
            for (press, after) in &page.after {
                then(out, press, |out| {
                    put!(out, "<h1>", Esc(&after.title), "</h1>");
                    parts(out, &after.inside);
                });
            }
        }),
        card: page.card,
        main: scripted(&page.script),
        data: None,
    }
}

/// What a page with something for its script to do says on its `main`: its
/// buttons are sent without leaving it, so it goes on listening where it
/// hears of changes and holds the presses it has kept.
fn scripted(script: &Script) -> String {
    drawn(|out| {
        if script.presses {
            out.push_str(" data-press");
            if let Some(token) = &script.csrf {
                put!(out, " data-csrf=\"", Esc(token), "\"");
            }
        }
        if let Some(address) = &script.live {
            put!(out, " data-start=\"live\" data-live=\"", Esc(address), "\"");
        }
    })
}

fn parts(out: &mut String, all: &[Part<'_>]) {
    for one in all {
        part(out, one);
    }
}

fn part(out: &mut String, part: &Part<'_>) {
    match part {
        Part::Alert(why) => {
            put!(
                out,
                "<p class=\"refused\" role=\"alert\">",
                Esc(why),
                "</p>"
            );
        }
        Part::Step { says, at, of } => put!(
            out,
            "<p class=\"step\">",
            Esc(says),
            "</p><progress value=\"",
            *at,
            "\" max=\"",
            *of,
            "\" aria-hidden=\"true\"></progress>"
        ),
        Part::Say(words) => put!(out, "<p>", Esc(words), "</p>"),
        Part::Text(words) => paragraphs(out, words),
        Part::Nothing(words) => nothing(out, words),
        Part::Found(words) => put!(out, "<p class=\"found\">", Esc(words), "</p>"),
        Part::Price(held) => price(out, held),
        Part::Photos {
            title,
            own,
            follows,
            more,
        } => photos(out, title, own.as_ref(), follows.as_ref(), more),
        Part::Picture(held) => picture(out, held),
        Part::Beside(held) => {
            out.push_str("</div>");
            picture(out, held);
            out.push_str("</div>");
        }
        Part::Map(held) => map_of(out, held),
        Part::Find(held) => find(out, held),
        Part::Chart(held) => chart::drawn(out, held),
        Part::Sorts { label, orders } => sorts(out, label, orders),
        Part::Counts(held) => counts(out, held),
        Part::Rows(held) => rows(out, held),
        Part::Table(held) => table(out, held),
        Part::Board(cards) => {
            out.push_str("<ul class=\"board\">");
            cards.iter().for_each(|card| row(out, card));
            out.push_str("</ul>");
        }
        Part::More { to, words } => put!(
            out,
            "<p class=\"more\"><a href=\"",
            Esc(to),
            "\" rel=\"next\">",
            Esc(words),
            "</a></p>"
        ),
        Part::Own(own) => out.push_str(&own.html),
        Part::Facts(held) => facts(out, held),
        Part::Folded {
            layout,
            headed,
            parts,
        } => folded(out, *layout, *headed, parts),
        Part::Section(held) => section(out, held),
        Part::Buttons(held) => buttons(out, held),
        Part::Timeline { title, stages } => timeline(out, title, stages),
        Part::LinkButtons(held) => link_buttons(out, held),
        Part::Links(held) => links(out, held),
        Part::Form(held) => form(out, held),
    }
}

/// `text`, a paragraph for each of its lines.
fn paragraphs(out: &mut String, text: &str) {
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        put!(out, "<p>", Esc(line), "</p>");
    }
}

fn nothing(out: &mut String, words: &str) {
    put!(out, "<p class=\"none\">", Esc(words), "</p>");
}

fn price(out: &mut String, held: &Price<'_>) {
    let now = |out: &mut String| put!(out, Esc(&held.now));
    let was = |out: &mut String| {
        if let Some(was) = &held.was {
            put!(out, "<s>", Esc(was), "</s>");
        }
    };
    if let Some(own) = &held.drawn {
        put!(out, "<div class=\"cost ", own.card.class, "\">");
        filled(
            out,
            &own.html,
            &own.card.pieces,
            &|out, piece| match piece {
                "now" => now(out),
                "was" => was(out),
                _ => {}
            },
        );
        out.push_str("</div>");
        return;
    }
    out.push_str("<p class=\"cost\">");
    now(out);
    if held.was.is_some() {
        out.push(' ');
    }
    was(out);
    out.push_str("</p>");
}

fn shot(out: &mut String, shot: Option<&Shot>) {
    match shot {
        Some(Shot::Photo {
            url,
            shows,
            file,
            person,
        }) => put!(
            out,
            "<img class=\"photo",
            when(*person, " person"),
            "\" src=\"",
            Esc(url),
            "\" alt=\"",
            Esc(shows),
            "\" decoding=\"async\" data-file=\"",
            *file,
            "\">"
        ),
        Some(Shot::Letters(letters)) => put!(
            out,
            "<span class=\"photo person\" aria-hidden=\"true\">",
            Esc(letters),
            "</span>"
        ),
        Some(Shot::Space) => out.push_str("<span class=\"photo\"></span>"),
        None => {}
    }
}

/// The page's own picture, and those `more` after it, in a strip that is
/// moved along by hand or by the small ones under it. The page's script puts
/// one of what `follows` in place of the other as they choose, so it has
/// both.
fn photos(
    out: &mut String,
    title: &str,
    own: Option<&Shot>,
    follows: Option<&(String, Option<Shot>)>,
    more: &[Shot],
) {
    let lead = drawn(|out| match follows {
        Some((answer, chosen)) => {
            put!(out, "<div data-follows=\"", Esc(answer), "\">");
            shot(out, chosen.as_ref().or(own));
            out.push_str("<template>");
            shot(out, own);
            out.push_str("</template></div>");
        }
        None => shot(out, own),
    });
    let mut all = vec![lead];
    all.extend(more.iter().map(|one| drawn(|out| shot(out, Some(one)))));
    all.retain(|photo| !photo.is_empty());
    if all.len() < 2 {
        all.iter().for_each(|photo| out.push_str(photo));
        return;
    }
    put!(
        out,
        "<div class=\"photos\"><div id=\"photos\" role=\"region\" aria-label=\"",
        Esc(title),
        "\" tabindex=\"0\">"
    );
    for (at, photo) in (1usize..).zip(&all) {
        put!(out, "<div id=\"photo-", at, "\">", *photo, "</div>");
    }
    out.push_str("</div><ul>");
    for (at, photo) in (1usize..).zip(&all) {
        put!(out, "<li><a href=\"#photo-", at, "\">", *photo, "</a></li>");
    }
    out.push_str("</ul></div>");
}

/// One of the app's own pictures, whose size is said so that nothing moves
/// as it arrives. The first on a page is asked for before the rest, which
/// wait until someone is near them.
fn picture(out: &mut String, held: &Picture<'_>) {
    out.push_str("<picture>");
    if let Some(Image {
        path,
        width,
        height,
    }) = &held.phone
    {
        put!(
            out,
            "<source media=\"(max-width:40rem)\" srcset=\"",
            *path,
            "\" width=\"",
            *width,
            "\" height=\"",
            *height,
            "\">"
        );
    }
    put!(
        out,
        "<img class=\"picture\" src=\"",
        held.file.path,
        "\" width=\"",
        held.file.width,
        "\" height=\"",
        held.file.height,
        "\" alt=\"",
        Esc(&held.shows),
        "\" ",
        match held.first {
            true => "fetchpriority=\"high\"",
            false => "loading=\"lazy\"",
        },
        " decoding=\"async\"></picture>"
    );
}

/// Each place as a link, which is all there is without JavaScript, and the
/// script that draws them on a map in their place.
fn map_of(out: &mut String, held: &Map) {
    let link = |out: &mut String, place: &Place| {
        let Place {
            called,
            elsewhere,
            latitude,
            longitude,
            to,
        } = place;
        put!(
            out,
            "<a href=\"",
            Esc(elsewhere),
            "\" rel=\"noreferrer\" data-at=\"",
            *longitude,
            ",",
            *latitude,
            "\""
        );
        if let Some(to) = to {
            put!(out, " data-to=\"", Esc(to), "\"");
        }
        put!(out, ">", Esc(called), "</a>");
    };
    put!(
        out,
        "<div class=\"map\" data-start=\"map\" data-given=\"",
        Esc(&held.given),
        "\">"
    );
    match &held.called {
        Some(called) => {
            put!(out, "<p>", Esc(called), "</p><ul>");
            for place in &held.places {
                out.push_str("<li>");
                link(out, place);
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        }
        None => held.places.iter().for_each(|place| link(out, place)),
    }
    match &held.credit {
        None => put!(out, "<small lang=\"en\" hidden>", map::CREDIT),
        Some(links) => {
            out.push_str("<small hidden>");
            for (at, (words, to)) in links.iter().enumerate() {
                put!(
                    out,
                    if at == 0 { "" } else { " " },
                    "<a href=\"",
                    Esc(to),
                    "\" rel=\"noreferrer\">",
                    Esc(words),
                    "</a>"
                );
            }
        }
    }
    out.push_str("</small></div>");
}

/// The form a page is searched with.
fn find(out: &mut String, held: &Find) {
    // On a narrow screen many would push what is listed out of sight, so
    // they fold away there, unless one of them needs putting right.
    if let Some((filters, used)) = &held.filters {
        put!(
            out,
            "<details class=\"filters\"",
            when(held.wrong, " open"),
            "><summary>",
            Esc(filters)
        );
        if *used > 0 {
            put!(out, " <span>(", *used, ")</span>");
        }
        out.push_str("</summary>");
    }
    out.push_str("<form method=\"get\" class=\"find\">");
    for (name, value) in &held.picked {
        hidden(out, name, value);
    }
    held.asks.iter().for_each(|asked| question(out, asked));
    put!(
        out,
        "<button type=\"submit\" class=\"secondary\">",
        Esc(&held.words),
        "</button></form>"
    );
    if held.filters.is_some() {
        out.push_str("</details>");
    }
}

/// Says that a link leads to what is shown already.
fn current(is: bool) -> &'static str {
    when(is, " aria-current=\"true\"")
}

fn sorts(out: &mut String, label: &str, orders: &[Order]) {
    put!(out, "<p class=\"sorts\"><span>", Esc(label), "</span>");
    for order in orders {
        put!(
            out,
            " <a",
            // A table's own heading sorts by it, where there is room for one.
            when(order.headed, " data-headed"),
            " href=\"",
            Esc(&order.to),
            "\"",
            current(order.here),
            ">",
            Esc(&order.words),
            "</a>"
        );
    }
    out.push_str("</p>");
}

fn counts(out: &mut String, held: &[Count]) {
    out.push_str("<ul class=\"counts\">");
    for count in held {
        put!(
            out,
            "<li><a href=\"",
            Esc(&count.to),
            "\"",
            current(count.here),
            ">",
            Esc(&count.words),
            " <span>",
            Esc(&count.many),
            "</span></a></li>"
        );
    }
    out.push_str("</ul>");
}

pub(super) fn rows(out: &mut String, held: &Rows<'_>) {
    if held.rows.is_empty() {
        if let Some(words) = &held.none {
            nothing(out, words);
        }
        return;
    }
    out.push_str(match held.laid_out {
        None => "<ul class=\"rows\">",
        Some(PageRows::Grid) => "<ul class=\"rows grid\">",
        Some(PageRows::Row) => "<div class=\"across\"><ul class=\"rows\">",
        Some(PageRows::Messages(_)) => "<ul class=\"rows messages\">",
    });
    held.rows.iter().for_each(|one| row(out, one));
    out.push_str("</ul>");
    // The page's script shows them, and only when there is more to see.
    if let Some((back, on)) = &held.arrows {
        out.push_str("<div class=\"arrows\" hidden>");
        for (to, called) in [("-1", back), ("1", on)] {
            put!(
                out,
                "<button type=\"button\" value=\"",
                to,
                "\" aria-label=\"",
                Esc(called),
                "\"></button>"
            );
        }
        out.push_str("</div></div>");
    }
}

/// One row or card: as the app draws it when it does, with Jadpo's pieces
/// where its template puts them, or those in their own order.
fn row(out: &mut String, row: &Row<'_>) {
    match (row.own, &row.drawn) {
        (true, Some(own)) => put!(out, "<li class=\"own ", own.card.class, "\">"),
        (false, Some(own)) => put!(out, "<li class=\"", own.card.class, "\">"),
        (true, None) => out.push_str("<li class=\"own\">"),
        (false, None) => out.push_str("<li>"),
    }
    let piece = |out: &mut String, piece: &str, opens: bool| match piece {
        "photo" => shot(out, row.photo.as_ref()),
        "name" => name(out, row, opens),
        "say" => {
            if let Some(say) = &row.say {
                put!(out, "<p>", Esc(say), "</p>");
            }
        }
        "price" => {
            if let Some(held) = &row.price {
                price(out, held);
            }
        }
        "facts" => facts(out, &row.facts),
        "rows" => {
            if let Some((held, more)) = &row.rows {
                rows(out, held);
                if let Some(more) = more {
                    part(out, more);
                }
            }
        }
        "buttons" => buttons(out, &row.buttons),
        _ => {}
    };
    match &row.drawn {
        Some(own) => filled(out, &own.html, &own.card.pieces, &|out, held| {
            piece(out, held, true);
        }),
        None => {
            for held in ["photo", "name", "say", "price", "facts", "rows", "buttons"] {
                piece(out, held, false);
            }
        }
    }
    after(out, &row.after, &|out, held| self::row(out, held));
    out.push_str("</li>");
}

/// What each button will make of a row, for the page's script to put in its
/// place as that is pressed.
fn after(out: &mut String, held: &[After<'_>], row: &dyn Fn(&mut String, &Row<'_>)) {
    for one in held {
        then(out, &one.press, |out| {
            if let Some(held) = &one.row {
                row(out, held);
            }
        });
    }
}

/// What the page's script finds by the button it is for.
fn then(out: &mut String, press: &str, inside: impl FnOnce(&mut String)) {
    put!(out, "<template data-then=\"", press, "\">");
    inside(out);
    out.push_str("</template>");
}

/// What `row` is called, a link when it opens a page. It has an `id` when
/// its buttons need one, so a screen reader can say which row each is for.
/// All of a row the app draws `opens` it, by this link and no other that its
/// template writes.
fn name(out: &mut String, row: &Row<'_>, opens: bool) {
    let Name {
        title,
        to,
        named,
        heading,
    } = &row.name;
    let element = if *heading { "h2" } else { "span" };
    let id = |out: &mut String| {
        if *named {
            put!(out, " id=\"row-", row.at, "\"");
        }
    };
    let link = |out: &mut String, to: &str, own: bool| {
        put!(
            out,
            "<a",
            when(opens, " data-opens"),
            " href=\"",
            Esc(to),
            "\""
        );
        if own {
            id(out);
        }
        put!(out, ">", Esc(title), "</a>");
    };
    if let (Some(to), false) = (to, *heading) {
        link(out, to, true);
        return;
    }
    put!(out, "<", element);
    id(out);
    out.push('>');
    match to {
        Some(to) => link(out, to, false),
        None => put!(out, Esc(title)),
    }
    put!(out, "</", element, ">");
}

fn table(out: &mut String, held: &Table<'_>) {
    // The words have no name for the column of what each row is called.
    out.push_str(
        "<div class=\"records\"><table role=\"table\"><thead role=\"rowgroup\"><tr role=\"row\"><td role=\"cell\"></td>",
    );
    for column in &held.columns {
        put!(
            out,
            "<th role=\"columnheader\" scope=\"col\"",
            when(column.number, " data-number")
        );
        match &column.sort {
            Some((to, by)) => put!(
                out,
                match by {
                    None => "",
                    Some(true) => " aria-sort=\"descending\"",
                    Some(false) => " aria-sort=\"ascending\"",
                },
                "><a href=\"",
                Esc(to),
                "\">",
                Esc(&column.name),
                "</a></th>"
            ),
            None => put!(out, ">", Esc(&column.name), "</th>"),
        }
    }
    if held.buttons {
        out.push_str("<td role=\"cell\"></td>");
    }
    out.push_str("</tr></thead><tbody role=\"rowgroup\">");
    held.rows.iter().for_each(|one| table_row(out, held, one));
    out.push_str("</tbody></table></div>");
}

fn table_row(out: &mut String, table: &Table<'_>, row: &Row<'_>) {
    let column = |out: &mut String, held: &Column<'_>| {
        put!(
            out,
            " data-name=\"",
            Esc(&held.name),
            "\"",
            when(held.number, " data-number")
        );
    };
    let cell = |out: &mut String, held: Option<&Option<Held<'_>>>| {
        if let Some(Some(value)) = held {
            value_of(out, value);
        }
    };
    // What the first cell holds, and then a field in each of the rest.
    let first = |out: &mut String, piece: &str, opens: bool| {
        match piece {
            "photo" => shot(out, row.photo.as_ref()),
            "name" => name(out, row, opens),
            "say" => {
                if let Some(say) = &row.say {
                    put!(out, "<p>", Esc(say), "</p>");
                }
            }
            "price" => {
                if let Some(held) = &row.price {
                    price(out, held);
                }
            }
            _ => return false,
        }
        true
    };
    if let Some(own) = &row.drawn {
        put!(out, "<tr role=\"row\" class=\"", own.card.class, "\">");
        let html = in_columns(&own.html, &|at| {
            let held = at.checked_sub(1).and_then(|at| table.columns.get(at));
            held.map_or_else(String::new, |held| drawn(|out| column(out, held)))
        });
        filled(out, &html, &own.card.pieces, &|out, piece| {
            // The buttons are found before a field that has their name.
            if first(out, piece, true) {
            } else if piece == "buttons" {
                buttons(out, &row.buttons);
            } else {
                let mut columns = table.columns.iter();
                let at = columns.position(|held| held.field == piece);
                cell(out, at.and_then(|at| row.cells.get(at)));
            }
        });
    } else {
        out.push_str("<tr role=\"row\"><th role=\"rowheader\" scope=\"row\">");
        for piece in ["photo", "name", "say", "price"] {
            first(out, piece, false);
        }
        out.push_str("</th>");
        for (at, held) in table.columns.iter().enumerate() {
            out.push_str("<td role=\"cell\"");
            column(out, held);
            out.push('>');
            cell(out, row.cells.get(at));
            out.push_str("</td>");
        }
        if table.buttons {
            out.push_str("<td role=\"cell\">");
            buttons(out, &row.buttons);
            out.push_str("</td>");
        }
    }
    after(out, &row.after, &|out, held| table_row(out, table, held));
    out.push_str("</tr>");
}

/// The fields a page shows beside their names.
fn facts(out: &mut String, held: &[Fact<'_>]) {
    if held.is_empty() {
        return;
    }
    out.push_str("<dl class=\"facts\">");
    for fact in held {
        out.push_str("<div><dt>");
        match &fact.hint {
            // A small button that opens what explains it, never on a line of
            // its own. The browser opens and closes it, and puts it beside
            // its button.
            Some(hint) => {
                let field = fact.field;
                put!(
                    out,
                    "<span id=\"show-",
                    field,
                    "\">",
                    Esc(&fact.label),
                    "</span><button type=\"button\" class=\"explain\" popovertarget=\"hint-",
                    field,
                    "\" aria-labelledby=\"show-",
                    field,
                    "\" aria-describedby=\"hint-",
                    field,
                    "\"></button><span popover id=\"hint-",
                    field,
                    "\">",
                    Esc(hint),
                    "</span>"
                );
            }
            None => put!(out, Esc(&fact.label)),
        }
        out.push_str("</dt><dd>");
        value_of(out, &fact.held);
        out.push_str("</dd></div>");
    }
    out.push_str("</dl>");
}

/// The attribute the look colours a stage by.
fn tone(tone: Option<PageTone>) -> &'static str {
    match tone {
        Some(PageTone::Waits) => " data-tone=\"waits\"",
        Some(PageTone::Goal) => " data-tone=\"goal\"",
        Some(PageTone::Stopped) => " data-tone=\"stopped\"",
        None => "",
    }
}

fn value_of(out: &mut String, held: &Held<'_>) {
    match held {
        Held::Said(held) => said(out, held),
        // Coloured by what it means for its record when it is a stage, and
        // grey when it isn't.
        Held::Tag {
            said,
            tone: held,
            drawn,
        } => match drawn {
            Some(own) => {
                put!(
                    out,
                    "<span class=\"tag ",
                    own.card.class,
                    "\"",
                    tone(*held),
                    ">"
                );
                filled(out, &own.html, &own.card.pieces, &|out, piece| {
                    if piece == "name" {
                        put!(out, Esc(said));
                    }
                });
                out.push_str("</span>");
            }
            None => put!(
                out,
                "<span class=\"tag\"",
                tone(*held),
                ">",
                Esc(said),
                "</span>"
            ),
        },
        Held::Files(files) => {
            for (at, file) in files.iter().enumerate() {
                let File {
                    url,
                    name,
                    many,
                    unit,
                } = file;
                put!(
                    out,
                    when(at > 0, "<br>"),
                    "<a class=\"attached\" href=\"",
                    Esc(url),
                    "\">",
                    Esc(name),
                    "</a> <small>",
                    *many,
                    "&nbsp;",
                    *unit,
                    "</small>"
                );
            }
        }
        // The map's site is told nothing of the page it was opened from.
        Held::Place { elsewhere, words } => put!(
            out,
            "<a href=\"",
            Esc(elsewhere),
            "\" rel=\"noreferrer\">",
            Esc(words),
            "</a>"
        ),
    }
}

/// What is said, and a moment as the page's script reads it: that writes it
/// in its reader's own time zone, which no server is told.
pub(super) fn said(out: &mut String, held: &Said) {
    match &held.at {
        Some(at) => put!(
            out,
            "<time data-local datetime=\"",
            Esc(at),
            "\">",
            Esc(&held.text),
            "</time>"
        ),
        None => put!(out, Esc(&held.text)),
    }
}

/// Each part with a heading and what is under it. Each is a `details`, so it
/// opens with no script and from a keyboard, and finding a word on the page
/// opens the part that has it. Of tabs one is open, and on a narrow screen,
/// or in a browser that can't put them side by side, they are one above the
/// other.
fn folded(out: &mut String, layout: PageLayout, headed: bool, held: &[(String, Vec<Part<'_>>)]) {
    if held.is_empty() {
        return;
    }
    let title = |out: &mut String, title: &str| match headed {
        true => put!(out, "<h2>", Esc(title), "</h2>"),
        false => put!(out, Esc(title)),
    };
    let (class, name) = match layout {
        PageLayout::Columns => {
            out.push_str("<div class=\"columns\">");
            for (called, inside) in held {
                out.push_str("<section>");
                title(out, called);
                parts(out, inside);
                out.push_str("</section>");
            }
            out.push_str("</div>");
            return;
        }
        PageLayout::Accordion => ("accordion", ""),
        PageLayout::Tabs => ("tabs", " name=\"tabs\""),
    };
    put!(out, "<div class=\"", class, "\">");
    for (at, (called, inside)) in held.iter().enumerate() {
        let open = matches!(layout, PageLayout::Tabs) && at == 0;
        put!(out, "<details", name, when(open, " open"), "><summary>");
        title(out, called);
        out.push_str("</summary><div>");
        parts(out, inside);
        out.push_str("</div></details>");
    }
    out.push_str("</div>");
}

fn section(out: &mut String, held: &Section<'_>) {
    let words = |out: &mut String| {
        put!(out, "<h2>", Esc(&held.title), "</h2>");
        if let Some(say) = &held.say {
            paragraphs(out, say);
        }
    };
    let leads = |out: &mut String| {
        link_buttons(out, &held.buttons);
        links(out, &held.links);
    };
    match (&held.rows, &held.picture) {
        (Some(list), _) => {
            out.push_str("<section class=\"picked\">");
            words(out);
            held.map.iter().for_each(|held| map_of(out, held));
            rows(out, list);
            leads(out);
        }
        (None, Some(own)) => {
            out.push_str("<section class=\"beside\"><div>");
            words(out);
            leads(out);
            out.push_str("</div>");
            picture(out, own);
        }
        (None, None) => {
            out.push_str("<section>");
            words(out);
            leads(out);
        }
    }
    out.push_str("</section>");
}

fn timeline(out: &mut String, title: &str, stages: &[Been]) {
    put!(
        out,
        "<section class=\"timeline\"><h2>",
        Esc(title),
        "</h2><ol>"
    );
    for (at, been) in stages.iter().enumerate() {
        put!(
            out,
            "<li",
            tone(been.tone),
            when(at + 1 == stages.len(), " aria-current=\"step\""),
            "><span>",
            Esc(&been.stage),
            "</span>"
        );
        match been.when.at {
            Some(_) => said(out, &been.when),
            None => put!(out, "<span>", Esc(&been.when.text), "</span>"),
        }
        out.push_str("</li>");
    }
    out.push_str("</ol></section>");
}

fn link_buttons(out: &mut String, held: &[Link]) {
    if held.is_empty() {
        return;
    }
    out.push_str("<div class=\"buttons\">");
    for link in held {
        put!(
            out,
            "<a class=\"",
            if link.primary { "primary" } else { "secondary" },
            "\" href=\"",
            Esc(&link.to),
            "\">",
            Esc(&link.words),
            "</a>"
        );
    }
    out.push_str("</div>");
}

fn links(out: &mut String, held: &[Link]) {
    if held.is_empty() {
        return;
    }
    out.push_str("<ul class=\"links\">");
    for link in held {
        put!(
            out,
            "<li><a href=\"",
            Esc(&link.to),
            "\">",
            Esc(&link.words),
            "</a></li>"
        );
    }
    out.push_str("</ul>");
}

/// The buttons of a record. More of a row's than fit beside each other: those
/// after the first are in a menu, but for one that asks something where it
/// is. A dialog is never inside a menu: that closes as the dialog opens.
fn buttons(out: &mut String, held: &Buttons<'_>) {
    if held.all.is_empty() {
        return;
    }
    out.push_str("<div class=\"buttons\">");
    let Some((stage, at)) = &held.row else {
        for one in &held.all {
            press(out, one);
            dialog(out, one);
        }
        out.push_str("</div>");
        return;
    };
    let folds = held.all.len() > BESIDE;
    let inside =
        |at: usize, one: &Button<'_>| folds && at > 0 && !(one.dialog.is_none() && one.fields);
    let each = || held.all.iter().enumerate();
    for (_, one) in each().filter(|(at, one)| !inside(*at, one)) {
        press(out, one);
    }
    if let (Some(more), true) = (&held.others, each().any(|(at, one)| inside(at, one))) {
        let id = |out: &mut String| put!(out, "others-", *stage, "-", *at);
        out.push_str("<button type=\"button\" class=\"secondary\" popovertarget=\"");
        id(out);
        put!(out, "\" aria-describedby=\"row-", *at, "\">", Esc(more));
        out.push_str("</button><div popover class=\"others\" id=\"");
        id(out);
        out.push_str("\">");
        for (_, one) in each().filter(|(at, one)| inside(*at, one)) {
            press(out, one);
        }
        out.push_str("</div>");
    }
    held.all.iter().for_each(|one| dialog(out, one));
    out.push_str("</div>");
}

impl Button<'_> {
    /// The form's own attributes.
    fn form(&self, out: &mut String) {
        put!(
            out,
            "<form method=\"post\"",
            when(self.files, IN_PARTS),
            // The page's script leaves the sending of one that leads to
            // another site to the browser: it could read no answer from there.
            match (self.keeps, self.leaves) {
                (true, _) => " data-keep",
                (false, true) => " data-leaves",
                (false, false) => "",
            },
            when(self.at_once, " data-now")
        );
        if let Some(name) = self.opens {
            put!(out, " data-opens=\"", Esc(name), "\"");
        }
        out.push('>');
    }

    /// What it asks for, and what is sent with it.
    fn inside(&self, out: &mut String) {
        let asks = |out: &mut String| {
            self.asks.iter().for_each(|asked| question(out, asked));
            for name in &self.asked {
                hidden(out, super::forms::ASKED, name);
            }
        };
        let sends = |out: &mut String| {
            for (name, value) in &self.sends {
                hidden(out, name, value);
            }
        };
        // What says which button it is, and that it is this page's, comes
        // before any file, which is kept only once that is known, and is sent
        // as a basket is filled too. Pressing return presses this button, not
        // one that takes a file away or fills a basket.
        let basket = |asked: &Question| matches!(asked.asks, Asked::Basket(_));
        let files = self.files && self.waits.is_none() && self.goes_on.is_none();
        if files || self.asks.iter().any(basket) {
            put!(
                out,
                "<input type=\"hidden\" name=\"",
                PRESS,
                "\" value=\"",
                self.stage,
                ".",
                self.name,
                "\"><button type=\"submit\" class=\"first\" tabindex=\"-1\" aria-hidden=\"true\"></button>"
            );
            sends(out);
            asks(out);
        } else {
            asks(out);
            sends(out);
        }
    }

    /// What it is pressed by.
    fn submit(&self, out: &mut String, look: ButtonLook, told: bool) {
        put!(
            out,
            "<button type=\"submit\" class=\"",
            look.class(),
            "\" name=\"",
            PRESS,
            "\" value=\"",
            self.stage,
            ".",
            self.name,
            "\"",
            when(self.waits.is_some(), " disabled")
        );
        if let Some(on) = &self.goes_on {
            put!(out, " aria-label=\"", Esc(on), ": ", Esc(&self.label), "\"");
        }
        if told {
            self.told(out);
        }
        let says = self.goes_on.as_ref().unwrap_or(&self.label);
        put!(out, ">", Esc(says), "</button>");
    }

    /// What it is described by: why it waits, and its row.
    fn told(&self, out: &mut String) {
        if self.waits.is_none() && self.about.is_none() {
            return;
        }
        out.push_str(" aria-describedby=\"");
        if self.waits.is_some() {
            put!(out, "needs-", self.own, when(self.about.is_some(), " "));
        }
        if let Some(about) = &self.about {
            out.push_str(about);
        }
        out.push('"');
    }
}

/// How a form is sent that asks for a file.
const IN_PARTS: &str = " enctype=\"multipart/form-data\"";

/// One button, a form of its own: it is sent to the page's own address,
/// which an `action` left out means. One that asks in a dialog opens that.
fn press(out: &mut String, button: &Button<'_>) {
    if button.dialog.is_some() {
        put!(
            out,
            "<button type=\"button\" class=\"",
            button.look.class(),
            "\" command=\"show-modal\" commandfor=\"dialog-",
            button.own,
            "\" aria-haspopup=\"dialog\""
        );
        button.told(out);
        put!(out, ">", Esc(&button.label), "</button>");
        return;
    }
    button.form(out);
    button.inside(out);
    button.submit(out, button.look, true);
    if let Some(why) = &button.waits {
        put!(
            out,
            "<p class=\"needs\" id=\"needs-",
            button.own,
            "\">",
            Esc(why),
            "</p>"
        );
    }
    out.push_str("</form>");
}

fn dialog(out: &mut String, button: &Button<'_>) {
    let Some(held) = &button.dialog else {
        return;
    };
    let own = &button.own;
    put!(
        out,
        "<dialog class=\"dialog",
        when(held.side, " side"),
        "\" id=\"dialog-",
        *own,
        "\" aria-labelledby=\"dialog-",
        *own,
        "-title\" closedby=\"any\"",
        when(held.open, " open"),
        ">",
        when(held.refused, REFUSED_HERE)
    );
    button.form(out);
    put!(
        out,
        "<h2 id=\"dialog-",
        *own,
        "-title\">",
        Esc(&held.title),
        "</h2>"
    );
    if let Some(say) = &held.say {
        paragraphs(out, say);
    }
    button.inside(out);
    put!(
        out,
        "<div class=\"buttons\"><button type=\"button\" class=\"secondary\" command=\"close\" commandfor=\"dialog-",
        *own,
        "\">",
        Esc(&held.back),
        "</button>"
    );
    // In it, the button is what it was opened for.
    let look = match button.look {
        ButtonLook::Secondary => ButtonLook::Primary,
        look => look,
    };
    button.submit(out, look, false);
    out.push_str("</div></form></dialog>");
}

pub(super) fn hidden(out: &mut String, name: &str, value: &str) {
    put!(
        out,
        "<input type=\"hidden\" name=\"",
        Esc(name),
        "\" value=\"",
        Esc(value),
        "\">"
    );
}

/// A form's own button, which goes where `go` says. `called` is what it is
/// called for whoever hears it alone.
fn goes(out: &mut String, go: (&str, &str), look: &str, words: &str, called: Option<&str>) {
    put!(
        out,
        "<button type=\"submit\" class=\"",
        look,
        "\" name=\"",
        GO,
        "\" value=\"",
        go.0,
        Esc(go.1),
        "\""
    );
    if let Some(called) = called {
        put!(out, " aria-label=\"", Esc(called), "\"");
    }
    put!(out, ">", Esc(words), "</button>");
}

fn form(out: &mut String, held: &Form<'_>) {
    put!(
        out,
        "<form method=\"post\"",
        when(held.files, IN_PARTS),
        ">"
    );
    hidden(out, STEP, held.step);
    for (name, value) in &held.sends {
        hidden(out, name, value);
    }
    let go = match &held.at {
        At::Step { asks, first } => {
            // Pressing return in a basket goes on, as anywhere else, and
            // never adds what happens to come first.
            if *first {
                put!(
                    out,
                    "<button type=\"submit\" class=\"first\" name=\"",
                    GO,
                    "\" value=\"",
                    NEXT,
                    "\" tabindex=\"-1\" aria-hidden=\"true\"></button>"
                );
            }
            asks.iter().for_each(|asked| question(out, asked));
            NEXT
        }
        At::Check {
            above,
            change,
            answers,
            agreed,
        } => {
            if let Some(above) = above {
                rows(out, above);
            }
            out.push_str("<dl class=\"answers\">");
            for (name, label, answer) in answers {
                put!(out, "<div><dt>", Esc(label), "</dt><dd>");
                for (at, line) in answer.split('\n').enumerate() {
                    put!(out, when(at > 0, "<br>"), Esc(line));
                }
                out.push_str("</dd><dd>");
                let called = format!("{change}: {label}");
                goes(out, (CHANGE, name), "link", change, Some(&called));
                out.push_str("</dd></div>");
            }
            for one in agreed {
                put!(
                    out,
                    "<div><dt>",
                    Esc(&one.label),
                    "</dt><dd><strong>",
                    Esc(&one.says),
                    "</strong></dd></div>"
                );
            }
            out.push_str("</dl>");
            // What is sent is what was shown, so the route can tell it
            // changed.
            for one in agreed {
                hidden(out, &format!("{AGREED}{}", one.name), &one.sent);
            }
            SEND
        }
    };
    // Pressing return presses the first button, so going on is first.
    out.push_str("<div class=\"buttons\">");
    goes(out, (go, ""), "primary", &held.on, None);
    if let Some(back) = &held.back {
        goes(out, (BACK, ""), "quiet", back, None);
    }
    out.push_str("</div></form>");
}

/// One answer to fill in, its problem beside it. The two ends of a range are
/// drawn one after the other, in one place.
fn question(out: &mut String, held: &Question) {
    if held.low {
        out.push_str("<div class=\"range\">");
    }
    asked(out, held);
    // Beside what it stands in for, under the same question.
    if let Some(element) = held.element.as_ref().filter(|_| !held.high)
        && out.ends_with(FIELDSET_END)
    {
        out.truncate(out.len() - FIELDSET_END.len());
        put!(out, element.html.as_str(), FIELDSET_END);
    }
    if held.high {
        out.push_str("</div>");
    }
}

impl Question {
    /// Its hint, and what is wrong with it.
    fn about(&self, out: &mut String) {
        for (class, said) in [("hint", &self.hint), ("wrong", &self.wrong)] {
            if let Some(said) = said {
                put!(
                    out,
                    "<p class=\"",
                    class,
                    "\" id=\"",
                    self.id,
                    "-",
                    class,
                    "\">",
                    Esc(said),
                    "</p>"
                );
            }
        }
    }

    /// The attributes that point what is answered with to what is said about
    /// it, `also` being that besides, and say that it is wrong.
    fn more(&self, out: &mut String, also: &[&str]) {
        let own = [
            self.hint.as_ref().map(|_| "hint"),
            self.wrong.as_ref().map(|_| "wrong"),
        ];
        let mut all = own.into_iter().flatten().chain(also.iter().copied());
        if let Some(first) = all.next() {
            put!(out, " aria-describedby=\"", self.id, "-", first);
            for next in all {
                put!(out, " ", self.id, "-", next);
            }
            out.push('"');
        }
        out.push_str(when(self.wrong.is_some(), " aria-invalid=\"true\""));
    }

    /// Its label, before what it is answered with.
    fn with_label(&self, out: &mut String, class: &str) {
        put!(
            out,
            "<div class=\"",
            class,
            "\"><label for=\"",
            self.id,
            "\">",
            Esc(&self.label),
            "</label>"
        );
        self.about(out);
    }

    /// The same for one that is asked as several choices.
    fn legend(&self, out: &mut String, class: &str) {
        put!(out, "<fieldset class=\"", class, "\"");
        self.more(out, &[]);
        put!(out, "><legend>", Esc(&self.label), "</legend>");
        self.about(out);
    }

    /// What names what it is answered with.
    fn named(&self, out: &mut String) {
        put!(out, " id=\"", self.id, "\" name=\"", self.name, "\"");
    }
}

impl Kind {
    /// Checked here, in the app's words, not the browser's.
    fn attributes(self) -> &'static str {
        match self {
            Kind::Text => "type=\"text\"",
            Kind::Email => {
                "type=\"text\" inputmode=\"email\" autocomplete=\"email\" autocapitalize=\"none\" spellcheck=\"false\""
            }
            Kind::Url => {
                "type=\"text\" inputmode=\"url\" autocapitalize=\"none\" spellcheck=\"false\""
            }
            Kind::Date => "type=\"date\"",
            Kind::Time => "type=\"time\"",
            Kind::Moment => "type=\"datetime-local\"",
            Kind::Whole => "type=\"text\" inputmode=\"numeric\"",
            Kind::Decimal => "type=\"text\" inputmode=\"decimal\"",
        }
    }
}

fn asked(out: &mut String, held: &Question) {
    let Question { id, name, .. } = held;
    match &held.asks {
        Asked::Line { kind, value } => {
            held.with_label(out, "field");
            out.push_str("<input");
            held.named(out);
            put!(out, " ", kind.attributes(), " value=\"", Esc(value), "\"");
            held.more(out, &[]);
            out.push_str("></div>");
        }
        Asked::Lines { value, room } => {
            held.with_label(out, "field");
            out.push_str("<textarea");
            held.named(out);
            out.push_str(" rows=\"5\"");
            if room.is_some() {
                out.push_str(" data-counted");
                held.more(out, &["most"]);
            } else {
                held.more(out, &[]);
            }
            // A browser drops one line's end after the tag.
            put!(out, ">\n", Esc(value), "</textarea>");
            if let Some(Room { most, left, limit }) = room {
                put!(
                    out,
                    "<p class=\"hint\" id=\"",
                    *id,
                    "-most\" data-count=\"",
                    *most,
                    "\" data-says=\"",
                    Esc(left),
                    "\"><span>",
                    Esc(limit),
                    "</span></p>"
                );
            }
            out.push_str("</div>");
        }
        Asked::Slider { ends, said, value } => {
            held.with_label(out, "field slide");
            out.push_str("<input");
            held.named(out);
            put!(
                out,
                " type=\"range\" min=\"",
                ends.0,
                "\" max=\"",
                ends.1,
                "\" value=\"",
                Esc(value),
                "\""
            );
            held.more(out, &[]);
            put!(
                out,
                "><p class=\"ends\" aria-hidden=\"true\"><span>",
                Esc(&said.0),
                "</span><span>",
                Esc(&said.1),
                "</span></p></div>"
            );
        }
        Asked::Stars(stars) => {
            held.legend(out, "field stars");
            out.push_str("<div>");
            for (star, says, picked) in stars {
                put!(
                    out,
                    "<input type=\"radio\" id=\"",
                    *id,
                    "-",
                    *star,
                    "\" name=\"",
                    *name,
                    "\" value=\"",
                    *star,
                    "\"",
                    when(*picked, " checked"),
                    "><label for=\"",
                    *id,
                    "-",
                    *star,
                    "\"><span>",
                    Esc(says),
                    "</span></label>"
                );
            }
            put!(out, "</div>", FIELDSET_END);
        }
        Asked::Code {
            most,
            digits,
            value,
        } => {
            held.with_label(out, "field");
            out.push_str("<input");
            held.named(out);
            put!(
                out,
                " class=\"code\" type=\"text\" size=\"",
                *most,
                "\" inputmode=\"",
                if *digits { "numeric" } else { "text" },
                "\" autocomplete=\"one-time-code\" autocapitalize=\"none\" spellcheck=\"false\" value=\"",
                Esc(value),
                "\""
            );
            held.more(out, &[]);
            out.push_str("></div>");
        }
        // Off is sent too, as a browser sends nothing for a box that isn't
        // ticked.
        Asked::Switch(on) => {
            out.push_str("<div class=\"field switch\"><input type=\"checkbox\" role=\"switch\"");
            held.named(out);
            put!(out, " value=\"yes\"", when(*on, " checked"));
            held.more(out, &[]);
            put!(
                out,
                "><input type=\"hidden\" name=\"",
                *name,
                "\" value=\"no\"><label for=\"",
                *id,
                "\">",
                Esc(&held.label),
                "</label>"
            );
            held.about(out);
            out.push_str("</div>");
        }
        Asked::Stepper { ends, value } => {
            held.with_label(out, "field");
            out.push_str("<div class=\"stepper\"><input");
            held.named(out);
            put!(
                out,
                " type=\"text\" inputmode=\"numeric\" autocomplete=\"off\" data-min=\"",
                ends.0,
                "\" data-max=\"",
                ends.1,
                "\" value=\"",
                Esc(value),
                "\""
            );
            held.more(out, &[]);
            out.push_str("></div></div>");
        }
        Asked::Dates(days) => {
            held.legend(out, "field");
            out.push_str("<div class=\"range\">");
            for (end, called, day) in days {
                put!(
                    out,
                    "<div class=\"field\"><label for=\"",
                    *id,
                    "-",
                    *end,
                    "\">",
                    Esc(called),
                    "</label><input id=\"",
                    *id,
                    "-",
                    *end,
                    "\" name=\"",
                    *name,
                    ".",
                    *end,
                    "\" type=\"date\" value=\"",
                    Esc(day),
                    "\"></div>"
                );
            }
            put!(out, "</div>", FIELDSET_END);
        }
        Asked::Nothing(none) => {
            put!(
                out,
                "<div class=\"field\"><p class=\"label\">",
                Esc(&held.label),
                "</p>"
            );
            held.about(out);
            nothing(out, none);
            out.push_str("</div>");
        }
        Asked::List {
            choose,
            no_match,
            choices,
        } => {
            held.with_label(out, "field");
            out.push_str("<div class=\"combo\"><select");
            held.named(out);
            if let Some(words) = no_match {
                put!(out, " data-search=\"", Esc(words), "\"");
            }
            held.more(out, &[]);
            put!(out, "><option value=\"\">", Esc(choose), "</option>");
            for choice in choices {
                put!(
                    out,
                    "<option value=\"",
                    Esc(&choice.value),
                    "\"",
                    when(choice.picked, " selected"),
                    when(choice.gone, " disabled"),
                    ">",
                    Esc(&choice.name)
                );
                // It holds only text.
                for text in [&choice.price, &choice.left].into_iter().flatten() {
                    put!(out, " ", Esc(text));
                }
                out.push_str("</option>");
            }
            out.push_str("</select></div></div>");
        }
        Asked::One { brief, choices } => {
            held.legend(out, "field");
            put!(out, "<div class=\"choices", when(*brief, " brief"), "\">");
            for (at, choice) in choices.iter().enumerate() {
                pick(out, held, at, choice, |out| {
                    put!(
                        out,
                        "name=\"",
                        *name,
                        "\" value=\"",
                        Esc(&choice.value),
                        "\""
                    );
                });
            }
            put!(out, "</div>", FIELDSET_END);
        }
        Asked::Several { search, choices } => {
            held.legend(out, "field");
            out.push_str("<div class=\"choices\">");
            for (at, choice) in choices.iter().enumerate() {
                let value = Esc(&choice.value);
                // A search's address reads as its route's does.
                pick(out, held, at, choice, |out| match search {
                    true => put!(out, "name=\"", *name, "\" value=\"", value, "\""),
                    false => put!(out, "name=\"", *name, ".", value, "\" value=\"1\""),
                });
            }
            put!(out, "</div>", FIELDSET_END);
        }
        Asked::Basket(held_in) => {
            held.legend(out, "field");
            basket(out, id, held_in);
            out.push_str(FIELDSET_END);
        }
        Asked::File {
            takes,
            accept,
            most,
            over,
            held: waits,
        } => {
            held.with_label(out, "field");
            put!(
                out,
                "<p class=\"hint\" id=\"",
                *id,
                "-takes\">",
                Esc(takes),
                "</p>"
            );
            if let Some(waits) = waits {
                waiting(out, held, waits);
            }
            put!(
                out,
                "<input type=\"file\" id=\"",
                *id,
                "\" name=\"",
                *name,
                "\""
            );
            if !accept.is_empty() {
                put!(out, " accept=\"", *accept, "\"");
            }
            put!(
                out,
                " data-most=\"",
                *most,
                "\" data-over=\"",
                Esc(over),
                "\""
            );
            match waits {
                Some(_) => held.more(out, &["takes", "held"]),
                None => held.more(out, &["takes"]),
            }
            out.push_str("></div>");
        }
    }
}

/// The file that waits to be sent, and what takes it away.
fn waiting(out: &mut String, held: &Question, waits: &Waiting) {
    let Waiting {
        sealed,
        name,
        remove,
    } = waits;
    put!(out, "<p class=\"file\" id=\"", held.id, "-held\">");
    hidden(out, &held.name, sealed);
    put!(out, "<span>", Esc(name), "</span> ");
    let called = format!("{remove}: {name}");
    goes(out, (REMOVE, &held.name), "link", remove, Some(&called));
    out.push_str("</p>");
}

/// One of a question's choices, at `at`; `sent` is how.
fn pick(
    out: &mut String,
    held: &Question,
    at: usize,
    choice: &Choice,
    sent: impl FnOnce(&mut String),
) {
    let several = matches!(held.asks, Asked::Several { .. });
    let id = &held.id;
    put!(
        out,
        "<div class=\"choice\"><input type=\"",
        if several { "checkbox" } else { "radio" },
        "\" id=\"",
        *id,
        "-",
        at,
        "\" "
    );
    sent(out);
    put!(
        out,
        when(choice.picked, " checked"),
        when(choice.gone, " disabled"),
        ">"
    );
    shot(out, choice.photo.as_ref());
    put!(out, "<label for=\"", *id, "-", at, "\">", Esc(&choice.name));
    for (class, text) in [("price", &choice.price), ("left", &choice.left)] {
        if let Some(text) = text {
            put!(out, " <span class=\"", class, "\">", Esc(text), "</span>");
        }
    }
    out.push_str("</label></div>");
}

/// What is picked and how many of each, what it comes to, and the rest of
/// what there is to add.
fn basket(out: &mut String, id: &str, held: &Basket) {
    let words = |out: &mut String, line: &Line| {
        out.push_str("<li class=\"line\">");
        shot(out, line.photo.as_ref());
        put!(out, "<span class=\"name\">", Esc(&line.name), "</span>");
        if let Some(price) = &line.price {
            put!(out, " <span class=\"price\">", Esc(price), "</span>");
        }
        if let Some((left, short)) = &line.left {
            let class = if *short { "wrong" } else { "left" };
            put!(out, " <span class=\"", class, "\">", Esc(left), "</span>");
        }
    };
    // Each button names what it is about, for whoever hears it alone.
    let press = |out: &mut String, go: &str, look: &str, line: &Line| {
        if let Some(says) = &line.press {
            let called = (!says.contains(&line.name)).then(|| format!("{says}: {}", line.name));
            goes(out, (go, &line.held), look, says, called.as_deref());
        }
    };
    let each = || held.lines.iter().enumerate();
    if each().any(|(_, line)| line.count.is_some()) {
        out.push_str("<ul class=\"basket\">");
        for (at, line) in each() {
            let Some((count, how)) = &line.count else {
                continue;
            };
            words(out, line);
            put!(
                out,
                "<div class=\"count\"><label for=\"",
                id,
                "-",
                at,
                "\" aria-label=\"",
                Esc(how),
                ": ",
                Esc(&line.name),
                "\">",
                Esc(how),
                "</label><input id=\"",
                id,
                "-",
                at,
                "\" name=\"",
                Esc(&line.held),
                "\" type=\"text\" inputmode=\"numeric\" autocomplete=\"off\" value=\"",
                Esc(count),
                "\">"
            );
            press(out, REMOVE, "link", line);
            out.push_str("</div></li>");
        }
        out.push_str("</ul>");
    } else {
        nothing(out, &held.none);
    }
    if let Some((total, called)) = &held.total {
        put!(
            out,
            "<p class=\"total\"><span>",
            Esc(called),
            "</span> <output>",
            Esc(total),
            "</output></p>"
        );
    }
    if each().any(|(_, line)| line.count.is_none()) {
        out.push_str("<ul class=\"basket\">");
        for (_, line) in each().filter(|(_, line)| line.count.is_none()) {
            words(out, line);
            press(out, ADD, "secondary", line);
            out.push_str("</li>");
        }
        out.push_str("</ul>");
    }
}

#[cfg(test)]
mod tests {
    use super::super::parts::Template;
    use super::*;

    #[test]
    fn text_is_only_ever_text() {
        for text in ["", "Tom & <b>\"Jo\"</b>", "'é' ü<", "&&", "plain"] {
            assert_eq!(
                drawn(|out| put!(out, Esc(text))),
                jadpo_std::email::escape_html(text),
                "{text}"
            );
        }
    }

    #[test]
    fn what_a_question_says_is_pointed_to() {
        let mut held = Question {
            id: "buy-size".into(),
            name: "size".into(),
            label: "Size".into(),
            hint: Some("In <cm>".into()),
            wrong: None,
            low: true,
            high: false,
            asks: Asked::Nothing("None left".into()),
            element: None,
        };
        assert_eq!(
            drawn(|out| question(out, &held)),
            "<div class=\"range\"><div class=\"field\"><p class=\"label\">Size</p><p class=\"hint\" id=\"buy-size-hint\">In &lt;cm&gt;</p><p class=\"none\">None left</p></div>"
        );
        (held.low, held.high) = (false, true);
        held.wrong = Some("Too long".into());
        held.asks = Asked::Lines {
            value: "a\n<b>".into(),
            room: Some(Room {
                most: 300,
                left: "{count} left".into(),
                limit: "At most 300".into(),
            }),
        };
        assert_eq!(
            drawn(|out| question(out, &held)),
            "<div class=\"field\"><label for=\"buy-size\">Size</label><p class=\"hint\" id=\"buy-size-hint\">In &lt;cm&gt;</p><p class=\"wrong\" id=\"buy-size-wrong\">Too long</p><textarea id=\"buy-size\" name=\"size\" rows=\"5\" data-counted aria-describedby=\"buy-size-hint buy-size-wrong buy-size-most\" aria-invalid=\"true\">\na\n&lt;b&gt;</textarea><p class=\"hint\" id=\"buy-size-most\" data-count=\"300\" data-says=\"{count} left\"><span>At most 300</span></p></div></div>"
        );
    }

    #[test]
    fn a_row_its_reader_wrote_is_marked_and_a_person_has_a_picture() {
        let card = jadpo_std::pages::PageCard {
            class: "component-note".into(),
            template: 0,
            given: true,
            written: Vec::new(),
            pieces: vec!["photo".into(), "name".into()],
        };
        let mut held = Row {
            at: "0".into(),
            own: true,
            photo: Some(Shot::Photo {
                url: "/a?b&c".into(),
                shows: "Ann".into(),
                file: "1f".into(),
                person: true,
            }),
            name: Name {
                title: "Ann".into(),
                to: Some("/ann".into()),
                named: true,
                heading: false,
            },
            say: None,
            price: None,
            facts: Vec::new(),
            cells: Vec::new(),
            rows: None,
            buttons: Buttons::default(),
            drawn: None,
            after: Vec::new(),
        };
        let photo = "<img class=\"photo person\" src=\"/a?b&amp;c\" alt=\"Ann\" decoding=\"async\" data-file=\"1f\">";
        assert_eq!(
            drawn(|out| row(out, &held)),
            format!("<li class=\"own\">{photo}<a href=\"/ann\" id=\"row-0\">Ann</a></li>")
        );
        held.drawn = Some(Template {
            card: &card,
            html: "<b>\u{e000}1\u{e001}</b>\u{e000}0\u{e001}".into(),
        });
        assert_eq!(
            drawn(|out| row(out, &held)),
            format!(
                "<li class=\"own component-note\"><b><a data-opens href=\"/ann\" id=\"row-0\">Ann</a></b>{photo}</li>"
            )
        );
    }

    #[test]
    fn a_column_says_its_order_and_files_are_a_line_each() {
        let file = |name: &str| File {
            url: format!("/{name}"),
            name: name.into(),
            many: "2".into(),
            unit: "KB",
        };
        let link = |name: &str| {
            format!("<a class=\"attached\" href=\"/{name}\">{name}</a> <small>2&nbsp;KB</small>")
        };
        assert_eq!(
            drawn(|out| value_of(out, &Held::Files(vec![file("a"), file("b")]))),
            format!("{}<br>{}", link("a"), link("b"))
        );
        let head = |by| {
            let column = Column {
                field: "at",
                name: "When".into(),
                number: true,
                sort: Some(("?_sort=at".into(), by)),
            };
            let held = Table {
                columns: vec![column],
                rows: Vec::new(),
                buttons: false,
            };
            drawn(|out| table(out, &held))
        };
        for (by, sorted) in [
            (None, ""),
            (Some(false), " aria-sort=\"ascending\""),
            (Some(true), " aria-sort=\"descending\""),
        ] {
            let has = format!(
                "<th role=\"columnheader\" scope=\"col\" data-number{sorted}><a href=\"?_sort=at\">When</a></th>"
            );
            assert!(head(by).contains(&has), "{}", head(by));
        }
    }
}
