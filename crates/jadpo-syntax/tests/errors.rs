//! Every syntax error the area pages document, from the same examples: each
//! mistake gives exactly one error, with its rule, headline and carets in
//! the right place, and any edit it offers fixes the mistake.

use jadpo_syntax::ast::{AstNode, SourceFile};
use jadpo_syntax::{SyntaxError, parse_file};

/// Parses `text`, expects exactly one error, and returns it with the text
/// its carets cover.
fn one_error(text: &str) -> (SyntaxError, String) {
    let parse = parse_file(text);
    let errors = parse.errors();
    assert_eq!(
        errors.len(),
        1,
        "expected one error, got {}:\n{:#?}",
        errors.len(),
        errors
            .iter()
            .map(|e| (&e.message, e.rule.id, e.start))
            .collect::<Vec<_>>()
    );
    let error = errors[0].clone();
    let covered = text[error.start as usize..error.end as usize].to_string();
    (error, covered)
}

/// Applies an error's edits and checks the result parses cleanly.
fn fixed_by_edits(text: &str, error: &SyntaxError) -> String {
    let mut edits = error.edits.clone();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.start));
    let mut out = text.to_string();
    for edit in edits {
        out.replace_range(edit.start as usize..edit.end as usize, &edit.text);
    }
    let parse = parse_file(&out);
    assert!(
        parse.errors().is_empty(),
        "the edits leave errors:\n{out}\n{:#?}",
        parse.errors()
    );
    out
}

#[test]
fn unexpected_character() {
    let text = "type Count = Int {\n    min: 0 $\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.unexpected_character");
    assert_eq!(error.message, "`$` isn't part of Jadpo");
    assert_eq!(covered, "$");
    fixed_by_edits(text, &error);
}

#[test]
fn familiar_operators_are_named() {
    let (error, _) = one_error("function f(a: Flag) -> Flag {\n    return a && a\n}\n");
    assert_eq!(error.next, "Use `and` instead of `&&`");
    let (error, _) = one_error("type Count = Int {\n    min: 0;\n}\n");
    assert_eq!(error.next, "Remove `;`");
}

#[test]
fn unterminated_string() {
    let text = "type Label = Text {\n    pattern: \"abc\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.unterminated_string");
    assert_eq!(covered, "\"abc");
    fixed_by_edits(text, &error);
}

#[test]
fn invalid_escape() {
    let text = "type Label = Text {\n    pattern: \"a\\qb\"\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.invalid_escape");
    assert_eq!(covered, "\\q");
    assert_eq!(error.message, "`\\q` isn't an escape Jadpo knows");
    fixed_by_edits(text, &error);
}

#[test]
fn expected_declaration() {
    let text = "Count = Int {}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.expected_declaration");
    assert_eq!(covered, "Count");
    assert_eq!(fixed_by_edits(text, &error), "type Count = Int {}\n");
}

#[test]
fn misspelt_singleton_is_suggested() {
    let (error, _) = one_error("aplication {\n    revocation_delay: 5m\n}\n");
    assert_eq!(error.rule.id, "syntax.expected_declaration");
    assert_eq!(error.next, "Use `application` instead of `aplication`");
}

#[test]
fn expected_name() {
    let text = "type Pair = Object {\n    : Int\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(error.message, "This member has no name");
    assert_eq!(covered, ":");
}

/// Every reserved word (area 1, "Reserved words").
const RESERVED_WORDS: [&str; 39] = [
    "action",
    "and",
    "assert",
    "attempt",
    "constant",
    "decline",
    "else",
    "emit",
    "entity",
    "fails",
    "false",
    "fixture",
    "for",
    "function",
    "if",
    "in",
    "library",
    "match",
    "mut",
    "none",
    "not",
    "or",
    "package",
    "propagate",
    "provide",
    "public",
    "query",
    "reject",
    "resource",
    "return",
    "routes",
    "schedule",
    "seed",
    "subscriber",
    "test",
    "true",
    "type",
    "use",
    "var",
];

fn no_errors(text: &str) {
    let parse = parse_file(text);
    assert!(
        parse.errors().is_empty(),
        "{text}\n{:#?}",
        parse
            .errors()
            .iter()
            .map(|e| (&e.message, e.rule.id, e.start))
            .collect::<Vec<_>>()
    );
    // The tree holds every byte, whatever the word was read as.
    assert_eq!(parse.syntax().text().to_string(), text);
}

#[test]
fn a_reserved_word_names_a_field_in_a_type_or_entity() {
    for word in RESERVED_WORDS {
        for body in ["Object", "Input", "Output", "Failure", "Event"] {
            no_errors(&format!(
                "type Thing = {body} {{\n    first: Text\n    {word}: Text\n    last: Text\n}}\n"
            ));
        }
        no_errors(&format!(
            "entity Thing {{\n    id: Uuid\n    {word}: Text {{\n        max_length: 9\n    }}\n}}\n"
        ));
        // Its block, and members sharing a line.
        no_errors(&format!(
            "type Thing = Object {{\n    {word}: Text {{\n        max_length: 9\n    }}\n}}\n"
        ));
        no_errors(&format!("type Thing = Object {{ a: Text {word}: Text }}\n"));
        no_errors(&format!(
            "type Thing = Object {{ a: Text? {word}: Text }}\n"
        ));
    }
}

