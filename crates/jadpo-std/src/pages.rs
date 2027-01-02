//! What a page is drawn from (area 22, "Drawing pages"; chunk PG6): its
//! address, the route it reads and its words, in the runtime plan's route
//! table. The runtime asks the route as a browser would and draws what it
//! answered (`jadpo_runtime::http`'s `pages`), so a page can show nothing
//! its route doesn't return to this caller.

use crate::components::PageComponent;
use crate::http::CodecId;
use crate::read::ReadPlan;
use crate::translation::TranslationEntry;

/// One journey's page, or a general page (area 22, "General pages"), which
/// is always at its only stage.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePlan {
    /// As its file declares it: `PlaceOrder`.
    pub name: String,
    pub segments: Vec<PageSegment>,
    /// The route it reads, by its number in the table; `None` for a page of
    /// words alone.
    pub load: Option<u32>,
    /// The questions its address may answer, which someone sees chosen.
    #[serde(default)]
    pub chosen: Vec<String>,
    /// What search engines and shares say of it, in place of the text
    /// under its title.
    #[serde(default)]
    pub description: Option<TranslationEntry>,
    /// What such a page says after its own words, in order.
    #[serde(default)]
    pub sections: Vec<PageSection>,
    /// How those are laid out, or the texts it shows of a record; `None`
    /// for one after the other.
    #[serde(default)]
    pub layout: Option<PageLayout>,
    /// The app's own picture beside its first words.
    #[serde(default)]
    pub picture: Option<PagePicture>,
    /// The address of the `WEBSOCKET` route whose messages bring it up to
    /// date while it is open.
    pub refresh_on: Option<Vec<PageSegment>>,
    /// The field of the route's answer that holds the record's stage; `None`
    /// for a general page.
    pub stage: Option<String>,
    pub stages: Vec<PageStage>,
    /// The kinds of people it can tell apart; none for a page whose words
    /// are the same for everyone.
    pub people: Vec<PagePerson>,
    /// The API that route belongs to, whose failures' wording it says.
    pub api: String,
    /// The route's placeholder that names the record, by its place among
    /// them: what each person's `read` is given.
    pub record: u32,
    /// Whom its own words speak to, by place in `people`.
    pub made_for: Option<u32>,
    /// The people `only:` keeps it to, by place; none when it says nothing.
    pub only: Vec<u32>,
    /// The fields shown at every stage, each beside its name.
    pub facts: Vec<PageFact>,
    /// The stages its record has been through, shown at every stage.
    #[serde(default)]
    pub timeline: Option<PageTimeline>,
    /// A chart of the rows it lists.
    #[serde(default)]
    pub chart: Option<PageChart>,
    /// The picture shown at every stage.
    pub photo: Option<PagePhoto>,
    /// What its record costs.
    #[serde(default)]
    pub price: Option<PagePrice>,
    /// The field that says where its record is, on a map.
    #[serde(default)]
    pub map: Option<String>,
    /// The rows it shows, when its route returns a list.
    pub list: Option<PageList>,
    /// The cards of a board.
    pub board: Option<PageBoard>,
    /// What is said before the orders its list or its cards can be put in,
    /// and each; the first is the one it starts in.
    pub sort: Option<(TranslationEntry, Vec<PageSort>)>,
    /// Its title while the browser keeps nothing for it to show.
    pub nothing: Option<TranslationEntry>,
    /// What it is searched by.
    pub find: Option<PageFind>,
    /// What counts all that its list has.
    #[serde(default)]
    pub found: Option<PageFound>,
    /// The app's own component it is drawn with.
    pub component: Option<PageComponent>,
    /// The other pages it leads to.
    pub links: Vec<PageLink>,
}

/// The map service an app names for its pages (area 22, "Your own map
/// service"), which every map on them is then drawn from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageMaps {
    /// The style of its maps on a light page and a dark one.
    pub light: String,
    pub dark: String,
    /// Every site a map is fetched from, each once: `https://` and a host,
    /// with nothing after it.
    pub sites: Vec<String>,
    /// Who made the maps, each with the page that says so.
    pub credit: Vec<(TranslationEntry, String)>,
}

/// One part of a page of words (area 22, "A front page").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageSection {
    pub words: PageWords,
    pub picture: Option<PagePicture>,
    /// The route whose records it shows, by its number, and what it shows
    /// of them.
    pub list: Option<(u32, PageList)>,
    pub links: Vec<PageLink>,
}

/// A picture of the app's own on a page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePicture {
    /// By its place in the table's pictures.
    pub file: u32,
    /// The one a narrow screen is shown in its place.
    pub phone: Option<u32>,
    /// What it shows, for whoever can't see it.
    pub words: TranslationEntry,
}

/// Where the app's own icon is served from. No other picture is in a folder.
pub const SITE_ICONS: &str = "/_jadpo/icon/";

