//! Area 2, "A map literal" (chunk Q13): `["key": value]` written where a
//! map is expected takes the map type of its place, its keys and values
//! checked as that map's; a key is a literal or an enum variant
//! (`type.map_literal_key`), each written once (`type.invalid_literal`),
//! a named map's lengths are checked while compiling, and a constant can
//! hold one.

use crate::support;

use jadpo_db::{Database, Layout};
use jadpo_diag::Diagnostic;

const NAMES: &str = "type Label = Text {\n    min_length: 1\n}\n\ntype Weight = Int {\n    min: 0\n}\n\ntype Region = Enum {\n    mainland\n    islands\n    overseas\n}\n\ntype OrderId = Uuid {}\n\ntype Shelves = Map<Label, Weight> {\n    min_length: 1\n    max_length: 2\n}\n\ntype Charges = Map<Region, Weight> {\n    min_length: 1\n}\n\n";

fn diagnostics(source: &str) -> Vec<Diagnostic> {
    let db = Database::default();
    let project = support::project(
        &db,
        Layout::Loose,
        &[("main.jadpo", &format!("{NAMES}{source}"))],
    );
    jadpo_check::check(&db, project)
}

fn rules(source: &str) -> Vec<String> {
    diagnostics(source)
        .iter()
        .map(|d| d.rule.id.to_string())
        .collect()
}

fn one(source: &str, rule: &str) -> Diagnostic {
    let found = diagnostics(source);
    assert_eq!(
        found.iter().map(|d| d.rule.id).collect::<Vec<_>>(),
        [rule],
        "{found:#?}"
    );
    found.into_iter().next().expect("one diagnostic")
}

const NONE: &[&str] = &[];

#[test]
fn a_map_literal_takes_the_map_type_of_its_place() {
    let source = "function stock() -> Map<Label, Weight> {\n    var on_hand: Map<Label, Weight> = [\"rye\": 4, \"bap\": Weight(2 + 1)]\n    return map.merge(on_hand, [\"spelt\": 0])\n}\n\nfunction charges() -> Charges {\n    return [Region.mainland: 395, Region.islands: 795]\n}\n\nfunction shelves() -> Shelves {\n    return [\"rye\": 1]\n}\n\nfunction orders() -> Map<OrderId, Weight> {\n    return [\"0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b\": 2]\n}\n";
    assert_eq!(rules(source), NONE);
}

#[test]
fn its_keys_and_values_are_checked_as_the_maps() {
    // `""` breaks `Label`'s `min_length`.
    let found = one(
        "function f() -> Map<Label, Weight> {\n    return [\"\": 1]\n}\n",
        "type.invalid_literal",
    );
    assert_eq!(found.message, "`\"\"` isn't a valid `Label`");
    // `-1` breaks `Weight`'s `min`.
    one(
        "function f() -> Map<Label, Weight> {\n    return [\"rye\": -1]\n}\n",
        "type.invalid_literal",
    );
    // A variant where a `Label` goes, and text where a `Weight` goes.
    assert_eq!(
        rules("function f() -> Map<Label, Weight> {\n    return [Region.islands: 1]\n}\n"),
        ["type.mismatch"]
    );
    assert_eq!(
        rules("function f(name: Label) -> Map<Label, Weight> {\n    return [\"rye\": name]\n}\n"),
        ["type.mismatch"]
    );
}