#[test]
fn a_reserved_word_names_a_variant() {
    for word in RESERVED_WORDS {
        no_errors(&format!(
            "type Kind = Enum {{\n    first\n    {word}\n    last\n}}\n"
        ));
        no_errors(&format!("type Kind = Enum {{\n    {word}\n}}\n"));
        no_errors(&format!("type Kind = Enum {{ {word} }}\n"));
        no_errors(&format!(
            "type Kind = Enum {{\n    {word}: {{\n        {word}: Text\n    }}\n    last\n}}\n"
        ));
    }
}

#[test]
fn a_reserved_word_is_read_and_built_as_a_field() {
    for word in RESERVED_WORDS {
        no_errors(&format!(
            "function f(thing: Thing) -> Text {{\n    return thing.{word}\n}}\n"
        ));
        no_errors(&format!(
            "function f(text: Text) -> Thing {{\n    return Thing {{\n        {word}: text\n    }}\n}}\n"
        ));
        no_errors(&format!(
            "function f(a: Text, b: Text) -> Thing {{\n    return Thing {{ a: a {word}: b }}\n}}\n"
        ));
        no_errors(&format!("type View = Output {{\n    a: Thing.{word}\n}}\n"));
        // A variant, built and matched.
        no_errors(&format!(
            "function f(kind: Kind) -> Bool {{\n    return match kind {{\n        Kind.{word} -> true\n        Kind.{word}(x) -> x.{word}\n        _ -> Kind.{word} == kind\n    }}\n}}\n"
        ));
        // A query's result fields, and the field it filters and orders by.
        no_errors(&format!(
            "query q(a: Text) -> List<View> {{\n    from: Thing\n    where: Thing.{word} == a\n    group: {{\n        {word}: Thing.{word}\n    }}\n    aggregate: {{\n        {word}: count()\n    }}\n    order: [Thing.{word} asc]\n}}\n"
        ));
    }
}

#[test]
fn a_reserved_word_is_a_field_as_a_whole_list_item() {
    for word in RESERVED_WORDS {
        if ["true", "false", "none"].contains(&word) {
            continue;
        }
        no_errors(&format!(
            "entity Thing {{\n    id: Uuid\n    {word}: Text\n    unique: {{\n        both: [id, {word}]\n    }}\n    policy: {{\n        read: [{word}]\n    }}\n}}\n"
        ));
        no_errors(&format!(
            "query q() -> List<V> {{\n    from: T\n    order: [{word} desc, id asc]\n}}\n"
        ));
    }
}

#[test]
fn a_reserved_word_never_names_anything_else() {
    for (text, word) in [
        (
            "function f(match: Count) -> Count {\n    return 1\n}\n",
            "match",
        ),
        ("function match() -> Count {\n    return 1\n}\n", "match"),
        ("type match = Object {}\n", "match"),
        ("entity package {\n    id: Uuid\n}\n", "package"),
        (
            "function f() -> Count {\n    var type: Count = 1\n    return 1\n}\n",
            "type",
        ),
        // A query's or a declaration's own settings.
        ("query q() -> List<View> {\n    type: Thing\n}\n", "type"),
        ("schedule s {\n    if: true\n}\n", "if"),
        // Block settings inside a type's body.
        (
            "entity Thing {\n    id: Uuid\n    unique: {\n        type: [Thing.id]\n    }\n}\n",
            "type",
        ),
    ] {
        let (error, covered) = one_error(text);
        assert_eq!(error.rule.id, "syntax.expected_name", "{text}");
        assert_eq!(
            error.message,
            format!("`{word}` is a reserved word"),
            "{text}"
        );
        assert_eq!(covered, word, "{text}");
    }
}

#[test]
fn a_reserved_word_is_never_read_as_a_value_on_its_own() {
    for (text, covered_word) in [
        // A rule names its fields alone, so it can't read this one.
        (
            "type T = Object {\n    type: Text\n    a: Text\n    rule r: type == a\n}\n",
            "type",
        ),
        (
            "type T = Object {\n    package: Text\n    a: Text\n    rule r: a == public\n}\n",
            "public",
        ),
        ("function f() -> Text {\n    return type\n}\n", "type"),
    ] {
        let (error, covered) = one_error(text);
        assert_eq!(error.rule.id, "syntax.expected_name", "{text}");
        assert_eq!(
            error.message,
            format!("`{covered_word}` is a reserved word"),
            "{text}"
        );
        assert!(
            error.reason.contains(&format!("`thing.{covered_word}`")),
            "{text}"
        );
        assert_eq!(covered, covered_word, "{text}");
    }
}