/// A picture the app serves for its own pages.
#[derive(Clone, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AppPicture {
    /// Where it is served: the start of its hash is in its name, so a
    /// browser can keep it for good.
    pub path: String,
    /// `image/webp`.
    pub media: String,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for AppPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({} bytes)", self.path, self.bytes.len())
    }
}

/// How many there are of what a page lists (area 22, "How many there are").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageFound {
    /// The route that counts them, by its number, and what its answer is
    /// read with.
    pub route: u32,
    pub output: CodecId,
    pub words: TranslationEntry,
}

/// What every page of the app has (area 22, "On every page").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageSite {
    /// The setting that holds the app's own address, when no browser
    /// session says it.
    #[serde(default)]
    pub origin: Option<String>,
    /// What the site is called.
    pub name: TranslationEntry,
    /// What is said above it to everyone, such as an offer.
    #[serde(default)]
    pub notice: Option<TranslationEntry>,
    /// What draws the header and the footer in place of Jadpo.
    #[serde(default)]
    pub header_drawn: Option<PageCard>,
    #[serde(default)]
    pub footer_drawn: Option<PageCard>,
    pub header: Vec<PageLink>,
    /// Those down the side of a wide screen.
    #[serde(default)]
    pub sidebar: Vec<PageLink>,
    pub footer: Vec<PageLink>,
    /// Those above the site's name, which take turns.
    #[serde(default)]
    pub notices: Vec<PageLink>,
    /// The headings that some of the footer's links are under.
    #[serde(default)]
    pub groups: Vec<TranslationEntry>,
    /// Jadpo's own words for getting around: `page_menu` when a narrow
    /// screen folds links away, `page_skip`, `page_language` when there is a
    /// language to pick, `page_breadcrumbs`, `page_home` and
    /// `page_notices_stop`.
    pub own: FormWords,
    /// Whether a page leads to those above it.
    #[serde(default)]
    pub breadcrumbs: bool,
    #[serde(default)]
    pub search: Option<PageSearch>,
    /// The languages a reader can pick, each with what it calls itself; none
    /// when there is only one.
    #[serde(default)]
    pub languages: Vec<(u32, String)>,
    /// A route that a browser session can call, by which each page tells
    /// whether whoever opened it is signed in; `None` when no link asks.
    pub session: Option<u32>,
    /// The languages its words are in, as the app's are.
    pub locales: crate::locale::LocalePlan,
}

impl PageSite {
    /// Its links, those of the header first, then the sidebar's, the
    /// footer's and the notices.
    pub fn links(&self) -> impl Iterator<Item = &PageLink> {
        let sides = self.header.iter().chain(&self.sidebar);
        sides.chain(&self.footer).chain(&self.notices)
    }
}

/// The search at the top of every page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageSearch {
    /// The address of the page that shows what is found, and which of its
    /// answers is typed.
    pub to: String,
    pub answer: String,
    pub words: TranslationEntry,
}

/// One of the other pages a page leads to.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageLink {
    pub words: TranslationEntry,
    /// The other page's address.
    pub to: String,
    /// What fills that in from the record its page is about.
    #[serde(default)]
    pub opens: Option<PageOpens>,
    /// Whether it looks like a button, and like the one most people want.
    pub primary: Option<bool>,
    /// How many there are of what it leads to.
    pub count: Option<PageLinkCount>,
    /// The route it calls, for a button on every page, which then leads to
    /// `to`.
    pub press: Option<u32>,
    /// Whether it is for people signed in, or only for those who aren't;
    /// `None` for everyone.
    pub signed_in: Option<bool>,
    /// The icon in front of its words, by its name in the page's styles.
    #[serde(default)]
    pub icon: Option<String>,
    /// Which of the footer's headings it is under.
    #[serde(default)]
    pub group: Option<u32>,
}

/// How many there are of what a link on every page leads to.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageLinkCount {
    /// The route that says it, the type that returns and its field that
    /// holds the number.
    pub route: u32,
    pub output: CodecId,
    pub shows: String,
    /// What the link says when there are any.
    pub words: TranslationEntry,
}

/// The picture a page shows of a record (area 22, "Photos").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePhoto {
    /// The field that holds the file.
    pub field: String,
    /// What it shows, for whoever can't see it.
    pub words: TranslationEntry,
    /// The answer of one of the page's buttons whose choice's picture takes
    /// its place.
    pub follows: Option<String>,
    /// The pictures after it.
    #[serde(default)]
    pub more: Option<Box<PagePhotos>>,
    /// Whether it is of someone who uses the app, whose initials stand in
    /// for one they don't have.
    #[serde(default)]
    pub person: bool,
}

/// The rest of a record's pictures (area 22, "Several photos").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePhotos {
    /// The record's field that lists them.
    pub field: String,
    pub photo: PagePhoto,
}

