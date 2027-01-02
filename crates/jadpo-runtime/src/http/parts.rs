//! What a page says and asks, before it is drawn (area 22, "Drawing
//! pages"): its words in the reader's language, what its records hold as
//! they are shown, and its questions, buttons and links. Nothing here is
//! HTML: `html.rs` alone makes that of it, so an app can be told the same
//! as a browser is shown.
//!
//! What borrows, borrows from the page's plan.

use std::sync::Arc;

use jadpo_std::pages::{ButtonLook, PageCard, PageLayout, PageRows, PageTone};

use super::pages::Card;

/// A page as its reader has it.
pub(super) struct Page<'p> {
    /// What it is about, on one line; empty for one only its reader opens.
    pub about: String,
    pub card: Option<Card>,
    pub script: Script,
    pub title: String,
    /// What is above its title.
    pub above: Vec<Part<'p>>,
    pub inside: Vec<Part<'p>>,
    /// What each button that shows its result straight away makes of its
    /// title and what is under that.
    pub after: Vec<(String, Page<'p>)>,
}

/// What a page has something to do for once it is open.
#[derive(Default)]
pub(super) struct Script {
    /// Where it hears that its record has changed.
    pub live: Option<String>,
    /// Whether its buttons are sent without leaving it.
    pub presses: bool,
    /// What tells one session's kept presses from another's.
    pub csrf: Option<String>,
}

/// What the app's own component is: its class, what it drew for a browser,
/// and for an app, which draws nothing here, what it was given.
#[derive(Default)]
pub(super) struct Element {
    pub class: String,
    pub html: String,
    pub given: Option<serde_json::Value>,
    /// It by itself, for an app to show among its own parts.
    pub document: Option<String>,
}

