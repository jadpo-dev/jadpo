//! Which pages have something for a script to do, and what it says there
//! (area 22, "Pages with a script"; chunk PG8), in the runtime plan's route
//! table. The script is `jadpo-runtime`'s own (`http/page.js`).

/// The pages that are sent the script.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PageScript {
    /// The journeys whose pages need it, by name.
    pub journeys: Vec<String>,
    /// What it says in each of the application's languages, by the
    /// language's place among `Locale`'s variants.
    pub words: Vec<(u32, Vec<ScriptWord>)>,
    /// The database what those pages were sent is kept in for an hour, for a
    /// report of what went wrong in a browser (chunk PG16); `None` for an
    /// app with none, whose reports say that part is missing.
    #[serde(default)]
    pub store: Option<String>,
}

/// One thing the script says.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ScriptWord {
    /// Its message without `page_`: `lost` for `jadpo: { page_lost: }`.
    pub name: String,
    pub text: String,
}