#[test]
fn a_type_body_still_ends_at_the_next_declaration() {
    // No `}`: the next declaration isn't read as a field or variant, since
    // only `word:` and a word alone on its line name one.
    for text in [
        "type Kind = Enum {\n    a\n\ntype Other = Object {}\n",
        "type T = Object {\n    a: Text\n\nfunction f() -> Text {\n    return \"a\"\n}\n",
    ] {
        let (error, _) = one_error(text);
        assert_eq!(error.rule.id, "syntax.unexpected_token", "{text}");
    }
}

#[test]
fn unclosed_parameters() {
    let text =
        "type Count = Int {\n    min: 0\n}\n\nfunction f(x: Count -> Count {\n    return x\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.unexpected_token");
    assert_eq!(error.message, "This parameter list isn't closed");
    assert_eq!(covered, "->");
    assert_eq!(error.label, "expected `)` before `->`");
    assert_eq!(error.next, "Add `)` after `Count`");
    fixed_by_edits(text, &error);
}

#[test]
fn unclosed_block() {
    let text = "type Pair = Object {\n    first: Count\n\ntype Count = Int {\n    min: 0\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.message, "This `{` isn't closed");
    assert_eq!(covered, "{");
}

#[test]
fn type_parent_required() {
    let (error, covered) = one_error("type BoxSize = {\n    width: Size\n}\n");
    assert_eq!(error.rule.id, "syntax.type_parent_required");
    assert_eq!(error.message, "`BoxSize` needs a base type");
    assert_eq!(covered, "{");
}

#[test]
fn type_block_required() {
    let text = "type OrderId = Uuid\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.type_block_required");
    assert_eq!(error.message, "`OrderId` needs a block");
    assert_eq!(covered, "Uuid");
    assert_eq!(fixed_by_edits(text, &error), "type OrderId = Uuid {}\n");
}

#[test]
fn variable_type_required() {
    let text = "function free() -> Price {\n    var price = Price(0.00)\n    return price\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.variable_type_required");
    assert_eq!(error.message, "`price` needs a type");
    assert_eq!(covered, "price");
    assert_eq!(error.next, "Write `var price: Price = 0.00`");
    assert_eq!(
        fixed_by_edits(text, &error),
        "function free() -> Price {\n    var price: Price = 0.00\n    return price\n}\n"
    );
}

#[test]
fn expected_expression() {
    let text = "function total(count: Count) -> Count {\n    var doubled: Count =\n    return doubled\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.expected_expression");
    assert_eq!(error.message, "`doubled` has no value");
    assert_eq!(covered, "=");
}

#[test]
fn member_without_a_value() {
    let (error, covered) = one_error("type Count = Int {\n    min:\n}\n");
    assert_eq!(error.rule.id, "syntax.expected_expression");
    assert_eq!(error.message, "`min:` has no value");
    assert_eq!(covered, ":");
}

#[test]
fn expected_statement() {
    let text = "function first(count: Count) -> Count {\n    while (count > 0) {\n        return count\n    }\n    return count\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.expected_statement");
    assert_eq!(error.message, "Jadpo has no `while` loop");
    assert_eq!(covered, "while");
}

#[test]
fn match_pattern() {
    let text = "function label(outcome: PaymentOutcome) -> Label {\n    return match outcome {\n        PaymentOutcome.pending -> \"pending\"\n        PaymentOutcome.paid { receipt_id } -> \"paid\"\n    }\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.match_pattern");
    assert_eq!(covered, "{ receipt_id }");
    assert_eq!(error.next, "Write `PaymentOutcome.paid(paid)`");
    fixed_by_edits(text, &error);
}

#[test]
fn match_arrow() {
    let text = "function rank(status: Status) -> Rank {\n    return match status {\n        Status.open => 1\n        Status.closed -> 2\n    }\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.match_arrow");
    assert_eq!(covered, "=>");
    fixed_by_edits(text, &error);
}

#[test]
fn named_argument_duplicate() {
    let text = "function morning(date: Day) -> Instant {\n    return temporal.resolve(\n        date: date,\n        at: \"09:00\",\n        zone: Zone.europe_london,\n        zone: Zone.europe_london\n    )\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.named_argument_duplicate");
    assert_eq!(error.message, "`zone:` is given twice");
    assert_eq!(covered, "zone");
    assert_eq!(error.secondary.len(), 1);
}

#[test]
fn positional_after_named() {
    let text = "function morning(date: Day) -> Instant {\n    return temporal.resolve(\n        date: date,\n        \"09:00\",\n        zone: Zone.europe_london\n    )\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.positional_after_named");
    assert_eq!(covered, "\"09:00\"");
}

