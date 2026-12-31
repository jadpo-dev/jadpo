//! The parser never panics and never loses text (docs/compiler-runtime.md
//! §2.2): every example, mutated at random many times, still parses into a
//! tree that holds its text exactly. The mutations are seeded, so a failure
//! repeats; the failing input is printed.
//!
//! The mutations insert habits from other languages too, and every parse
//! keeps the rule behind them: a syntax
//! error never brings a second on its line, and when every error is a clean
//! habit (`Parse::checkable`), applying the edits gives, round by round, a
//! file with none.

use crate::syntax_examples as examples;

use std::panic::{AssertUnwindSafe, catch_unwind};

use jadpo_syntax::{Parse, parse_file, parse_snippet, parse_template};

use crate::syntax_mutate as mutate;

use mutate::{Rng, mutate};

fn check(text: &str) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        for parse in [parse_file(text), parse_snippet(text), parse_template(text)] {
            assert_eq!(parse.syntax().to_string(), text, "the tree lost text");
            one_error_a_line(text, &parse);
        }
        clean_edits_converge(text);
    }));
    if result.is_err() {
        panic!("the parser failed on this input:\n{text:?}");
    }
}

/// Errors and their edits stay in the text, and no line has two errors.
fn one_error_a_line(text: &str, parse: &Parse) {
    let mut lines = std::collections::HashSet::new();
    for error in parse.errors() {
        assert!(
            error.start <= error.end && error.end as usize <= text.len(),
            "an error points outside the text: {error:?}"
        );
        for edit in &error.edits {
            assert!(
                edit.start <= edit.end
                    && edit.end as usize <= text.len()
                    && text.is_char_boundary(edit.start as usize)
                    && text.is_char_boundary(edit.end as usize),
                "an edit points outside the text: {error:?}"
            );
        }
        let line = text[..error.start as usize].matches('\n').count();
        assert!(
            lines.insert(line),
            "a second error on line {}: {error:?}",
            line + 1
        );
    }
}

/// A file whose errors are all clean habits becomes a file with none when
/// their edits are made, a round at a time (a line shows one at a time).
fn clean_edits_converge(text: &str) {
    let mut current = text.to_string();
    // A line shows one error a round, so a line takes a round for each
    // habit on it: only edits that undo each other outlast the text's length.
    for _ in 0..text.len() + 12 {
        let parse = parse_file(&current);
        if !parse.checkable() {
            assert_eq!(
                current,
                text,
                "an edit left a file that isn't checkable:\n{current:?}\n{:#?}",
                parse.errors()
            );
            return;
        }
        if parse.errors().is_empty() {
            return;
        }
        let mut edits: Vec<_> = parse
            .errors()
            .iter()
            .flat_map(|e| e.edits.clone())
            .collect();
        edits.sort_by_key(|edit| (edit.start, edit.end));
        let mut next = current.clone();
        let mut last_start = u32::MAX;
        for edit in edits.iter().rev() {
            if edit.end > last_start {
                continue;
            }
            next.replace_range(edit.start as usize..edit.end as usize, &edit.text);
            last_start = edit.start;
        }
        assert_ne!(
            next,
            current,
            "clean errors with no edit:\n{current:?}\n{:#?}",
            parse.errors()
        );
        current = next;
    }
    panic!(
        "clean edits didn't converge:\n{current:?}\n{:#?}",
        parse_file(&current).errors()
    );
}

#[test]
fn fixing_a_habit_after_use_keeps_the_file_checkable() {
    check("seed {\n\nuse &&notes\n    notes.add_note(\"Buy milk\")\n}\n");
    check("seed {\n\nuse ||notes\n    notes.add_note(\"Buy milk\")\n}\n");
}

/// An inline function in another language's form, on the line after an
/// argument with no `,`, keeps the missing `,`'s error: fixing the arrow
/// alone leaves a file that isn't whole (found by the seeded fuzz).
#[test]
fn an_arrow_function_after_a_missing_comma_keeps_its_error() {
    check(
        "function titles(todos: List<Todo>) -> List<TodoTitle> {\n    return list.map(todos, t\nodo => todo.title)\n}\n",
    );
}

