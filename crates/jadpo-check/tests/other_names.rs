//! A name other languages use for a standard operation (area 19, "Names
//! from other languages"): the error says which operation does the same.

use crate::support;

use jadpo_db::{Database, Layout};

/// A function over a list of counts that calls `list.<name>` on it.
fn calling(namespace: &str, call: &str) -> String {
    format!(
        "type Count = Int {{\n    min: 0\n}}\n\nfunction f(items: List<Count>, more: List<Count>) -> Count {{\n    return {namespace}.{call}\n}}\n"
    )
}

fn found(source: &str) -> Vec<jadpo_diag::Diagnostic> {
    let db = Database::default();
    let project = support::project(&db, Layout::Loose, &[("main.jadpo", source)]);
    jadpo_check::check(&db, project)
}

#[test]
fn another_languages_name_points_at_the_operation() {
    let source = calling("list", "length(items)");
    let found = found(&source);
    let first = found
        .iter()
        .find(|d| d.rule.id == "semantic.unknown_callee")
        .expect("refused");
    assert_eq!(first.message, "`list` has no operation `length`");
    let reason = first.reason.as_deref().unwrap_or_default();
    assert!(
        reason.contains("`list.count` does what other languages call `length`"),
        "{reason}"
    );
    let next = first.next.as_ref().expect("next");
    assert_eq!(next.text, "Use `list.count` instead of `list.length`");
    let fixed = jadpo_check::apply_edits(
        &source,
        next.edits
            .iter()
            .map(|edit| (edit.span.start, edit.span.end, edit.replacement.clone()))
            .collect(),
    );
    assert_eq!(fixed, calling("list", "count(items)"));
}

#[test]
fn a_name_in_another_namespace_is_written_whole() {
    let source = calling("list", "join(items, \", \")");
    let found = found(&source);
    let first = found
        .iter()
        .find(|d| d.rule.id == "semantic.unknown_callee")
        .expect("refused");
    let next = first.next.as_ref().expect("next");
    assert_eq!(next.text, "Use `text.join` instead of `list.join`");
    let fixed = jadpo_check::apply_edits(
        &source,
        next.edits
            .iter()
            .map(|edit| (edit.span.start, edit.span.end, edit.replacement.clone()))
            .collect(),
    );
    assert_eq!(fixed, calling("text", "join(items, \", \")"));
}

#[test]
fn a_name_whose_operation_takes_more_offers_no_edit() {
    let source = calling("list", "sort(items)");
    let found = found(&source);
    let first = found
        .iter()
        .find(|d| d.rule.id == "semantic.unknown_callee")
        .expect("refused");
    let next = first.next.as_ref().expect("next");
    assert_eq!(next.text, "Use `list.sort_by` instead of `list.sort`");
    assert!(next.edits.is_empty());
}

#[test]
fn the_same_name_in_another_case_is_the_operation() {
    let source = calling("list", "groupBy(items, c -> c)");
    let found = found(&source);
    let first = found
        .iter()
        .find(|d| d.rule.id == "semantic.unknown_callee")
        .expect("refused");
    assert_eq!(
        first.next.as_ref().expect("next").text,
        "Use `group_by` instead of `groupBy`"
    );
}

#[test]
fn a_name_nobody_uses_for_an_operation_is_still_just_unknown() {
    let source = calling("list", "frobnicate(items)");
    let found = found(&source);
    let first = found
        .iter()
        .find(|d| d.rule.id == "semantic.unknown_callee")
        .expect("refused");
    assert_eq!(
        first.next.as_ref().expect("next").text,
        "Call something it declares"
    );
}

/// A bare name several namespaces answer to: `length` is `text.length` and
/// `geo.length`, and what other languages call `list.count`.
fn bare(parameter: &str, argument: &str) -> (jadpo_diag::Diagnostic, String) {
    let source = format!(
        "type Count = Int {{\n    min: 0\n}}\n\ntype Name = Text {{\n    max_length: 40\n}}\n\nfunction f({parameter}) -> Count {{\n    return Count(length({argument}))\n}}\n"
    );
    let found = found(&source);
    let first = found
        .into_iter()
        .find(|d| d.rule.id == "semantic.standard_operation_qualification")
        .expect("refused");
    (first, source)
}

fn fixed(first: &jadpo_diag::Diagnostic, source: &str) -> String {
    let next = first.next.as_ref().expect("next");
    jadpo_check::apply_edits(
        source,
        next.edits
            .iter()
            .map(|edit| (edit.span.start, edit.span.end, edit.replacement.clone()))
            .collect(),
    )
}

#[test]
fn a_bare_name_points_at_the_operation_that_fits_a_list() {
    let (first, source) = bare("items: List<Count>", "items");
    assert_eq!(
        first.next.as_ref().expect("next").text,
        "Call `list.count(...)`"
    );
    assert!(
        first
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("`items` is a list")
    );
    assert!(fixed(&first, &source).contains("Count(list.count(items))"));
}

#[test]
fn a_bare_name_points_at_the_operation_that_fits_text() {
    let (first, source) = bare("name: Name", "name");
    assert_eq!(
        first.next.as_ref().expect("next").text,
        "Call `text.length(...)`"
    );
    assert!(fixed(&first, &source).contains("Count(text.length(name))"));
}

#[test]
fn a_bare_name_points_at_the_operation_that_fits_a_geometry() {
    let (first, source) = bare("line: LineString", "line");
    assert_eq!(
        first.next.as_ref().expect("next").text,
        "Call `geo.length(...)`"
    );
    assert!(fixed(&first, &source).contains("Count(geo.length(line))"));
}

#[test]
fn a_bare_name_whose_value_has_no_known_type_names_each() {
    let (first, source) = bare("name: Name", "[name]");
    let next = first.next.as_ref().expect("next").text.clone();
    for each in [
        "`geo.length(...)`",
        "`list.count(...)`",
        "`text.length(...)`",
    ] {
        assert!(next.contains(each), "{next}");
    }
    assert!(first.next.as_ref().expect("next").edits.is_empty());
    assert_eq!(fixed(&first, &source), source);
}