#[test]
fn unsupported_throw() {
    let (error, covered) =
        one_error("function fail_now(note: Note) -> Note {\n    throw Error(\"boom\")\n}\n");
    assert_eq!(error.rule.id, "syntax.unsupported_throw");
    assert_eq!(covered, "throw");
}

#[test]
fn a_throw_with_nothing_after_it_is_not_a_clean_habit() {
    // `reject }` would be a second error, so the edit is not offered as
    // one that makes the file right.
    let (error, _) =
        one_error("function fail_now(note: Note) -> Note {\n    if (true) { throw }\n}\n");
    assert_eq!(error.rule.id, "syntax.unsupported_throw");
    assert!(!error.clean, "{error:?}");
}

#[test]
fn colon_required() {
    let text = "type ContactEmail = Text {\n    format TextFormat.email\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.colon_required");
    assert_eq!(error.message, "`format` needs a colon before its value");
    assert_eq!(error.next, "Write `format: TextFormat.email`");
    assert_eq!(covered, "format");
    assert_eq!(
        fixed_by_edits(text, &error),
        "type ContactEmail = Text {\n    format: TextFormat.email\n}\n"
    );
}

#[test]
fn record_fields_have_no_shorthand() {
    let text =
        "function built(name: Name) -> Product {\n    return Product {\n        name\n    }\n}\n";
    let (error, _) = one_error(text);
    assert_eq!(error.rule.id, "syntax.colon_required");
    assert_eq!(error.message, "`name` needs a value");
    fixed_by_edits(text, &error);
}

#[test]
fn condition_brackets() {
    let text = "function size(count: Count) -> Size {\n    if count > 10 {\n        return \"large\"\n    }\n    return \"small\"\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.condition_brackets");
    assert_eq!(covered, "count > 10");
    fixed_by_edits(text, &error);
}

#[test]
fn attempt_placement() {
    let text = "function doubled(count: Count) fails TooBig -> Count {\n    return Count(attempt checked(count) * 2)\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.attempt_placement");
    assert_eq!(covered, "attempt");
}

#[test]
fn a_construction_maps_its_failures_in_a_block() {
    let text = "function doubled(count: Count) fails TooBig -> Count {\n    var doubled: Count = attempt Count(count * 2) invalid: TooBig\n    return doubled\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.mapping_block_required");
    assert_eq!(covered, "invalid: TooBig");
    assert_eq!(
        fixed_by_edits(text, &error),
        "function doubled(count: Count) fails TooBig -> Count {\n    var doubled: Count = attempt Count(count * 2) {\n        invalid: TooBig\n    }\n    return doubled\n}\n"
    );
    // Several trailing mappings move into one block, each on its own line.
    let text = "function f(n: Count) fails Low, High -> Count {\n    return attempt Count(n) min: Low max: High\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.mapping_block_required");
    assert_eq!(covered, "min: Low max: High");
    assert_eq!(
        fixed_by_edits(text, &error),
        "function f(n: Count) fails Low, High -> Count {\n    return attempt Count(n) {\n        min: Low\n        max: High\n    }\n}\n"
    );
}

#[test]
fn a_block_after_an_attempted_call_holds_its_mappings() {
    let text = "function f(n: Count) fails Low, High -> Count {\n    return attempt Count(n) {\n        min: Low\n        max: High\n    }\n}\n";
    let parse = parse_file(text);
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
    let file = SourceFile::cast(parse.syntax()).expect("a file");
    let attempt = file
        .syntax()
        .descendants()
        .find_map(jadpo_syntax::ast::AttemptExpr::cast)
        .expect("an attempt");
    assert!(matches!(
        attempt.expr(),
        Some(jadpo_syntax::ast::Expr::CallExpr(_))
    ));
    let keys: Vec<String> = attempt
        .member_list()
        .expect("a block")
        .member_items()
        .map(|item| item.syntax().text().to_string())
        .collect();
    assert_eq!(keys, ["min: Low", "max: High"]);
}

#[test]
fn fails_after_result() {
    let text = "function check(title: Title) -> Title fails TitleBlank {\n    return title\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.fails_after_result");
    assert_eq!(covered, "fails TitleBlank");
    assert_eq!(
        fixed_by_edits(text, &error),
        "function check(title: Title) fails TitleBlank -> Title {\n    return title\n}\n"
    );
}

#[test]
fn elision_is_only_for_examples() {
    let (error, _) = one_error("entity Order {\n    ...\n}\n");
    assert_eq!(
        error.message,
        "`...` stands for code left out of an example"
    );
    assert!(
        jadpo_syntax::parse_snippet("entity Order {\n    ...\n}\n")
            .errors()
            .is_empty()
    );
}

#[test]
fn recovery_keeps_later_declarations() {
    let text = "type A = Object {\n    first: $\n}\n\ntype B = Uuid {}\n\nfunction f() -> B {\n    return\n}\n";
    let parse = parse_file(text);
    assert_eq!(parse.errors().len(), 1, "{:#?}", parse.errors());
    let file = SourceFile::cast(parse.syntax()).expect("a source file");
    assert_eq!(file.decls().count(), 3);
}