/// What a record costs (area 22, "Prices").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePrice {
    pub field: String,
    /// The field that holds what it cost before, and what is said of that.
    pub was: Option<(String, TranslationEntry)>,
    /// What draws it in place of Jadpo.
    #[serde(default)]
    pub drawn: Option<PageCard>,
}

/// One field of a page's record, shown beside its name.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageFact {
    pub field: String,
    pub label: TranslationEntry,
    /// For an enum, what each of its values is called.
    pub values: Option<TranslationEntry>,
    /// What explains it, a press away.
    #[serde(default)]
    pub hint: Option<TranslationEntry>,
    /// Whether it is text, which a page may have a layout for.
    #[serde(default)]
    pub text: bool,
    /// For a stage, what each value it can have means for its record.
    #[serde(default)]
    pub tones: Vec<(String, PageTone)>,
    /// For an enum, what draws each of its values in place of Jadpo.
    #[serde(default)]
    pub drawn: Option<PageCard>,
}

/// What a stage means for its record, as its journey says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageTone {
    /// Somebody has something to do.
    Waits,
    /// It ended as the person hoped.
    Goal,
    /// It ended another way.
    Stopped,
}

/// The stages a page's record has been through (area 22, "Showing
/// records").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageTimeline {
    /// The record's field that lists them.
    pub field: String,
    /// The fields of each that hold the stage and when it was.
    pub stage: String,
    pub at: String,
    /// The heading over them.
    pub words: TranslationEntry,
    pub tones: Vec<(String, PageTone)>,
}

/// A chart of the rows a page lists.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageChart {
    /// The fields of each row it goes along, and that hold its numbers.
    pub across: String,
    pub up: String,
    /// What it is of, and what each of those is called.
    pub words: TranslationEntry,
    pub across_words: TranslationEntry,
    pub up_words: TranslationEntry,
}

/// How a page lays out what it says at length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageLayout {
    Accordion,
    Tabs,
    Columns,
}

/// How a list's rows are laid out, when it isn't one under the other.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageRows {
    /// Cards side by side.
    Grid,
    /// Those cards in one row, which slides sideways.
    Row,
    /// What people wrote to each other: the field that says who wrote each.
    Messages(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageList {
    /// The field of the page's record that holds the rows; `None` when they
    /// are all its route returns.
    pub field: Option<String>,
    pub item: CodecId,
    /// The app's own card for each row, when it is drawn as one.
    #[serde(default)]
    pub card: Option<PageCard>,
    /// The same, for each row when it is a table.
    #[serde(default)]
    pub row: Option<PageCard>,
    /// How the rows are laid out.
    #[serde(default)]
    pub laid_out: Option<PageRows>,
    /// What each row is called, and the text under that.
    pub each: PageWords,
    /// What is said when there are none; a board's card with no rows says
    /// nothing.
    pub none: Option<TranslationEntry>,
    /// The page a row opens.
    pub opens: Option<PageOpens>,
    pub photo: Option<PagePhoto>,
    /// What each costs.
    #[serde(default)]
    pub price: Option<PagePrice>,
    /// The field that says where each is, on a map above them.
    #[serde(default)]
    pub map: Option<String>,
    /// The fields each shows beside their names.
    pub facts: Vec<PageFact>,
    /// What can be done with each.
    pub buttons: Vec<PageButton>,
    /// The field of the route's input that asks for the rows after, and the
    /// link to them.
    pub more: Option<(String, TranslationEntry)>,
}

/// The app's own component that draws a part of a page in place of Jadpo's,
/// such as each card (area 22, "Changing how a part is drawn").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageCard {
    /// The class of each one: `component-mug-card`.
    pub class: String,
    /// Its template's callable, given the record when `given` says so, the
    /// language, each of `written` in it, and a mark for each of `pieces`.
    pub template: u32,
    /// Whether it is given anything: a header, a footer and a price are the
    /// same for every record.
    pub given: bool,
    pub written: Vec<TranslationEntry>,
    /// The pieces of Jadpo's own it puts somewhere, by name.
    pub pieces: Vec<String>,
}

/// What staff work from (area 22, "Boards"; chunk PG9): a card for each
/// record the page's route returns.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageBoard {
    pub item: CodecId,
    /// As [`PageList::card`].
    #[serde(default)]
    pub card_drawn: Option<PageCard>,
    /// What each card is called, and the text under that.
    pub card: PageWords,
    /// What is said when there are none.
    pub none: TranslationEntry,
    pub opens: Option<PageOpens>,
    pub photo: Option<PagePhoto>,
    pub facts: Vec<PageFact>,
    pub buttons: Vec<PageButton>,
    /// The field that says where each card's record is, on one map of them
    /// all.
    #[serde(default)]
    pub map: Option<String>,
    /// The list each card holds.
    pub rows: Option<PageList>,
    pub count: Option<PageCounts>,
    /// As [`PageList::more`].
    pub more: Option<(String, TranslationEntry)>,
}