/// One thing on a page, under the one before it.
pub(super) enum Part<'p> {
    /// Why what was sent was refused.
    Alert(String),
    /// Which step of a form this is, of how many.
    Step {
        says: String,
        at: usize,
        of: usize,
    },
    Say(String),
    /// A paragraph for each line.
    Text(String),
    /// Said where a list would be.
    Nothing(String),
    /// How many a list has.
    Found(String),
    Price(Price<'p>),
    /// The page's own picture, and any more of its record. What `follows`
    /// an answer is the picture of what has been chosen for it, when that
    /// has one, in place of the page's own.
    Photos {
        title: String,
        own: Option<Shot>,
        follows: Option<(String, Option<Shot>)>,
        more: Vec<Shot>,
    },
    Picture(Picture<'p>),
    /// The one beside the page's title.
    Beside(Picture<'p>),
    Map(Map),
    Find(Find),
    Chart(Chart),
    Sorts {
        label: String,
        orders: Vec<Order>,
    },
    Counts(Vec<Count>),
    Rows(Rows<'p>),
    Table(Table<'p>),
    Board(Vec<Row<'p>>),
    /// The rows after those shown.
    More {
        to: String,
        words: String,
    },
    /// The app's own component.
    Own(&'p Element),
    Facts(Vec<Fact<'p>>),
    /// Parts of the page that open, or are side by side. `headed` ones have
    /// their title as a heading.
    Folded {
        layout: PageLayout,
        headed: bool,
        parts: Vec<(String, Vec<Part<'p>>)>,
    },
    Section(Section<'p>),
    Buttons(Buttons<'p>),
    Timeline {
        title: String,
        stages: Vec<Been>,
    },
    /// Links that look like buttons, and those that don't.
    LinkButtons(Vec<Link>),
    Links(Vec<Link>),
    Form(Form<'p>),
}

/// How the app draws a part itself: what its template made of the record,
/// with a mark wherever each of the card's pieces goes.
#[derive(Clone)]
pub(super) struct Template<'p> {
    pub card: &'p PageCard,
    pub html: Arc<str>,
}

pub(super) struct Price<'p> {
    pub now: String,
    pub was: Option<String>,
    pub drawn: Option<Template<'p>>,
}

/// The picture of a record.
#[derive(Clone)]
pub(super) enum Shot {
    Photo {
        url: String,
        shows: String,
        /// Which file it is: each link to one is different.
        file: String,
        person: bool,
    },
    /// What stands in for the picture of a person.
    Letters(String),
    /// An empty place, where many are lined up.
    Space,
}

/// One of the app's own pictures.
pub(super) struct Picture<'p> {
    pub file: Image<'p>,
    /// The one for a narrow screen.
    pub phone: Option<Image<'p>>,
    pub shows: String,
    /// Whether it is the first on its page.
    pub first: bool,
}

pub(super) struct Image<'p> {
    pub path: &'p str,
    pub width: u32,
    pub height: u32,
}

pub(super) struct Map {
    /// What its script needs.
    pub given: String,
    /// What the places are called together, when they are listed.
    pub called: Option<String>,
    pub places: Vec<Place>,
    /// Who made the maps, each with what its link says and where it leads;
    /// `None` for the service Jadpo starts with.
    pub credit: Option<Vec<(String, String)>>,
}

pub(super) struct Place {
    pub called: String,
    /// The same place on another site's map.
    pub elsewhere: String,
    pub latitude: String,
    pub longitude: String,
    /// The page of the app's own it opens.
    pub to: Option<String>,
}

pub(super) struct Find {
    pub words: String,
    /// What was picked besides, by the name its address has it under.
    pub picked: Vec<(&'static str, String)>,
    pub asks: Vec<Question>,
    /// What its questions are called together, once there are enough of them
    /// to fold away, and how many are answered.
    pub filters: Option<(String, usize)>,
    /// Whether any needs putting right.
    pub wrong: bool,
}

pub(super) struct Chart {
    pub called: String,
    pub across: String,
    pub up: String,
    pub points: Vec<Point>,
}

/// One number, and what it is of.
pub(super) struct Point {
    pub label: Said,
    /// The number, as it is written for its reader.
    pub said: String,
    pub up: f64,
    /// When it was, for a line.
    pub at: Option<f64>,
}

/// Something said, and the moment it says when it is one, which a reader is
/// shown in their own time zone.
pub(super) struct Said {
    pub text: String,
    /// As the contract writes a moment.
    pub at: Option<String>,
}

pub(super) struct Order {
    pub to: String,
    pub here: bool,
    /// Whether a table's own heading sorts by it.
    pub headed: bool,
    pub words: String,
}

pub(super) struct Count {
    pub to: String,
    pub here: bool,
    pub words: String,
    pub many: String,
}

pub(super) struct Rows<'p> {
    pub laid_out: Option<&'p PageRows>,
    pub rows: Vec<Row<'p>>,
    /// What is said when there are none.
    pub none: Option<String>,
    /// What the buttons are called that slide one row back and on.
    pub arrows: Option<(String, String)>,
}

/// One record of a list, or a card of a board.
pub(super) struct Row<'p> {
    /// Its place, which its ids are kept apart by.
    pub at: String,
    /// Whether its reader wrote it.
    pub own: bool,
    pub photo: Option<Shot>,
    pub name: Name,
    pub say: Option<String>,
    pub price: Option<Price<'p>>,
    pub facts: Vec<Fact<'p>>,
    /// What a table has for each of its columns.
    pub cells: Vec<Option<Held<'p>>>,
    /// The list a card holds.
    pub rows: Option<(Rows<'p>, Option<Box<Part<'p>>>)>,
    pub buttons: Buttons<'p>,
    pub drawn: Option<Template<'p>>,
    /// What each button that shows its result straight away makes of it.
    pub after: Vec<After<'p>>,
}

/// What a button, `<stage>.<name>`, makes of a row: `None` once it is gone.
pub(super) struct After<'p> {
    pub press: String,
    pub row: Option<Box<Row<'p>>>,
}

pub(super) struct Name {
    pub title: String,
    /// The page it opens.
    pub to: Option<String>,
    /// Whether its buttons say which row they are for.
    pub named: bool,
    pub heading: bool,
}

pub(super) struct Table<'p> {
    pub columns: Vec<Column<'p>>,
    pub rows: Vec<Row<'p>>,
    pub buttons: bool,
}

pub(super) struct Column<'p> {
    pub field: &'p str,
    pub name: String,
    pub number: bool,
    /// What sorts by it, and whether the table is sorted by it now, from
    /// the last to the first or not.
    pub sort: Option<(String, Option<bool>)>,
}

pub(super) struct Fact<'p> {
    pub field: &'p str,
    pub label: String,
    pub hint: Option<String>,
    pub held: Held<'p>,
}

/// What a field holds, as its reader is shown it.
pub(super) enum Held<'p> {
    Said(Said),
    Tag {
        said: String,
        tone: Option<PageTone>,
        drawn: Option<Template<'p>>,
    },
    Files(Vec<File>),
    Place {
        elsewhere: String,
        words: String,
    },
}

pub(super) struct File {
    pub url: String,
    pub name: String,
    /// How big it is, and of what.
    pub many: String,
    pub unit: &'static str,
}

pub(super) struct Section<'p> {
    pub title: String,
    pub say: Option<String>,
    /// Where its rows are.
    pub map: Option<Map>,
    pub rows: Option<Rows<'p>>,
    pub picture: Option<Picture<'p>>,
    pub buttons: Vec<Link>,
    pub links: Vec<Link>,
}

/// A stage a record has been through.
pub(super) struct Been {
    pub stage: String,
    pub when: Said,
    pub tone: Option<PageTone>,
}

pub(super) struct Link {
    pub to: String,
    pub words: String,
    /// Whether it is the one most people want.
    pub primary: bool,
}

/// The buttons of a record.
#[derive(Default)]
pub(super) struct Buttons<'p> {
    pub all: Vec<Button<'p>>,
    /// The row they are for: `<stage>-<place>`, and its place.
    pub row: Option<(&'static str, String)>,
    /// What those past the first are called, when they are in a menu.
    pub others: Option<String>,
}

