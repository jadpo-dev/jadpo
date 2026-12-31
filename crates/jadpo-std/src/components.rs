//! What a page's component is drawn from (area 22, "An app's own
//! components"; chunk PG8), in the runtime plan's route table: its
//! template's callable, what its script is given, and the script itself,
//! which each host serves from the plan.

use crate::translation::TranslationEntry;

/// The component of one page.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageComponent {
    /// Its script, by place among the table's `components`, when it has one.
    pub script: Option<u32>,
    /// The class of the element it is drawn in: `component-piles`.
    pub class: String,
    /// Its template's callable, given what the page's route answered, the
    /// language, and each of `written` in it.
    pub template: u32,
    pub written: Vec<TranslationEntry>,
    /// Whether its script asks for what the page's route answered.
    pub data: bool,
    /// Each of its words the script reads. One with something to fill in
    /// is a function there.
    pub words: Vec<(String, TranslationEntry)>,
    pub settings: Vec<(String, Setting)>,
    /// For a route that returns a `Page`: what asks it for the items after
    /// those shown, and what the link to them is called.
    pub more: Option<(String, TranslationEntry)>,
    /// For a route that returns a list: what the page says in its place
    /// when there is nothing in it.
    pub none: Option<TranslationEntry>,
    pub calls: Vec<PageCall>,
}

/// What something that can be set about a component is.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Setting {
    Int(i64),
    Text(String),
    Bool(bool),
}

/// A route a component's script may call.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageCall {
    /// What the script calls it: `move`.
    pub name: String,
    /// The route, by its number, which no browser is told.
    pub route: u32,
    /// The names sent that fill the route's path, and those in its body.
    pub path: Vec<String>,
    pub fields: Vec<String>,
}

/// A component's script, as it is served.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ComponentScript {
    /// What Jadpo's own script knows it by: `errands.piles`.
    pub name: String,
    /// Where it is served: the start of its SHA-256 is in its name, so a
    /// browser can keep it for good.
    pub path: String,
    /// All of its SHA-256, by which a page's policy lets it in.
    pub hash: [u8; 32],
    pub text: String,
}