/// Operators other languages spell differently (area 3, "Expressions and
/// operators"): each is one error whose edit writes Jadpo's spelling, and
/// the rest of the line parses as meant, so nothing follows from it.
#[test]
fn other_languages_operators_are_one_error_each() {
    let cases = [
        ("a === b", "syntax.equality_operator", "===", "a == b"),
        ("a !== b", "syntax.equality_operator", "!==", "a != b"),
        ("a && b", "syntax.logical_operator", "&&", "a and b"),
        ("a || b", "syntax.logical_operator", "||", "a or b"),
        ("!a", "syntax.logical_operator", "!", "not a"),
    ];
    for (written, rule, covered, meant) in cases {
        let text = format!(
            "type Flag = Bool {{}}\n\nfunction f(a: Flag, b: Flag) -> Flag {{\n    return {written}\n}}\n"
        );
        let (error, carets) = one_error(&text);
        assert_eq!(
            (error.rule.id, carets.as_str()),
            (rule, covered),
            "{written}"
        );
        let fixed = fixed_by_edits(&text, &error);
        assert!(fixed.contains(&format!("return {meant}\n")), "{fixed}");
    }
    // In a query's condition too, with the rest of the line kept.
    let (error, _) = one_error(
        "query q(filter: Filter) -> Page<View> {\n    from: Book\n    where_present: Book.wear === filter.wear\n}\n",
    );
    assert_eq!(error.message, "Jadpo compares with `==`, not `===`");
}

/// Habits from other languages whose edit rewrites more than a word
///: the edit writes the Jadpo form.
#[test]
fn habit_edits_write_the_jadpo_form() {
    let cases = [
        (
            "function f(l: Listing) -> Name {\n    return l.subtitle ?? l.name\n}\n",
            "function f(l: Listing) -> Name {\n    return match l.subtitle {\n        some(subtitle) -> subtitle\n        none -> l.name\n    }\n}\n",
        ),
        (
            "function f(c: Customer) -> Code? {\n    return c.address?.code\n}\n",
            "function f(c: Customer) -> Code? {\n    return match c.address {\n        some(address) -> address.code\n        none -> none\n    }\n}\n",
        ),
        (
            "function f(n: Count) -> Size {\n    return n > 10 ? \"large\" : \"small\"\n}\n",
            "function f(n: Count) -> Size {\n    return match (n > 10) {\n        true -> \"large\"\n        false -> \"small\"\n    }\n}\n",
        ),
        (
            "function f(s: Status) -> Rank {\n    match s {\n        case Status.open:\n            return 1\n            break\n        Status.done -> {\n            return 2\n        }\n    }\n}\n",
            "function f(s: Status) -> Rank {\n    match s {\n        Status.open -> {\n            return 1\n        }\n        Status.done -> {\n            return 2\n        }\n    }\n}\n",
        ),
        (
            "import { Pence, Quantity } from \"../shared/types.ts\"\n\ntype A = Int {}\n",
            "use shared/types { Pence, Quantity }\n\ntype A = Int {}\n",
        ),
        (
            "use shared::types::{Pence, Quantity}\n\ntype A = Int {}\n",
            "use shared/types { Pence, Quantity }\n\ntype A = Int {}\n",
        ),
        ("import \"fmt\"\n\ntype A = Int {}\n", "\ntype A = Int {}\n"),
        (
            "test \"t\" {\n    assertEquals(3, total(lines))\n}\n",
            "test \"t\" {\n    assert total(lines) == 3\n}\n",
        ),
        (
            "test \"t\" {\n    expect(total(lines)).not.toBe(3)\n}\n",
            "test \"t\" {\n    assert total(lines) != 3\n}\n",
        ),
        (
            "/**\n * Totals a basket.\n *\n * In pence.\n */\ntype A = Int {}\n",
            "/// Totals a basket.\n///\n/// In pence.\ntype A = Int {}\n",
        ),
        (
            "type S = Enum { open, done }\n",
            "type S = Enum { open\n    done }\n",
        ),
        (
            "function f(n: Count) -> Count {\n    n += 2 * 3\n    return n\n}\n",
            "function f(n: Count) -> Count {\n    n = n + (2 * 3)\n    return n\n}\n",
        ),
        (
            "function f(xs: List<Line>) -> Count {\n    for (Line line : xs) {\n        return 1\n    }\n    return 0\n}\n",
            "function f(xs: List<Line>) -> Count {\n    for line in xs {\n        return 1\n    }\n    return 0\n}\n",
        ),
        (
            "function f(t: Title) fails Missing -> Title {\n    throw new Missing()\n}\n",
            "function f(t: Title) fails Missing -> Title {\n    reject Missing\n}\n",
        ),
        (
            "type B = Object {\n    tags: Tag[][]\n}\n",
            "type B = Object {\n    tags: List<List<Tag>>\n}\n",
        ),
        (
            "type B = Object {\n    name: Name | undefined\n}\n",
            "type B = Object {\n    name: Name?\n}\n",
        ),
        (
            "function f(xs: []Tag) -> Count {\n    return 0\n}\n",
            "function f(xs: List<Tag>) -> Count {\n    return 0\n}\n",
        ),
        (
            "type L = Text {\n    pattern: 'it\\'s \"x\"'\n}\n",
            "type L = Text {\n    pattern: \"it's \\\"x\\\"\"\n}\n",
        ),
    ];
    for (written, meant) in cases {
        let (error, _) = one_error(written);
        assert!(error.rule.id.starts_with("syntax."), "{written}");
        assert_eq!(fixed_by_edits(written, &error), meant, "{}", error.message);
    }
}

