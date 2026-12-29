//! The standard library's data tables (docs/compiler-runtime.md §2.1),
//! each generated once from its source and committed; regenerating one is
//! a change of its own, and each file's header says what it came from.
//! `jadpo-std` reads them and re-exports them where its callers name them,
//! so they compile once, not every time `jadpo-std` changes.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::unimplemented
    )
)]

/// Address formats by country, from libaddressinput (area 19).
pub mod addresses;
/// Every fully-qualified emoji, from Unicode's emoji-test.txt (area 19).
pub mod emoji;
/// What each language calls itself, from CLDR (area 22).
pub mod language_names;
/// Matter 1.6's clusters and device types, as Jadpo types them (area 19).
pub mod matter;
/// Person-name formats by locale, from CLDR (area 19).
pub mod person_names;
/// Every region's numbering plan, from libphonenumber (area 19).
pub mod phones;
/// Countries, subdivisions, languages and scripts, from CLDR, ISO 639-2
/// and ISO 15924 (area 19).
pub mod places;
/// Postal code patterns by country, from libaddressinput (area 19).
pub mod postal_codes;
/// The `Zone` and `Locale` enums' variants, from the IANA time zone
/// database and CLDR (area 10).
pub mod zones;