/// How many cards there are at each value of an enum.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageCounts {
    pub field: String,
    pub values: Vec<String>,
    /// What each value is called, and all of them.
    pub words: TranslationEntry,
    pub all: TranslationEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageSort {
    pub name: String,
    pub field: String,
    pub desc: bool,
    pub words: TranslationEntry,
}

/// An address each row fills in for itself.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageOpens {
    pub segments: Vec<PageSegment>,
    /// The field of the row that gives each placeholder.
    pub from: Vec<(String, String)>,
    /// The page's questions the row answers, and the field that does.
    #[serde(default)]
    pub chosen: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageFind {
    pub fields: Vec<PageField>,
    /// What picking nothing is called, for each of `fields` with words for
    /// it, by name.
    pub any: Vec<(String, TranslationEntry)>,
    /// The button that searches.
    pub find: TranslationEntry,
}

/// What a journey asks before there is a record (area 22, "Forms"; chunk
/// PG6b), at an address of its own.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageForm {
    /// The journey's name.
    pub name: String,
    /// The page's address up to its first placeholder.
    pub path: Vec<String>,
    /// The page it opens: its address, and the field of the route's answer
    /// that gives each placeholder.
    pub opens: Vec<PageSegment>,
    pub from: Vec<(String, String)>,
    /// The questions its address may answer, which someone sees chosen.
    #[serde(default)]
    pub chosen: Vec<String>,
    /// The route the answers are sent to, by its number, and its API.
    pub submit: u32,
    pub api: String,
    pub steps: Vec<PageStep>,
    /// The title where the answers are checked, and the button that sends
    /// them.
    pub check: TranslationEntry,
    pub send: TranslationEntry,
    /// The code of each refusal the person can put right, and the answer to
    /// go back to.
    pub refused: Vec<(String, String)>,
    /// What is shown beside the answers as they are checked, and sent with
    /// them.
    pub agreed: Vec<PageAgreed>,
    /// What is listed above the answers as they are checked.
    #[serde(default)]
    pub shows: Option<PageChecked>,
}

/// What a form lists as its answers are checked, such as what is in the
/// basket (area 22, "Showing what they are about to send").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageChecked {
    /// The route that returns it, by its number, and the answers its path is
    /// filled from.
    pub route: u32,
    pub given: Vec<String>,
    pub list: PageList,
}

/// A field of a form's input that nobody fills in, such as what they will
/// pay (area 22, "A price that may change before they pay"; chunk PG10).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageAgreed {
    /// The field of the form's input.
    pub name: String,
    /// The route that says it, by its number, what its answer is read with,
    /// and the field of that.
    pub route: u32,
    pub output: CodecId,
    pub shows: String,
    /// The route's placeholders that answers fill.
    pub given: Vec<String>,
    pub label: TranslationEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageStep {
    pub name: String,
    pub words: PageWords,
    pub fields: Vec<PageField>,
}

/// One answer a page asks for.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageField {
    /// The field of the route's input.
    pub name: String,
    pub codec: CodecId,
    pub label: TranslationEntry,
    pub hint: Option<TranslationEntry>,
    /// The field of what a button is on that this starts as.
    pub starts_as: Option<String>,
    pub asks: Asks,
    /// What it is when nobody answers, its `default:`, as a page sends it.
    #[serde(default)]
    pub default: Option<String>,
    /// The least and the most a whole number may be, when it has both.
    #[serde(default)]
    pub limits: Option<(i64, i64)>,
    /// The most characters text may have.
    #[serde(default)]
    pub most: Option<u64>,
    #[serde(default)]
    pub shown_as: Option<Control>,
    /// Whether leaving it at `default` is leaving it unanswered, as a
    /// slider that is always somewhere has no other way to be.
    #[serde(default)]
    pub open: bool,
    /// Whether all it takes is digits.
    #[serde(default)]
    pub digits: bool,
    /// The low end of a range, whose high end is the next answer; and, of
    /// that one, the name of the low end.
    #[serde(default)]
    pub low: bool,
    #[serde(default)]
    pub from: Option<String>,
}

/// What an answer is given with, where its type alone can't say:
/// `Control.slider`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Control {
    /// A whole number, by where it is between two others.
    Slider,
    /// A whole number from 1, by how many stars.
    Stars,
    /// Text of one length, a box for each character.
    Code,
}