#[test]
fn a_semicolon_in_a_use_path_is_not_a_clean_split() {
    // After `use shared/` splitting the line at `;` leaves a line that
    // still doesn't parse, so the habit isn't clean and `jadpo fmt`
    // doesn't apply it.
    let path = parse_file("use shared/;types { Pence }\n");
    assert_eq!(path.errors().len(), 1, "{:#?}", path.errors());
    assert!(!path.checkable(), "{:#?}", path.errors());
    // Nor before the braces: a line can't start with `{`.
    let names = parse_file("use shared/types ;{ Pence }\n");
    assert!(!names.checkable(), "{:#?}", names.errors());
    // Nor before a `.`: the new line would start with a field access.
    let field = parse_file("action f() -> Unit {\n    var a: Count = b;.c\n}\n");
    assert!(!field.checkable(), "{:#?}", field.errors());
    // Nor before a call's arguments: no line starts with `(`.
    let call = parse_file("test \"t\" {\n    assert set_oven;(\"TOAST\", 0) == none\n}\n");
    assert!(!call.checkable(), "{:#?}", call.errors());
}

#[test]
fn equals_before_a_route_path_is_not_a_clean_colon() {
    // After `:` a `/` starts a route path, after `=` it divides, so
    // `mine =/_length: 3` as `mine:/_length: 3` reads differently and
    // still has an error: the habit is reported but not clean.
    let member = parse_file("type Handle = Text {\n    mine =/_length: 3\n    max_length: 40\n}\n");
    assert_eq!(member.errors().len(), 1, "{:#?}", member.errors());
    assert_eq!(member.errors()[0].rule.id, "syntax.colon_required");
    assert!(!member.checkable(), "{:#?}", member.errors());
    let argument = parse_file("function f() -> Unit {\n    g(mine =/_length: 3)\n}\n");
    assert!(!argument.checkable(), "{:#?}", argument.errors());
}

#[test]
fn optional_chaining_with_a_space_is_the_same_habit() {
    // `a ? .b` would format to `a?.b`, so it reads as that habit too.
    let spaced = parse_file("action f() -> Unit {\n    sessions ? .revoke_token(x)\n}\n");
    assert_eq!(spaced.errors().len(), 1, "{:#?}", spaced.errors());
    assert_eq!(
        spaced.errors()[0].rule.id,
        "syntax.optional_chaining",
        "{:#?}",
        spaced.errors()
    );
}

#[test]
fn a_decline_with_nothing_under_it_is_expected_declaration() {
    let (error, _) = one_error("decline library.similar_exists: \"Rounds down\"\n");
    assert_eq!(error.rule.id, "syntax.expected_declaration");
    assert_eq!(error.message, "This decline has no declaration under it");
}

#[test]
fn a_decline_inside_a_body_is_expected_statement() {
    let (error, covered) = one_error(
        "function f(a: Int) -> Int {\n    decline library.similar_exists: \"x\"\n    return a\n}\n",
    );
    assert_eq!(error.rule.id, "syntax.expected_statement");
    assert_eq!(covered, "decline");
}

#[test]
fn a_decline_on_a_field_of_a_value_in_a_body_is_expected_statement() {
    let (error, covered) = one_error(
        "function f() -> T {\n    return T {\n        decline library.similar_exists: \"x\"\n        a: 1\n    }\n}\n",
    );
    assert_eq!(error.rule.id, "syntax.expected_statement");
    assert_eq!(covered, "decline");
}

#[test]
fn a_decline_without_its_colon_offers_one() {
    let text = "decline library.similar_exists \"Rounds down\"\nfunction f(a: Int) -> Int {\n    return a\n}\n";
    let (error, _) = one_error(text);
    assert_eq!(error.rule.id, "syntax.unexpected_token");
    let fixed = fixed_by_edits(text, &error);
    assert!(fixed.starts_with("decline library.similar_exists: \"Rounds down\""));
}