#[test]
fn a_key_is_a_literal_or_a_variant() {
    let found = one(
        "function f(loaf: Label) -> Map<Label, Weight> {\n    return [loaf: 3]\n}\n",
        "type.map_literal_key",
    );
    assert_eq!(found.message, "`loaf` can't be a map literal's key");
    let next = found.next.as_ref().expect("a next step");
    assert_eq!(next.text, "Add this entry with `map.with` instead");
    let edits: Vec<&str> = next
        .edits
        .iter()
        .map(|edit| edit.replacement.as_str())
        .collect();
    assert_eq!(edits, ["map.with([], loaf, 3)"]);
    // What the edit writes checks, keeping the entries written out.
    assert_eq!(
        rules(
            "function f(loaf: Label) -> Map<Label, Weight> {\n    return map.with([], loaf, 3)\n}\n"
        ),
        NONE
    );
    let found = one(
        "function f(loaf: Label) -> Map<Label, Weight> {\n    return [\"rye\": 1, loaf: 3]\n}\n",
        "type.map_literal_key",
    );
    let edits: Vec<String> = found
        .next
        .iter()
        .flat_map(|next| next.edits.iter().map(|edit| edit.replacement.clone()))
        .collect();
    assert_eq!(edits, ["map.with([\"rye\": 1], loaf, 3)"]);
    assert_eq!(
        rules(
            "function f(loaf: Label) -> Map<Label, Weight> {\n    return map.with([\"rye\": 1], loaf, 3)\n}\n"
        ),
        NONE
    );
    // A call, and a constant, are refused as well.
    one(
        "function f() -> Map<Label, Weight> {\n    return [Label(\"rye\"): 3]\n}\n",
        "type.map_literal_key",
    );
    one(
        "constant rye: Label = \"rye\"\n\nfunction f() -> Map<Label, Weight> {\n    return [rye: 3]\n}\n",
        "type.map_literal_key",
    );
}

#[test]
fn each_key_is_written_once() {
    let found = one(
        "function f() -> Map<Label, Weight> {\n    return [\"rye\": 1, \"bap\": 2, \"rye\": 3]\n}\n",
        "type.invalid_literal",
    );
    assert_eq!(found.message, "`\"rye\"` is a key twice in this map");
    one(
        "function f() -> Charges {\n    return [Region.islands: 1, Region.islands: 2]\n}\n",
        "type.invalid_literal",
    );
    // One value of the key type, written in capitals and in small letters.
    one(
        "function f() -> Map<OrderId, Weight> {\n    return [\"0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b\": 1, \"0190A1B2-C3D4-7E5F-8A9B-0C1D2E3F4A5B\": 2]\n}\n",
        "type.invalid_literal",
    );
}

#[test]
fn a_named_maps_lengths_are_checked_while_compiling() {
    let found = one(
        "function f() -> Shelves {\n    return [\"rye\": 1, \"bap\": 2, \"spelt\": 3]\n}\n",
        "type.invalid_literal",
    );
    assert!(found.message.contains("Shelves"), "{found:#?}");
}

#[test]
fn a_map_literal_is_not_a_list() {
    assert_eq!(
        rules("function f() -> List<Weight> {\n    return [\"rye\": 1]\n}\n"),
        ["type.mismatch"]
    );
}

#[test]
fn a_constant_holds_a_map_literal() {
    let source = "library delivery {\n    constant charges: Charges = [\n        Region.mainland: 395,\n        Region.islands: 795,\n        Region.overseas: 1495\n    ]\n\n    /// What delivery to a region costs.\n    function charge(region: Region) -> Weight {\n        var found: Weight = match map.get(charges, region) {\n            some(charge) -> charge\n            none -> 0\n        }\n        return found\n    }\n}\n\nfunction mainland() -> Weight {\n    return delivery.charge(Region.mainland)\n}\n";
    assert_eq!(rules(source), NONE);
    // Its values are worked out while compiling too.
    one(
        "constant base: Weight = 100\n\nconstant charges: Charges = [Region.mainland: Weight(base * 2), Region.islands: -1]\n\nfunction f() -> Charges {\n    return charges\n}\n",
        "type.invalid_literal",
    );
    // And a constant can't call `map.with`.
    one(
        "constant charges: Charges = map.with([], Region.mainland, 395)\n\nfunction f() -> Charges {\n    return charges\n}\n",
        "constant.value_not_fixed",
    );
}

#[test]
fn localised_text_is_written_as_a_map_literal() {
    let source = "function rye_loaf() -> LocalisedText {\n    return [Locale.fr_fr: \"Pain de seigle\", Locale.en_gb: \"Rye loaf\"]\n}\n";
    assert_eq!(rules(source), NONE);
}

#[test]
fn a_map_literal_compared_takes_the_other_sides_type() {
    let source = "type Flag = Bool {}\n\nfunction f(stock: Map<Label, Weight>) -> Flag {\n    return Flag(stock == [\"rye\": 4] or [\"bap\": 0] != stock)\n}\n";
    assert_eq!(rules(source), NONE);
}