impl Control {
    pub const NAME: &'static str = "Control";
    pub const NAMES: [(&'static str, Control); 3] = [
        ("slider", Control::Slider),
        ("stars", Control::Stars),
        ("code", Control::Code),
    ];
}

/// How an answer is given.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Asks {
    Text,
    Email,
    Url,
    Date,
    /// A time of day; a date and a time of day; and a date range's first and
    /// last day, each sent under a name of its own.
    Time,
    Moment,
    Dates,
    /// A whole number, sent as JSON's own when `number`, as text otherwise.
    Whole {
        number: bool,
    },
    Decimal,
    Flag,
    /// One of an enum's values: what each is sent as, and called.
    Value {
        values: Vec<String>,
        words: TranslationEntry,
    },
    /// Another record, from those a route lists.
    Record(Box<PageChoices>),
    /// As many of `of` as are ticked, `of` being one of an enum's values or
    /// a record.
    Several(Box<Asks>),
    Basket(Box<PageBasket>),
    File(PageFile),
}

/// Where a file someone sends from a page goes (area 22, "Sending a file";
/// chunk PG14).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageFile {
    /// The route that gives it a slot, by its number.
    pub route: u32,
    /// The connection it is kept in, and the field it is for:
    /// `Claim.receipt`.
    pub store: String,
    pub field: String,
    /// The most bytes it may hold, and the `FileType` variants it may be;
    /// empty for any.
    pub max_size: u64,
    pub types: Vec<String>,
}

/// What someone picks from a route's list, and how many of each (area 22,
/// "Forms"; chunk PG10).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageBasket {
    pub choices: PageChoices,
    /// The fields of a row that hold the record's id and how many, and
    /// whether that is sent as a JSON number.
    pub id: String,
    pub count: String,
    pub number: bool,
    pub add: TranslationEntry,
    pub counted: TranslationEntry,
    pub remove: TranslationEntry,
    /// What the price of them all is called.
    pub total: Option<TranslationEntry>,
    /// What is said when fewer are left than were picked.
    pub short: Option<TranslationEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageChoices {
    /// The route, by its number, and what each it lists is read with.
    pub route: u32,
    pub item: CodecId,
    /// The route's placeholders that earlier answers fill.
    pub given: Vec<String>,
    /// The fields of one that hold its id and its name, and those that say
    /// what it costs and how many are left.
    pub id: String,
    pub name: String,
    pub price: Option<String>,
    pub left: Option<PageLeft>,
    pub photo: Option<PagePhoto>,
    /// The app's own component they are drawn with, beside Jadpo's.
    #[serde(default)]
    pub component: Option<Box<PageComponent>>,
    /// Whether the first that can be chosen is, to begin with.
    #[serde(default)]
    pub first: bool,
    /// What is said when there is nothing to choose.
    pub none: TranslationEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageLeft {
    pub field: String,
    pub some: TranslationEntry,
    pub none: TranslationEntry,
}

/// Where a page sends someone it needs signed in (area 22, "Signing in from
/// a page"; chunk PG6b): the routes sign-in generates, by number, which the
/// page calls as an app's own would.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SignInPage {
    /// The API those routes are in, whose failures' wording it says.
    pub api: String,
    pub email: Option<SignInByEmail>,
    pub providers: Vec<SignInWith>,
    /// What the application's Android app is called, `com.leaf.shop`, when a
    /// provider can give it a token: a provider's sign-in ends in a browser,
    /// which then opens the app by this name.
    pub android: Option<String>,
    /// The routes that sign someone in to the Android app with a passkey.
    pub passkey: Option<SignInWithPasskey>,
}

/// What gives the Android app a token for a passkey.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SignInWithPasskey {
    pub options: u32,
    pub answer: u32,
}

/// A provider someone can sign in with, and the routes that do it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SignInWith {
    /// As people know it: `Google`.
    pub name: String,
    pub start: u32,
    pub callback: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct SignInByEmail {
    pub ask: u32,
    pub confirm: u32,
    /// What trades a code for an API token, which an app of its own keeps;
    /// none when the program issues no tokens.
    pub redeem: Option<u32>,
    /// The path the email's link opens, by segment.
    pub link: Vec<String>,
}

/// A phone's app that links to the site open in (area 22, "Opening links in
/// the app"; chunk PG27).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct AppLinks {
    /// `com.leaf.shop`.
    pub application_id: String,
    /// The SHA-256 of each certificate it is signed with: `14:6D:…`.
    pub certificates: Vec<String>,
    /// Whether the app signs people in with the site's passkeys, which a
    /// phone lets it use only when the site says so.
    pub passkeys: bool,
    /// Each page's address, and whether the app has that page. The first
    /// that an address is one of decides, so a fixed part comes before a
    /// placeholder.
    pub pages: Vec<(Vec<PageSegment>, bool)>,
}