#[test]
fn decline_is_a_reserved_word() {
    let (error, covered) = one_error("function decline(a: Int) -> Int {\n    return a\n}\n");
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(covered, "decline");
}

#[test]
fn a_reserved_word_before_a_dot_is_read_as_a_name() {
    // A domain folder named `library` makes `library.borrow` a reserved
    // word used as a name: one error at the word, and the tree reads it as
    // the name, so the blocks around it close where they're written.
    let text =
        "policy {\n    actions: {\n        library.borrow: [Access.authenticated]\n    }\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(error.message, "`library` is a reserved word");
    assert_eq!(covered, "library");
    assert!(
        parse_file(text).checkable_reading_names(),
        "the tree reads the name"
    );
    let call = "function f() -> Unit {\n    library.borrow()\n}\n";
    let (error, covered) = one_error(call);
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(covered, "library");
    assert!(
        parse_file(call).checkable_reading_names(),
        "the tree reads the name"
    );
}

#[test]
fn a_block_stops_at_its_first_expected_name() {
    // Each line of the block repeats the mistake; the block reports it once.
    let (error, covered) = one_error(
        "policy {\n    actions: {\n        library.borrow: [Access.authenticated]\n        library.lend: [Access.authenticated]\n        library.renew: [Access.authenticated]\n    }\n}\n",
    );
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(covered, "library");
    let (error, covered) = one_error("type Pair = Object {\n    : Int\n    : Text\n    : Int\n}\n");
    assert_eq!(error.rule.id, "syntax.expected_name");
    assert_eq!(covered, ":");
}

#[test]
fn a_nullable_type_before_a_member_on_its_line_is_not_a_ternary() {
    // Two members may share a line until the formatter parts them, so the
    // `?` of a type's field is that type's, whatever comes after it.
    for value in [
        "Text? b: Text",
        "Text?    b: List<Tag>",
        "Text ? b : Text",
        "Order.id? b: Text",
        "billing.Invoice? b: Text",
        "List<Tag>? b: Text",
        "Text?? b: Text",
        "Text? b.c: Text",
        "Text?? ",
    ] {
        let text = format!("type E = Object {{\n    a: {value}\n}}\n");
        let parse = parse_file(&text);
        assert!(parse.errors().is_empty(), "{text}\n{:#?}", parse.errors());
    }
    let nested = parse_file("type E = Object {\n    a: Inner { b: Text? c: Text }\n}\n");
    assert!(nested.errors().is_empty(), "{:#?}", nested.errors());
}

#[test]
fn a_ternary_in_a_value_is_still_a_ternary() {
    // A lower-case name is a value (area 1), and a type is never followed
    // by a value on its line, so these are choices from another language.
    for text in [
        "function f() -> T {\n    return big ? a : b\n}\n",
        "function f() -> T {\n    return Big ? a : b\n}\n",
        "function f() -> T {\n    return g(c: big ? a : b)\n}\n",
        "function f() -> T {\n    return Foo { c: big ? a : b }\n}\n",
        "function f() -> T {\n    return Foo { c: Big ? 1 : 2 }\n}\n",
        "type E = Object {\n    c: big ? a : b\n}\n",
    ] {
        let (error, covered) = one_error(text);
        assert_eq!(error.rule.id, "syntax.ternary_operator", "{text}");
        assert_eq!(covered, "?", "{text}");
    }
}

#[test]
fn a_ternary_stops_at_a_comma_on_its_line() {
    // `b, c: d` is no `? :`: the `:` belongs to the member after the comma.
    let parse = parse_file("type E = Object {\n    a: Text? b, c: d\n}\n");
    assert_eq!(parse.errors().len(), 1, "{:#?}", parse.errors());
    assert_eq!(parse.errors()[0].rule.id, "syntax.unexpected_token");
}

#[test]
fn a_comma_between_members_on_a_line_parts_them() {
    // Each member is on its own line, so the edit puts it there: a `?` at
    // the end of one member never meets the next one's key.
    let text = "type E = Object {\n    a: text?,    b: Text\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.member_comma");
    assert_eq!(covered, ",");
    assert_eq!(
        fixed_by_edits(text, &error),
        "type E = Object {\n    a: text?\n    b: Text\n}\n"
    );
    let text = "type E = Object { a: x,b: y }\n";
    let (error, _) = one_error(text);
    assert_eq!(
        fixed_by_edits(text, &error),
        "type E = Object { a: x\n    b: y }\n"
    );
    let text = "type E = Object {\n    a: x ,  /* why */ b: y\n}\n";
    let parse = parse_file(text);
    let edit = &parse.errors()[0].edits[0];
    assert_eq!(&text[edit.start as usize..edit.end as usize], " ,  ");
}

