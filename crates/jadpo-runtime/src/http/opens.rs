//! A part of a page behind a button, such as the menu a narrow screen has at
//! its top (area 22, "A header and footer").
//!
//! It is a `details`: it opens and closes with no script and from a keyboard,
//! and a screen reader says which it is. On a page with Jadpo's script,
//! Escape and a press anywhere else close it too, and Escape puts whoever was
//! inside back on the button. The class `opens` holds what every one of them
//! looks like; `class` is for what is one's own.

/// `inside`, one element of finished HTML, behind a button that says `words`,
/// escaped already.
pub(super) fn opens(class: &str, words: &str, inside: &str) -> String {
    format!("<details class=\"opens {class}\"><summary>{words}</summary>{inside}</details>")
}