impl AppLinks {
    /// Whether the app opens `address`, a path with or without what it is
    /// searched by.
    pub fn opens(&self, address: &str) -> bool {
        let path = address.split(['?', '#']).next().unwrap_or_default();
        let Some(path) = path.strip_prefix('/') else {
            return false;
        };
        let parts: Vec<&str> = match path {
            "" => Vec::new(),
            path => path.split('/').collect(),
        };
        let is = |segments: &[PageSegment]| {
            segments.len() == parts.len()
                && segments
                    .iter()
                    .zip(&parts)
                    .all(|(segment, part)| match segment {
                        PageSegment::Fixed(text) => text == part,
                        PageSegment::Param(_) => !part.is_empty(),
                    })
        };
        self.pages
            .iter()
            .find(|(segments, _)| is(segments))
            .is_some_and(|(_, has)| *has)
    }

    /// What the site says of the app, which a phone reads before it opens
    /// the site's links in it.
    pub fn vouches(&self) -> String {
        let mut relation = vec!["delegate_permission/common.handle_all_urls"];
        if self.passkeys {
            relation.push("delegate_permission/common.get_login_creds");
        }
        serde_json::json!([{
            "relation": relation,
            "target": {
                "namespace": "android_app",
                "package_name": self.application_id,
                "sha256_cert_fingerprints": self.certificates,
            },
        }])
        .to_string()
    }
}

/// Where a phone looks for what [`AppLinks::vouches`] says.
pub const ASSET_LINKS: &str = "/.well-known/assetlinks.json";

/// The address of [`SignInPage`].
pub const SIGN_IN: &str = "sign-in";

/// The newest of Jadpo's looks, which are numbered from 1. An app keeps the
/// one its `theme: { look: }` names, or the first, whatever comes after it.
pub const NEWEST_LOOK: u32 = 1;

/// The colours of Jadpo's look by the names CSS has them under, `--brand`
/// (area 22, "Your own CSS"), with each one's light shade.
pub const LOOK_COLOURS: [(&str, [u8; 3]); 14] = [
    ("brand", [0x0b, 0x7a, 0x63]),
    ("on-brand", [0xff, 0xff, 0xff]),
    ("brand-hover", [0x01, 0x64, 0x50]),
    ("mark", [0x0b, 0x7a, 0x63]),
    ("page", [0xff, 0xff, 0xff]),
    ("panel", [0xf6, 0xf6, 0xf6]),
    ("line", [0xe4, 0xe4, 0xe4]),
    ("edge", [0x86, 0x86, 0x86]),
    ("text", [0x17, 0x17, 0x17]),
    ("muted", [0x5e, 0x5e, 0x5e]),
    ("second", [0xec, 0xec, 0xec]),
    ("second-hover", [0xd7, 0xd7, 0xd7]),
    ("error", [0xb3, 0x21, 0x2a]),
    ("error-soft", [0xfd, 0xee, 0xee]),
];

/// The sizes every app's CSS has, in pixels at the browser's usual text
/// size.
pub const LOOK_SIZES: [(&str, u32); 10] = [
    ("size-4", 4),
    ("corner", 8),
    ("size-8", 8),
    ("size-12", 12),
    ("size-14", 14),
    ("size-16", 16),
    ("size-24", 24),
    ("size-32", 32),
    ("size-48", 48),
    ("size-64", 64),
];

/// The classes of what Jadpo draws, which an app's CSS may style. They are
/// kept from release to release.
pub const LOOK_CLASSES: [&str; 91] = [
    "across",
    "arrows",
    "turns",
    "groups",
    "file",
    "attached",
    "columns",
    "grid",
    "messages",
    "own",
    "breadcrumbs",
    "languages",
    "search",
    "sidebar",
    "skip",
    "done",
    "notice",
    "range",
    "slide",
    "over",
    "ends",
    "stars",
    "code",
    "combo",
    "at",
    "switch",
    "stepper",
    "minus",
    "plus",
    "records",
    "tag",
    "person",
    "timeline",
    "chart",
    "front",
    "picked",
    "beside",
    "picture",
    "menu",
    "opens",
    "found",
    "site",
    "home",
    "nav",
    "foot",
    "basket",
    "board",
    "counts",
    "sorts",
    "count",
    "first",
    "line",
    "name",
    "total",
    "facts",
    "find",
    "links",
    "map",
    "destructive",
    "dialog",
    "side",
    "accordion",
    "filters",
    "others",
    "explain",
    "tabs",
    "more",
    "rows",
    "answers",
    "buttons",
    "choice",
    "choices",
    "field",
    "hint",
    "label",
    "left",
    "link",
    "needs",
    "none",
    "photo",
    "photos",
    "cost",
    "brief",
    "price",
    "primary",
    "quiet",
    "refused",
    "secondary",
    "step",
    "wrong",
    "page-sign-in",
];

/// The class of the pages of the journey `name`: `PlaceOrder` is
/// `page-place-order`.
pub fn page_class(name: &str) -> String {
    class("page", name)
}