#[test]
fn a_null_test_tight_after_a_generic_type_keeps_its_comma_in_the_type() {
    let text = "type E = Object {\n    a: Map<K, V>IS NULL\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.equality_operator");
    assert_eq!(covered, "IS NULL");
    assert_eq!(
        fixed_by_edits(text, &error),
        "type E = Object {\n    a: Map<K, V> == none\n}\n"
    );
    // Written directly, `>==` closes the type: no comma to complain about.
    let parse = parse_file("type E = Object {\n    a: Map<K, V>== none\n}\n");
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
    // `>=` still compares, in an argument list as much as anywhere.
    let parse =
        parse_file("function f(a: Int, b: Int) -> Flag {\n    return g(a < b, b >= a)\n}\n");
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
}

#[test]
fn a_run_of_semicolons_is_one_error_with_one_edit() {
    // One error a line would take one `;` a round.
    let text = "type A = Int {}\n;;;; ;;\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.semicolon");
    assert_eq!(covered, ";;;; ;;");
    assert!(error.clean);
    assert_eq!(fixed_by_edits(text, &error), "type A = Int {}\n\n");
    let text = "function f() -> Unit {\n    a();;; b()\n}\n";
    let (error, _) = one_error(text);
    assert!(error.clean);
    assert_eq!(
        fixed_by_edits(text, &error),
        "function f() -> Unit {\n    a()\n    b()\n}\n"
    );
}

#[test]
fn a_reserved_word_hidden_behind_a_clean_habit_is_not_checkable() {
    // One error a line shows the habit first, and the word only once its
    // edit is made, so the file can't be promised to come out clean: it
    // can only be checked reading the word as the name it stands for.
    for line in [
        "!library.borrow()",
        "!   library.borrow()",
        "a && library.borrow()",
        "a || library.borrow()",
        "a === library.borrow()",
        "a != library.borrow()",
        "a AND library.borrow()",
        "a OR library.borrow()",
        "NOT library.borrow()",
        "var x = library.borrow();",
    ] {
        let text = format!("action f() -> Unit {{\n    {line}\n}}\n");
        let parse = parse_file(&text);
        assert!(parse.has_errors(), "{text}");
        assert!(!parse.checkable(), "{text}\n{:#?}", parse.errors());
    }
    let hidden = parse_file("action f() -> Unit {\n    !library.borrow()\n}\n");
    assert!(hidden.checkable_reading_names(), "{:#?}", hidden.errors());
    assert_eq!(hidden.errors()[0].rule.id, "syntax.logical_operator");
}

#[test]
fn a_statement_as_an_arms_result_is_written_in_a_block() {
    // A held-out run wrote `none -> assert false` in a test and was told
    // `assert` is a reserved word to read as `thing.assert` (chunk 10.4e).
    // An arm's result is a value; a statement goes in a block, and the
    // edit writes one around it.
    let text = "test \"found\" {\n    var maybe: Text? = none\n    match maybe {\n        some(found) -> assert found == \"x\"\n        none -> assert false\n    }\n}\n";
    let parse = parse_file(text);
    let errors = parse.errors();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    let error = &errors[1];
    assert_eq!(error.rule.id, "syntax.expected_expression");
    assert_eq!(
        error.message,
        "`assert` starts a statement, and an arm's result is a value"
    );
    assert_eq!(&text[error.start as usize..error.end as usize], "assert");
    assert_eq!(error.label, "a statement");
    assert_eq!(
        error.next,
        "Write the statement in a block: `none -> { assert false }`"
    );
    let mut out = text.to_string();
    for one in errors.iter().rev() {
        let mut edits = one.edits.clone();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.start));
        for edit in edits {
            out.replace_range(edit.start as usize..edit.end as usize, &edit.text);
        }
    }
    assert!(out.contains("none -> { assert false }"), "{out}");
    assert!(
        out.contains("some(found) -> { assert found == \"x\" }"),
        "{out}"
    );
    assert!(parse_file(&out).errors().is_empty(), "{out}");
    // `return` and `var` are statements too.
    let (error, covered) = one_error(
        "function f(maybe: Text?) -> Text {\n    match maybe {\n        some(found) -> return found\n        none -> {}\n    }\n    return \"\"\n}\n",
    );
    assert_eq!(error.rule.id, "syntax.expected_expression");
    assert_eq!(covered, "return");
}

#[test]
fn a_map_literal_gives_every_entry_a_key() {
    // A map's later entry without its key's `:`.
    let text = "function f() -> Charges {\n    return [\"rye\": 450, \"bap\"]\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.rule.id, "syntax.unexpected_token");
    assert_eq!(error.message, "Expected `:` after this key");
    assert_eq!(covered, "]");
    // A list's later item with one.
    let text = "function f() -> Loaves {\n    return [\"rye\", \"bap\": 450]\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.message, "A list item can't have a key");
    assert_eq!(covered, ":");
    // An entry with no value.
    let text = "function f() -> Charges {\n    return [\"rye\": ]\n}\n";
    let (error, covered) = one_error(text);
    assert_eq!(error.message, "Expected this entry's value");
    assert_eq!(covered, "]");
}