/// A bracketed loop with no block after it says so beside its brackets:
/// fixing the brackets alone leaves a loop that isn't whole (found by the
/// `parse` fuzz target).
#[test]
fn a_bracketed_loop_without_a_block_keeps_its_error() {
    for text in [
        "function total(lines: List<Int>) -> Int {\n    for (const line of lines)\n    return 1\n}\n",
        "function total(lines: List<Int>) -> Int {\n    for (line in lines) return 1\n}\n",
    ] {
        check(text);
        assert!(!parse_file(text).checkable(), "{text}");
    }
    let whole = "function total(lines: List<Int>) -> Int {\n    for (const line of lines) {\n        log.info(\"line\")\n    }\n    return 1\n}\n";
    check(whole);
    let parse = parse_file(whole);
    assert!(parse.checkable());
    assert_eq!(parse.errors().len(), 1, "{:#?}", parse.errors());
}

#[test]
fn a_semicolon_after_a_declaration_word_is_not_split() {
    check("package; Postcodes.v3 {\n    jadpo: \"1.0\"\n}\n");
    check("use; shared/types { Pence }\n");
}

/// A `;` before `!=` isn't split onto a line of its own, which `!=`
/// can't start.
#[test]
fn a_semicolon_before_an_infix_not_equal_is_not_split() {
    check(
        "entity Todo {\n    id: Uuid\n    deleted_at: Instant?\n\n    lifecycle: {\n        visible: deleted_at; != none\n    }\n}\n",
    );
}

/// A `;` before a word that joins two values, `in` among them, isn't
/// split onto a line of its own, which that word can't start.
#[test]
fn a_semicolon_before_an_infix_word_is_not_split() {
    check(
        "query todos_by_ids(todo_ids: List<Todo.id>) -> List<TodoView> {\n    from: Todo\n    where: Todo.id ;in todo_ids\n    limit: 100\n}\n",
    );
}

/// A `;` after SQL's `NOT`, `AND` or `OR` isn't split onto a line of its
/// own: their edit makes them `not`, `and` or `or`, which can't end a line.
#[test]
fn a_semicolon_after_a_capital_logical_word_is_not_split() {
    check(
        "/// What a cup of coffee is made with.\ntype Recipe = Object {\n    milk:NOT ; Percentage\n}\n\nentity Coffee {\n    id: Uuid\n    recipe: Recipe\n}\n",
    );
    check("function f(a: Flag, b: Flag) -> Flag {\n    return a AND; b\n}\n");
    check("function f(a: Flag, b: Flag) -> Flag {\n    return a OR; b\n}\n");
}

#[test]
fn a_semicolon_opening_a_line_keeps_its_indent() {
    check("library security {\n    constant a: Int = 5\n    /// B.\n;    constant b: Int = 3\n}\n");
    check("library security {\n    constant a: Int = 5\n    ;constant b: Int = 3\n}\n");
}

/// An import another language writes, its last character of several bytes.
#[test]
fn an_import_may_end_in_any_character() {
    for end in ["\u{344}", "é", "語", "🧀"] {
        for after in ["", "\n", "\n\nfunction f() {}\n"] {
            check(&format!("import {{ Loaf }} from \"{end}{after}"));
        }
    }
    check("import {extoujMJQE 8t %} from \"\u{344}\n   !==tupn cou.pu}\n");
}

#[test]
fn mutated_examples_never_break_the_parser() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let examples = examples::all();
    assert!(examples.len() > 500);
    for example in &examples {
        check(&example.source);
        for _ in 0..6 {
            check(&mutate(&example.source, &mut rng));
        }
    }
}