/// The class of the component `name`: `ErrandPiles` is
/// `component-errand-piles`.
pub fn component_class(name: &str) -> String {
    class("component", name)
}

fn class(of: &str, name: &str) -> String {
    let mut out = of.to_string();
    for letter in name.chars() {
        if letter.is_uppercase() {
            out.push('-');
        }
        out.extend(letter.to_lowercase());
    }
    out
}

/// What Jadpo itself says around a form (`jadpo: { page_continue: }`).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FormWords {
    pub app_name: String,
    /// By the message's name.
    pub entries: Vec<TranslationEntry>,
}

/// What pages say of a failure (area 10, "Failures for client apps"): the
/// wording client apps are sent, which the page fills in itself.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageRefusal {
    /// The API whose routes answer with it.
    pub api: String,
    pub code: String,
    /// The failure's identity key, for its fields' codecs; `None` for one
    /// of Jadpo's own.
    pub failure: Option<String>,
    /// Its wording in each language; its parameters are the fields any of
    /// them writes, each made text for the reader first.
    pub words: TranslationEntry,
}

/// Something a page's reader can do at a stage (area 22, "Buttons").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageButton {
    pub name: String,
    /// The route a press calls, by its number; `None` for one that only
    /// leaves for the address the page's own route answered with.
    pub route: Option<u32>,
    /// The other site it leaves for once its route has answered (chunk
    /// PG11).
    #[serde(default)]
    pub leaves_for: Option<PageLeave>,
    pub look: ButtonLook,
    /// What it asks in a dialog before its route is called (area 22,
    /// "Asking first").
    #[serde(default)]
    pub dialog: Option<PageDialog>,
    /// The people it is shown to, by place in the page's `people`; `None`
    /// for everyone who opens the page.
    pub people: Option<Vec<u32>>,
    /// The yes-or-no field that has to be true before it can be pressed,
    /// of each row of the list named first when there is one, and what the
    /// page says until it is.
    pub needs: Option<PageNeed>,
    pub words: TranslationEntry,
    /// What the page someone sees next says once it has worked.
    #[serde(default)]
    pub done: Option<TranslationEntry>,
    /// What it asks before it is pressed.
    pub fields: Vec<PageField>,
    /// The code of each refusal that goes back to an answer, and which.
    pub refused: Vec<(String, String)>,
    /// The field of its row that gives each placeholder of the route which
    /// the page's own address doesn't.
    pub from: Vec<(String, String)>,
    /// Those the board's card that holds its row fills, the same way.
    pub above: Vec<(String, String)>,
    /// The field of its board's card that holds a stage, and the stages it
    /// is offered at.
    pub at: Option<(String, Vec<String>)>,
    /// The page it opens once it has worked, its placeholders the page's
    /// own; `None` for the same page again.
    pub goes_to: Option<Vec<PageSegment>>,
    /// Whether a press the connection loses is kept, to send later.
    pub keep_offline: bool,
    /// What is shown as it is pressed, before its route has answered (area
    /// 22, "Showing the result straight away").
    #[serde(default)]
    pub at_once: Option<PageAtOnce>,
}

/// What a button's row, card or record holds once it has worked.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageAtOnce {
    /// The fields that change, each with what it becomes.
    Fields(Vec<(String, PageBecomes)>),
    /// Its row or its card isn't there any more.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageBecomes {
    Nothing,
    Bool(bool),
    /// A value of an enum, by its name.
    Variant(String),
}

/// Something each browser holds between visits, with nobody signed in.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageKept {
    /// The placeholder it fills.
    pub name: String,
    /// The route that makes one, by its number.
    pub made_by: u32,
    pub seconds: u64,
    /// The code of each failure after which it is let go of.
    pub renewed_on: Vec<String>,
}

/// Where a button leaves for (area 22, "Leaving for another site").
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageLeave {
    /// The field of the route's answer that holds the address.
    pub field: String,
    /// The setting that holds the one site it may be on, by its number and
    /// its name.
    pub only: u32,
    pub setting: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageNeed {
    pub list: Option<String>,
    pub field: String,
    pub words: TranslationEntry,
}

/// One kind of person a page speaks to.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PagePerson {
    /// As policy writes them: `Claim.manager_id`, `FinanceRole.payer`.
    pub written: String,
    /// The record by its `id`, held to the grants that name them alone: the
    /// caller is one of them when it finds the record.
    pub read: ReadPlan,
}

/// One part of a page's address.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PageSegment {
    Fixed(String),
    /// A placeholder, by name: handed to the route as it was sent, which
    /// decodes it.
    Param(String),
}