pub(super) struct Button<'p> {
    pub stage: &'p str,
    pub name: &'p str,
    pub label: String,
    pub look: ButtonLook,
    /// What its ids are kept apart by, and the row it is for.
    pub own: String,
    pub about: Option<String>,
    /// Whether a press the connection loses is kept, whether it leads to
    /// another site, and whether it shows its result straight away.
    pub keeps: bool,
    pub leaves: bool,
    pub at_once: bool,
    /// The question whose answer the page's address holds.
    pub opens: Option<&'p str>,
    /// Why it can't be pressed yet.
    pub waits: Option<String>,
    pub asks: Vec<Question>,
    /// Those of them that depend on an answer.
    pub asked: Vec<String>,
    /// What it is called while a press only asks for more.
    pub goes_on: Option<String>,
    /// Whether it asks for anything, now or once it can be pressed, and
    /// whether that is a file.
    pub fields: bool,
    pub files: bool,
    /// What is sent with it, by name.
    pub sends: Vec<(String, String)>,
    pub dialog: Option<Dialog>,
}

/// What a button asks in.
pub(super) struct Dialog {
    pub title: String,
    pub say: Option<String>,
    /// What closes it.
    pub back: String,
    pub side: bool,
    /// Whether it is open again after a press, and says why that was
    /// refused.
    pub open: bool,
    pub refused: bool,
}

/// Something to answer.
pub(super) struct Question {
    pub id: String,
    pub name: String,
    pub label: String,
    pub hint: Option<String>,
    pub wrong: Option<String>,
    /// Whether it is the low end of a range, or the high one.
    pub low: bool,
    pub high: bool,
    pub asks: Asked,
    /// The app's own component beside its choices.
    pub element: Option<Element>,
}

/// What a question is answered with.
pub(super) enum Asked {
    Line {
        kind: Kind,
        value: String,
    },
    /// Several lines, and the most there is room for.
    Lines {
        value: String,
        room: Option<Room>,
    },
    Slider {
        ends: (i64, i64),
        said: (String, String),
        value: String,
    },
    /// Each number of stars, what it is called, and whether it is picked.
    Stars(Vec<(i64, String, bool)>),
    Code {
        most: u64,
        digits: bool,
        value: String,
    },
    Switch(bool),
    /// A whole number, stepped between two.
    Stepper {
        ends: (i64, i64),
        value: String,
    },
    /// The first day and the last: how each is sent, what it is called and
    /// the day given.
    Dates(Vec<(&'static str, String, String)>),
    /// There is nothing to choose.
    Nothing(String),
    /// One of a list that opens.
    List {
        choose: String,
        /// What is said when nothing matches, when it can be searched.
        no_match: Option<String>,
        choices: Vec<Choice>,
    },
    One {
        brief: bool,
        choices: Vec<Choice>,
    },
    /// `search` is whether a page is searched by it.
    Several {
        search: bool,
        choices: Vec<Choice>,
    },
    Basket(Basket),
    File {
        takes: String,
        accept: String,
        most: u64,
        over: String,
        held: Option<Waiting>,
    },
}

/// The kind of text a line takes.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Text,
    Email,
    Url,
    Date,
    Time,
    Moment,
    Whole,
    Decimal,
}

pub(super) struct Room {
    pub most: u64,
    /// What is said of how much is left, `{count}` in its place, and of the
    /// most there may be.
    pub left: String,
    pub limit: String,
}

pub(super) struct Choice {
    pub value: String,
    pub name: String,
    pub price: Option<String>,
    pub left: Option<String>,
    pub gone: bool,
    pub photo: Option<Shot>,
    pub picked: bool,
}

pub(super) struct Basket {
    pub lines: Vec<Line>,
    pub none: String,
    /// What it all comes to, and what that is called.
    pub total: Option<(String, String)>,
}

/// One thing there is to add to a basket, or that is in it.
pub(super) struct Line {
    /// What it is sent as.
    pub held: String,
    pub name: String,
    pub photo: Option<Shot>,
    pub price: Option<String>,
    /// How many are left, and whether that is too few.
    pub left: Option<(String, bool)>,
    /// How many are in it, and what that is called.
    pub count: Option<(String, String)>,
    /// What adds it or takes it away; none when there are none left.
    pub press: Option<String>,
}

/// A file that waits to be sent.
pub(super) struct Waiting {
    pub sealed: String,
    pub name: String,
    pub remove: String,
}

/// One step of a form, or where its answers are checked.
pub(super) struct Form<'p> {
    /// What it is called where it is sent.
    pub step: &'p str,
    /// What goes with it, by name: its key, and what the other steps were
    /// answered.
    pub sends: Vec<(String, String)>,
    pub files: bool,
    pub at: At<'p>,
    /// What its buttons are called.
    pub on: String,
    pub back: Option<String>,
}

pub(super) enum At<'p> {
    /// `first` is whether pressing return must be told to go on.
    Step { asks: Vec<Question>, first: bool },
    Check {
        above: Option<Rows<'p>>,
        change: String,
        /// Each question, by name, and how it was answered.
        answers: Vec<(&'p str, String, String)>,
        agreed: Vec<Agreed>,
    },
}

/// Something shown where the answers are checked, which is sent as it was.
#[derive(Clone)]
pub(super) struct Agreed {
    pub name: String,
    pub label: String,
    pub says: String,
    pub sent: String,
}