#[test]
fn hostile_input_is_survived() {
    let mut inputs = vec![
        // An arm with no pattern whose result is a statement (found by the
        // seeded fuzz).
        "function f(s: Int) -> Int {\n    return match s {\n        1 -> 1\n        ->var mut  2\n    }\n}\n".to_string(),
        "(".repeat(20_000),
        "{".repeat(20_000),
        "[".repeat(20_000),
        "<".repeat(5_000),
        format!(
            "function f() -> T {{\n    return {}\n}}\n",
            "(".repeat(5_000)
        ),
        format!("type A = Object {{\n{}\n}}\n", "    x: List<".repeat(2_000)),
        "\"".repeat(1_000),
        "}}}}{{{{".repeat(1_000),
        "/{a}/{b}".repeat(500),
        String::from_utf8_lossy(&(0u8..=255).collect::<Vec<u8>>()).into_owned(),
        "\u{feff}type A = Int {}\r\n".to_string(),
        // An `if` with no condition before a closing brace.
        "type A = Int {}\nif }\n".to_string(),
        String::new(),
    ];
    inputs.push("not not not not ".repeat(5_000));
    // A long `else if` chain and deeply nested template tags (Phase 1
    // review, finding 18).
    inputs.push(format!(
        "function f(n: Count) -> Count {{\n    if (n == 0) {{\n        return n\n    }}{}\n    return n\n}}\n",
        " else if (n == 1) {\n        return n\n    }".repeat(5_000)
    ));
    inputs.push("{{ if a }}".repeat(5_000));
    inputs.push("{{ for a in b }}".repeat(5_000));
    inputs.push("- ".repeat(20_000));
    // Habits written tight against their neighbours: the edits keep the
    // words apart.
    inputs.push("function f(a: Flag, b: Flag): Flag {\n    return !a&&b||a===b;\n}\n".to_string());
    inputs.push("function f(a: Flag)->Flag {\n    return a AND(b) OR NOT(a)\n}\n".to_string());
    // A `;` before what can't start a line isn't a clean split.
    inputs.push(
        "type A = Output {\n    flour: Grams;?\n    total: Grams;, ;: ;= ;+ ;)\n}\n".to_string(),
    );
    // `=` before a `/` isn't a clean `:`: after `:` the lexer reads
    // `/_length` as a route path, so the edit changes the rest of the line.
    inputs.push(
        "/// How a baker signs in.{\ntype Handle = Text {\n    mine =/_length: 3\n    max_length: 40\n}\n"
            .to_string(),
    );
    inputs.push("function f() -> Unit {\n    g(mine =/_length: 3)\n}\n".to_string());
    // A `#` comment tight after a `/`: `//` there would be `///`, a doc
    // comment, so the edit keeps them apart.
    inputs.push("routes Outlets {\n    prefix: /#outlets\n}\n".to_string());
    inputs.push("function f(a: Count) -> Count {\n    return a /# half\n}\n".to_string());
    // A member's value read as a key, `ޡttps:`, after a character the
    // lexer doesn't know, written in two bytes: the message naming the key
    // is cut from the text at a character's boundary (found by the
    // coverage-guided fuzzer).
    inputs.push("x {\n    a: \u{7a1}ttps://e\n}\n".to_string());
    // A comma after a nullable field with another field on its line: with
    // the comma gone the `?` met the next key, which read as a ternary, so
    // a clean edit left a file with an error that isn't (found by the
    // coverage-guided fuzzer).
    inputs.push(
        "/// One email to send.\npublic type OutgoingEmail = Object {\n    from: Text\n    to: Text\n    subject: Text\n    html: Text?\n    text: Text?,    attachments: List<OutgoingAttachment>\n}\n"
            .to_string(),
    );
    // The same with a lower-case name, in a declaration and in a record,
    // and after `=` read as `:`.
    inputs.push("type E = Object {\n    a: text?, b: c\n}\n".to_string());
    inputs.push("function f() -> T {\n    return Foo { a: x?, b: y }\n}\n".to_string());
    inputs.push("type E = Object {\n    a = Text?, b: c\n}\n".to_string());
    // A line of `;` after a whole library, one error a round without the
    // run read as one (found by the coverage-guided fuzzer).
    inputs.push(format!(
        "library {{\n    version: \"1.0.0\"\n}}\n{}",
        ";".repeat(15)
    ));
    // A clean habit many times on a line, which takes a round each.
    inputs.push(format!(
        "function f(a: Flag) -> Flag {{\n    return {}a\n}}\n",
        "!".repeat(40)
    ));
    inputs.push(format!(
        "function f(a: Flag) -> Flag {{\n    return a{}\n}}\n",
        " && a".repeat(40)
    ));
    inputs.push(format!(
        "type E = Object {{ {} }}\n",
        "a: Text, ".repeat(40)
    ));
    // A reserved word behind a clean habit on its line: the edit brought
    // to light an error no edit makes (found by the coverage-guided fuzzer).
    inputs
        .push("use library\n\naction lend_book() -> Unit {\n!   library.borrow()\n}\n".to_string());
    // `IS NULL` tight after a generic type's `>`: its edit wrote `>== none`,
    // which read as `>=` and `=`, so the `<` never closed and its comma read
    // as a member's (found by the seeded fuzz).
    inputs.push(
        "use bookclub/types { ClubMemberName, MeetingRatings, Stars }\n\n/// A book's ratings, once both halves of the meeting have rated it.\ntype RatingTally = Output {\n    raters: Int\n    who_rated: Set<ClubMemberName>\n    mean_stars: Decimal\n    fans: MeetingRatings\n    star_labels: Map<ClubMemberName, Text>IS NULL\n    leaver_rating: Stas?\n    kept_ratings: MeetingRatings\n}\n"
            .to_string(),
    );
    for input in inputs {
        check(&input);
    }
}