/// What a page says when its record is at one stage.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageStage {
    /// The enum's value: `placed`.
    pub name: String,
    /// The words of whoever the page is made for, or of everyone.
    pub words: PageWords,
    /// The words of each person this stage waits for, by place in the
    /// page's `people`, ahead of the page's own.
    pub turn: Vec<(u32, PageWords)>,
    /// The words of anyone else with some of their own, after them.
    pub seen_by: Vec<(u32, PageWords)>,
    /// What everybody else reads, when that isn't the page's own.
    pub others: Option<PageWords>,
    /// What can be done here, in the order written.
    pub buttons: Vec<PageButton>,
    /// The field its map is of here, in place of the page's own.
    #[serde(default)]
    pub map: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageWords {
    pub title: TranslationEntry,
    pub say: Option<TranslationEntry>,
}

/// How many questions a search has before they fold away on a phone.
pub const FOLDED: usize = 3;

/// How many buttons a row or a card has beside each other. With more, those
/// after its first are in a menu.
pub const BESIDE: usize = 2;

/// How a button looks: its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum ButtonLook {
    /// The one most people want.
    Primary,
    Secondary,
    /// One that deletes or cancels.
    Destructive,
}

impl ButtonLook {
    pub fn class(self) -> &'static str {
        match self {
            ButtonLook::Primary => "primary",
            ButtonLook::Secondary => "secondary",
            ButtonLook::Destructive => "destructive",
        }
    }
}

/// The dialog a button opens.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageDialog {
    pub words: PageWords,
    /// Whether it opens at the side of a wide screen, not in its middle.
    pub side: bool,
}

impl PageButton {
    /// Whether a reader who is each of `people` is shown it.
    pub fn shown_to(&self, people: &[u32]) -> bool {
        self.people
            .as_ref()
            .is_none_or(|shown| shown.iter().any(|person| people.contains(person)))
    }
}

impl PageStage {
    /// The words for a reader who is each of `people`, by place, on a page
    /// made for `made_for`: a person whose turn it is reads that, whoever
    /// else they are.
    pub fn words_for(&self, people: &[u32], made_for: Option<u32>) -> &PageWords {
        let theirs = |listed: &'_ [(u32, PageWords)]| {
            listed
                .iter()
                .position(|(person, _)| people.contains(person))
        };
        if let Some((_, words)) = theirs(&self.turn).and_then(|at| self.turn.get(at)) {
            return words;
        }
        if made_for.is_none_or(|person| people.contains(&person)) {
            return &self.words;
        }
        theirs(&self.seen_by)
            .and_then(|at| self.seen_by.get(at))
            .map(|(_, words)| words)
            .or(self.others.as_ref())
            .unwrap_or(&self.words)
    }
}

impl PagePlan {
    /// Whether it has a map: of its record, at any stage, of its rows or
    /// its cards, or of what one of its sections lists.
    pub fn has_map(&self) -> bool {
        let sections = self.sections.iter().filter_map(|held| held.list.as_ref());
        let mut lists = self.list.iter().chain(sections.map(|(_, list)| list));
        self.map.is_some()
            || self.stages.iter().any(|stage| stage.map.is_some())
            || self.board.as_ref().is_some_and(|board| board.map.is_some())
            || lists.any(|list| list.map.is_some())
    }

    /// Each of its buttons, at every stage and in every row.
    pub fn buttons(&self) -> impl Iterator<Item = &PageButton> {
        let stages = self.stages.iter().map(|stage| &stage.buttons);
        let rows = self.list.iter().map(|list| &list.buttons);
        let cards = self.board.iter().flat_map(|board| {
            let rows = board.rows.iter().map(|rows| &rows.buttons);
            std::iter::once(&board.buttons).chain(rows)
        });
        stages.chain(rows).chain(cards).flatten()
    }

    /// Whether a press of one of its buttons is the page's script's to send:
    /// it may be kept for later, or its result is shown straight away.
    pub fn keeps_presses(&self) -> bool {
        self.buttons()
            .any(|button| button.keep_offline || button.at_once.is_some())
    }

    /// Whether something on it is sent to its own address.
    pub fn is_sent_to(&self) -> bool {
        let board = self.board.iter();
        let offers = board.clone().any(|board| !board.buttons.is_empty());
        let rows = board
            .filter_map(|board| board.rows.as_ref())
            .chain(&self.list)
            .any(|list| !list.buttons.is_empty());
        let calls = self.component.as_ref();
        let calls = calls.is_some_and(|component| !component.calls.is_empty());
        offers || rows || calls || self.stages.iter().any(|stage| !stage.buttons.is_empty())
    }

    /// `GET /orders/{order_id}`, as a route's label is written.
    pub fn label(&self, method: &str) -> String {
        let path: String = self
            .segments
            .iter()
            .map(|segment| match segment {
                PageSegment::Fixed(text) => format!("/{text}"),
                PageSegment::Param(name) => format!("/{{{name}}}"),
            })
            .collect();
        format!("{method} {}", if path.is_empty() { "/" } else { &path })
    }
}
