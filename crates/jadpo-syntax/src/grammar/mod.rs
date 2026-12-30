//! The recursive-descent grammar (`jadpo.ungram` written as code).
//!
//! Recovery happens at declaration and member boundaries: a mistake inside a
//! member or statement skips to the end of its line, and a mistake between
//! declarations skips to the next line that starts one. Each mistake is
//! reported once, with the reason and the next step written for the person
//! or agent who has to fix it.

mod habits;

use jadpo_diag::rule;

use crate::SyntaxKind::{self, *};
use crate::error::{SyntaxError, TextEdit};
use crate::lexer::is_method_word;
use crate::parser::{CompletedMarker, Parser};

/// Declarations that carry no name (area 1): once per project, or once per
/// language file for `translations` (area 10).
pub(crate) const SINGLETONS: &[&str] = &[
    "acceptance",
    "application",
    "authentication",
    "config",
    "flags",
    "locales",
    "migration",
    "policy",
    "principal",
    "provider",
    "suggestions",
    "thresholds",
    "translations",
];

/// The reserved words that start a declaration ([`at_decl`]), which the
/// editor offers where one may start (area 14, "Completion").
pub const DECLARATION_KEYWORDS: &[SyntaxKind] = &[
    TYPE_KW,
    FUNCTION_KW,
    ACTION_KW,
    QUERY_KW,
    FIXTURE_KW,
    ENTITY_KW,
    LIBRARY_KW,
    ROUTES_KW,
    SCHEDULE_KW,
    SUBSCRIBER_KW,
    CONSTANT_KW,
];

/// The words that start a declaration only where one is written
/// ([`contextual_decl`]): `test "..."`, `seed`, `package`, `resource`,
/// `provide`, `tools`, `journey`, `page`, `board` and
/// `component`.
pub const CONTEXTUAL_DECLARATIONS: &[&str] = &[
    "test",
    "seed",
    "package",
    "resource",
    "provide",
    "tools",
    "journey",
    "page",
    "board",
    "component",
];

/// The reserved words that start a statement ([`block_item`]).
pub const STATEMENT_KEYWORDS: &[SyntaxKind] =
    &[VAR_KW, RETURN_KW, IF_KW, FOR_KW, EMIT_KW, ASSERT_KW];

/// The reserved words that start an expression ([`can_start_expr`]).
pub const EXPRESSION_KEYWORDS: &[SyntaxKind] = &[
    TRUE_KW,
    FALSE_KW,
    NONE_KW,
    MATCH_KW,
    REJECT_KW,
    PROPAGATE_KW,
    ATTEMPT_KW,
    NOT_KW,
];

// --- files ------------------------------------------------------------------

pub(crate) fn source_file(p: &mut Parser<'_>) {
    let m = p.start();
    while !p.at_eof() {
        if at_use(p) {
            use_decl(p);
            continue;
        }
        if habits::at_import(p) {
            habits::import(p);
            continue;
        }
        if p.at(DECLINE_KW) {
            declined(p, top_level_decl);
            continue;
        }
        if at_decl(p) {
            let before = p.events.len();
            decl(p);
            if p.events.len() == before {
                p.bump_error();
            }
            continue;
        }
        expected_declaration(p);
        recover_to_declaration(p);
    }
    m.complete(p, SOURCE_FILE);
}

pub(crate) fn snippet(p: &mut Parser<'_>) {
    let m = p.start();
    while !p.at_eof() {
        let before = p.position();
        if at_use(p) {
            use_decl(p);
        } else if habits::at_import(p) {
            habits::import(p);
        } else if p.at(DECLINE_KW) && p.nth(1) != COLON {
            declined(p, |p| {
                if p.at(DECLINE_KW) || p.at(R_BRACE) || p.at_eof() {
                    no_declaration(p);
                } else if at_route_entry(p) {
                    route_entry(p);
                } else {
                    member_item(p, Members::Declaration);
                }
            });
        } else if at_decl(p) {
            decl(p);
        } else if at_route_entry(p) {
            route_entry(p);
        } else {
            block_item(p);
        }
        if p.position() == before {
            p.bump_error();
        }
    }
    m.complete(p, SNIPPET);
}

pub(crate) fn template(p: &mut Parser<'_>) {
    let m = p.start();
    template_body(p);
    while !p.at_eof() {
        // A stray `{{ else }}`, `{{ /if }}` or `{{ /for }}` at the top level.
        let (start, end) = p.range();
        let tag = template_tag_text(p);
        p.push_error(
            SyntaxError::new(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                format!("`{{{{ {tag} }}}}` has no matching `{{{{ if }}}}` or `{{{{ for }}}}`"),
                start,
                end,
            )
            .label("nothing to close here")
            .reason(
                "`{{ else }}` and `{{ /if }}` belong to an `{{ if }}` above them, and `{{ /for }}` to a `{{ for }}`.",
            )
            .next(format!(
                "Remove `{{{{ {tag} }}}}`, or add the `{{{{ if }}}}` it belongs to"
            )),
        );
        let e = p.start();
        skip_template_tag(p);
        e.complete(p, ERROR);
        template_body(p);
    }
    m.complete(p, TEMPLATE);
}

fn expected_declaration(p: &mut Parser<'_>) {
    let (start, end) = p.range();
    let text = p.current_text();
    let mut error = SyntaxError::new(
        &rule::SYNTAX_EXPECTED_DECLARATION,
        format!("`{text}` doesn't start a declaration"),
        start,
        end,
    )
    .label("expected a declaration")
    .reason(
        "A file holds declarations, such as `type`, `function`, `action`, `query` and `entity`, \
         each starting a line.",
    );
    if p.at(VAR_KW) {
        let after_mut = if p.nth(1) == MUT_KW { 2 } else { 1 };
        let rest_start = p.nth_range(after_mut).0;
        let rest_end = habits::line_code_end(p, rest_start);
        let rest = p.text()[rest_start as usize..rest_end.max(rest_start) as usize].to_string();
        error = error
            .reason(
                "`var` names a value inside a body; at the top of a file a fixed value is a \
                 `constant`.",
            )
            .next(format!("Write `constant {rest}`"))
            .edit(TextEdit::replace(start, rest_start, "constant "));
    } else if p.at(IDENT) && p.nth(1) == EQ {
        error = error
            .next(format!(
                "Start the declaration with `type`: `type {text} = ...`"
            ))
            .edit(TextEdit::insert(start, "type "));
    } else if p.at(IDENT) && p.nth(1) == L_BRACE {
        let words = SINGLETONS.iter().chain(
            [
                "entity",
                "library",
                "routes",
                "schedule",
                "subscriber",
                "tools",
                "journey",
                "page",
                "component",
            ]
            .iter(),
        );
        match crate::nearest(text, words.copied()) {
            Some(near) => {
                error = error
                    .reason(format!(
                        "A file holds declarations, such as `type`, `entity` and `{near}`; \
                         `{text}` isn't one. Did you mean `{near}`?"
                    ))
                    .next(format!("Use `{near}` instead of `{text}`"))
                    .edit(TextEdit::replace(start, end, near));
            }
            None => {
                error = error
                    .next("Start the line with a declaration keyword such as `type` or `function`")
            }
        }
    } else if p.at(DOT3) {
        error = error
            .message_override("`...` stands for code left out of an example")
            .label("not Jadpo code")
            .reason("Documentation examples use `...` for code they leave out; a source file has to say what it means.")
            .next("Replace `...` with the code it stands for");
    } else {
        error =
            error.next("Start the line with a declaration keyword such as `type` or `function`");
    }
    p.push_error(error);
}

/// Skips to the next line that starts a declaration.
fn recover_to_declaration(p: &mut Parser<'_>) {
    let m = p.start();
    loop {
        skip_balanced(p);
        if p.at_eof()
            || (p.on_new_line()
                && (at_decl(p) || at_use(p) || habits::at_import(p) || p.at(DECLINE_KW)))
        {
            break;
        }
    }
    m.complete(p, ERROR);
}

/// Consumes one token, or a whole bracketed group.
fn skip_balanced(p: &mut Parser<'_>) {
    let close = match p.current() {
        L_BRACE => R_BRACE,
        L_PAREN => R_PAREN,
        L_BRACK => R_BRACK,
        _ => {
            p.bump_any();
            return;
        }
    };
    let open = p.current();
    p.bump_any();
    let mut depth = 1u32;
    while !p.at_eof() {
        let kind = p.current();
        p.bump_any();
        if kind == open {
            depth += 1;
        } else if kind == close {
            depth -= 1;
            if depth == 0 {
                return;
            }
        }
    }
}

/// Skips the rest of the line (keeping brackets balanced), stopping before
/// a `}` that closes the enclosing block.
fn skip_line(p: &mut Parser<'_>) {
    if p.at_eof() || p.at(R_BRACE) || p.on_new_line() {
        return;
    }
    let m = p.start();
    loop {
        skip_balanced(p);
        if p.at_eof() || p.at(R_BRACE) || p.on_new_line() {
            break;
        }
    }
    m.complete(p, ERROR);
}

// --- imports -------------------------------------------------------------------

/// `use` starting a line, followed on the same line by a folder or domain:
/// `use shared/types { Pence }`, `use menu` (area 1, Imports). Anywhere
/// else `use` is an ordinary word, which naming reserves; `use and x` is
/// that word in an expression, so fixing `use && x` doesn't change its reading.
pub(crate) fn at_use(p: &Parser<'_>) -> bool {
    p.at_word("use")
        && p.on_new_line()
        && (p.nth(1) == IDENT || p.nth(1).is_keyword())
        && !matches!(p.nth(1), AND_KW | OR_KW)
        && !p.nth_on_new_line(1)
}

fn use_decl(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump_remap(USE_KW);
    let path = p.start();
    let path_start = p.range().0;
    use_segment(p);
    let mut colons = false;
    while (p.at(SLASH) || at_path_colons(p)) && !p.on_new_line() {
        if p.at(COLON) {
            // Rust's `use a::b::{C}`: one error for the line.
            if !colons {
                habits::path_colons(p, path_start);
                colons = true;
            }
            p.skip_token();
            p.skip_token();
            if p.at(L_BRACE) {
                break;
            }
        } else {
            p.bump(SLASH);
        }
        if (p.at(IDENT) || p.current().is_keyword()) && !p.on_new_line() {
            use_segment(p);
        } else {
            let found = p.found();
            let error = p
                .error_here(&rule::SYNTAX_EXPECTED_NAME, "Expected a folder after `/`")
                .label("expected a folder")
                .reason(format!(
                    "A `use` line names a domain's or `shared/`'s folder, such as `shared/types`; found {found}."
                ))
                .next("Name the folder after `/`, or remove `/`");
            p.push_error(error);
            break;
        }
    }
    path.complete(p, USE_PATH);
    if p.at(L_BRACE) && !p.on_new_line() {
        use_names(p);
    }
    if !p.at_eof() && !p.on_new_line() {
        let found = p.found();
        let error = p
            .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected the end of the `use` line")
            .label("expected the end of the line")
            .reason(format!(
                "A `use` line is `use <folder> {{ Names }}` or `use <domain>`, alone on its line; found {found}."
            ))
            .next("Put the names in braces after the folder, and anything else on its own line");
        p.push_error(error);
        skip_line(p);
    }
    m.complete(p, USE_DECL);
}

fn at_path_colons(p: &Parser<'_>) -> bool {
    p.at(COLON) && p.nth(1) == COLON && p.nth_adjacent(1)
}

/// One name in a `use` path. A folder may be a word a declaration starts
/// with (`routes`), so keywords are read as names here.
fn use_segment(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump_remap(IDENT);
    m.complete(p, NAME_REF);
}

/// `{ Pence, Percent }`: the names a `use` line brings in, separated by
/// commas, on one line or across several.
fn use_names(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    p.bump(L_BRACE);
    p.with_newlines(true, |p| {
        while !p.at(R_BRACE) && !p.at_eof() {
            if p.at(IDENT) {
                let name = p.start();
                p.bump(IDENT);
                name.complete(p, NAME_REF);
            } else {
                let found = p.found();
                let error = p
                    .error_here(&rule::SYNTAX_EXPECTED_NAME, "Expected a name to import")
                    .label("expected a name")
                    .reason(format!(
                        "The braces of a `use` line hold the names it brings in, separated by commas; found {found}."
                    ))
                    .next("Write the names the file takes from the folder, separated by commas");
                p.push_error(error);
                if p.at(L_BRACE) || at_decl(p) || at_use(p) {
                    return;
                }
                p.bump_error();
                continue;
            }
            if p.eat(COMMA) || p.at(R_BRACE) {
                continue;
            }
            if p.at(IDENT) {
                let error = p
                    .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected `,` between names")
                    .label("expected `,` before this name")
                    .reason("The names a `use` line brings in are separated by commas.")
                    .next("Add `,` between the names")
                    .edit(p.insert_after_prev(","));
                p.push_error(error);
                continue;
            }
            if !p.at_eof() && !at_decl(p) && !at_use(p) {
                let found = p.found();
                let error = p
                    .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected `,` or `}`")
                    .label("expected `,` or `}`")
                    .reason(format!(
                        "The names a `use` line brings in are separated by commas and end with `}}`; found {found}."
                    ))
                    .next("Separate the names with commas and close the braces");
                p.push_error(error);
                p.bump_error();
            } else {
                break;
            }
        }
    });
    if !p.eat(R_BRACE) {
        let (start, end) = p.range();
        let error = SyntaxError::new(
            &rule::SYNTAX_UNEXPECTED_TOKEN,
            "This list of names isn't closed",
            start,
            end,
        )
        .label("expected `}`")
        .also(open.0, open.1, "opened here")
        .reason("The names a `use` line brings in end with `}`.")
        .next("Add `}` after the last name")
        .edit(p.insert_after_prev(" }"));
        p.push_error(error);
    }
    m.complete(p, USE_NAMES);
}

// --- declarations -------------------------------------------------------------

fn contextual_decl(p: &Parser<'_>, n: usize) -> Option<SyntaxKind> {
    if p.nth(n) != IDENT {
        return None;
    }
    let word = p.nth_text(n);
    let next = p.nth(n + 1);
    let kind = match word {
        "test" if next == STRING => TEST_DECL,
        "seed" if next == L_BRACE || (next == IDENT && p.nth(n + 2) == L_BRACE) => SEED_DECL,
        "package" if next == IDENT && !p.nth_on_new_line(n + 1) => PACKAGE_DECL,
        "resource" if next == IDENT && p.nth(n + 2) == L_BRACE => RESOURCE_DECL,
        "provide" if next == IDENT && p.nth(n + 2) == L_BRACE => PROVIDE_DECL,
        "tools" if next == IDENT && p.nth(n + 2) == L_BRACE => TOOLS_DECL,
        "journey" if next == IDENT && p.nth(n + 2) == L_BRACE => JOURNEY_DECL,
        "page" | "board" if next == IDENT && p.nth(n + 2) == L_BRACE => PAGE_DECL,
        "component" if next == IDENT && p.nth(n + 2) == L_BRACE => COMPONENT_DECL,
        "metric" if next == IDENT && p.nth(n + 2) == EQ => METRIC_DECL,
        _ if next == L_BRACE && SINGLETONS.contains(&word) => SINGLETON_DECL,
        _ => return None,
    };
    Some(kind)
}

/// Whether a block that hasn't seen its `}` ends here, because a new
/// declaration starts: a declaration keyword on a new line, or a word that
/// only sometimes starts one (`config {`, `test "..."`) written at the
/// start of a line. Indented, such a word is a member of the block.
pub(crate) fn ends_block(p: &Parser<'_>) -> bool {
    if p.on_new_line()
        && p.at_column_zero()
        && (at_use(p) || habits::at_import(p) || (p.at(DECLINE_KW) && p.nth(1) != COLON))
    {
        return true;
    }
    if !p.on_new_line() || !at_decl(p) {
        return false;
    }
    // `type: Name` is a member that took a reserved word, not a declaration.
    if p.current().is_keyword() && p.nth(1) == COLON {
        return false;
    }
    let n = usize::from(p.at(PUBLIC_KW));
    // `constant` in a body is reported where it is (a body's fixed value
    // is `var`), so only one at the start of a line ends the block.
    !matches!(p.nth(n), IDENT | CONSTANT_KW) || p.at_column_zero()
}

pub(crate) fn at_decl(p: &Parser<'_>) -> bool {
    // `export`, `pub` and `async` from other languages may come first.
    let prefix = habits::decl_prefix_len(p);
    let public = usize::from(p.nth(prefix) == PUBLIC_KW);
    let n = prefix + public;
    if keyword_qualifier(p, n) {
        return false;
    }
    match p.nth(n) {
        kind if DECLARATION_KEYWORDS.contains(&kind) => true,
        IDENT => {
            contextual_decl(p, n).is_some()
                || habits::const_keyword_at(p, n)
                || habits::function_keyword_at(p, n).is_some()
                || habits::type_keyword_at(p, n).is_some()
                || (public == 1 && prefix == 0)
        }
        _ => public == 1 && prefix == 0,
    }
}

fn decl(p: &mut Parser<'_>) {
    let m = p.start();
    habits::decl_prefix(p);
    if p.at(PUBLIC_KW) {
        let v = p.start();
        p.bump(PUBLIC_KW);
        v.complete(p, VISIBILITY);
    }
    match p.current() {
        TYPE_KW => type_decl(p, m),
        FUNCTION_KW => callable(p, m, FUNCTION_DECL, false),
        CONSTANT_KW => constant_decl(p, m),
        ACTION_KW => callable(p, m, ACTION_DECL, false),
        QUERY_KW => callable(p, m, QUERY_DECL, true),
        FIXTURE_KW => {
            p.bump(FIXTURE_KW);
            name(p, "this fixture");
            if p.at(L_PAREN) {
                param_list(p);
            }
            if p.at(THIN_ARROW) {
                ret_type(p);
            }
            body_start(p, false);
            m.complete(p, FIXTURE_DECL);
        }
        ENTITY_KW => {
            p.bump_any();
            name(p, "this entity");
            if p.at(L_BRACE) {
                member_list(p, Members::Fields);
            } else {
                body_start(p, true);
            }
            m.complete(p, ENTITY_DECL);
        }
        LIBRARY_KW => keyword_named(p, m, LIBRARY_DECL, "this library"),
        ROUTES_KW => keyword_named(p, m, ROUTES_DECL, "this route group"),
        SCHEDULE_KW => keyword_named(p, m, SCHEDULE_DECL, "this schedule"),
        SUBSCRIBER_KW => keyword_named(p, m, SUBSCRIBER_DECL, "this subscriber"),
        IDENT => match contextual_decl(p, 0) {
            Some(TEST_DECL) => {
                p.bump_remap(TEST_KW);
                p.bump(STRING);
                body_start(p, false);
                m.complete(p, TEST_DECL);
            }
            Some(SEED_DECL) => {
                p.bump_remap(SEED_KW);
                if p.at(IDENT) {
                    name(p, "this seed");
                }
                body_start(p, false);
                m.complete(p, SEED_DECL);
            }
            Some(PACKAGE_DECL) => {
                p.bump_remap(PACKAGE_KW);
                path(p);
                body_start(p, true);
                m.complete(p, PACKAGE_DECL);
            }
            Some(METRIC_DECL) => metric_decl(p, m),
            Some(
                kind @ (RESOURCE_DECL | PROVIDE_DECL | TOOLS_DECL | JOURNEY_DECL | PAGE_DECL
                | COMPONENT_DECL),
            ) => {
                p.bump_remap(match kind {
                    RESOURCE_DECL => RESOURCE_KW,
                    PROVIDE_DECL => PROVIDE_KW,
                    TOOLS_DECL => TOOLS_KW,
                    JOURNEY_DECL => JOURNEY_KW,
                    _ if p.at_word("board") => BOARD_KW,
                    PAGE_DECL => PAGE_KW,
                    _ => COMPONENT_KW,
                });
                name(p, "this declaration");
                p.in_page = matches!(kind, JOURNEY_DECL | PAGE_DECL);
                body_start(p, true);
                p.in_page = false;
                m.complete(p, kind);
            }
            Some(_) => {
                let translations = p.at_word("translations");
                // `keeps:` names a route too (area 22).
                p.in_page = p.at_word("application");
                p.bump(IDENT);
                member_list(
                    p,
                    if translations {
                        Members::Headed
                    } else {
                        Members::Declaration
                    },
                );
                p.in_page = false;
                m.complete(p, SINGLETON_DECL);
            }
            None if habits::function_keyword_at(p, 0).is_some() => {
                habits::function_keyword(p, m);
            }
            None if habits::const_keyword_at(p, 0) => {
                habits::const_keyword(p);
                constant_decl(p, m);
            }
            None if habits::type_keyword_at(p, 0).is_some() => habits::type_keyword(p, m),
            None => {
                after_public(p);
                m.complete(p, ERROR);
            }
        },
        _ => {
            after_public(p);
            m.complete(p, ERROR);
        }
    }
}

/// A declaration at the top of a file, after its `decline` lines.
fn top_level_decl(p: &mut Parser<'_>) {
    if at_decl(p) && !p.at(DECLINE_KW) {
        decl(p);
    } else {
        no_declaration(p);
    }
}

/// `decline` lines, then the item `item` parses, which they become the
/// first children of (area 1, "Keeping code as it is, with a reason").
fn declined(p: &mut Parser<'_>, item: impl FnOnce(&mut Parser<'_>)) {
    let slot = p.start();
    while p.at(DECLINE_KW) && p.nth(1) != COLON {
        decline(p);
    }
    let at = p.events.len();
    item(p);
    // Otherwise nothing, or not one node, followed, and the item said so:
    // the lines stay where they are.
    if !slot.adopt(p, at) {
        slot.abandon(p);
    }
}

/// What follows `decline` lines isn't a declaration.
fn no_declaration(p: &mut Parser<'_>) {
    let found = p.found();
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_DECLARATION,
            "This decline has no declaration under it",
        )
        .label("expected a declaration")
        .reason(format!(
            "A `decline` line stands directly above the declaration or member whose finding it declines; found {found} instead."
        ))
        .next("Put the `decline` line directly above its declaration, or remove it");
    p.push_error(error);
}

/// `decline <rule>: "<reason>"`. A missing reason is left to the checker
/// (`decline.no_reason`), which says what to write.
fn decline(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(DECLINE_KW);
    if (p.at(IDENT) || p.current().is_keyword()) && !p.on_new_line() {
        let r = p.start();
        p.bump_remap(IDENT);
        while p.at(DOT)
            && (p.nth(1) == IDENT || p.nth(1).is_keyword())
            && !p.nth_on_new_line(1)
            && p.nth_adjacent(1)
        {
            p.bump(DOT);
            p.bump_remap(IDENT);
        }
        r.complete(p, DECLINE_RULE);
    } else {
        let error = p
            .error_here(&rule::SYNTAX_EXPECTED_NAME, "This decline names no rule")
            .label("expected a rule")
            .reason("A `decline` line names the rule it declines, then its reason: `decline library.similar_exists: \"<why>\"`.")
            .next("Write the rule's id after `decline`, as its error's `rule:` line gives it");
        p.push_error(error);
    }
    if p.at(COLON) && !p.on_new_line() {
        p.bump(COLON);
    } else if p.at(STRING) && !p.on_new_line() {
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "The reason needs a `:` before it",
            )
            .label("expected `:`")
            .reason("A `decline` line is the rule, a colon, then the reason in quotes.")
            .next("Add `:` after the rule")
            .edit(p.insert_after_prev(":"));
        p.push_error(error);
    }
    if p.at(STRING) && !p.on_new_line() {
        p.bump(STRING);
    }
    if !p.at_eof() && !p.on_new_line() && !p.at(R_BRACE) {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                format!("Expected the end of the decline, found {found}"),
            )
            .label("expected a new line")
            .reason("A `decline` line holds the rule and one quoted reason; the declaration starts on the next line.")
            .next("Move this to its own line, or remove it");
        p.push_error(error);
        skip_line(p);
    }
    m.complete(p, DECLINE);
}

/// `public` followed by something that isn't a declaration.
fn after_public(p: &mut Parser<'_>) {
    let found = p.found();
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_DECLARATION,
            "`public` has no declaration after it",
        )
        .label("expected a declaration")
        .reason(format!(
            "`public` marks a declaration another domain may use; found {found} instead."
        ))
        .next("Write the declaration after `public`, or remove `public`");
    p.push_error(error);
    skip_line(p);
}

fn keyword_named(p: &mut Parser<'_>, m: crate::parser::Marker, kind: SyntaxKind, what: &str) {
    p.bump_any();
    name(p, what);
    body_start(p, true);
    m.complete(p, kind);
}

/// `constant name: Type = value` (area 3, Constants). `const`, reported
/// as a habit, is read as `constant`.
fn constant_decl(p: &mut Parser<'_>, m: crate::parser::Marker) {
    p.bump_remap(CONSTANT_KW);
    if p.at(MUT_KW) || (p.at_word("mut") && !p.nth_on_new_line(1)) {
        let (start, end) = p.range();
        let to = p.nth_range(1).0.max(end);
        let error = SyntaxError::new(
            &rule::SYNTAX_EXPECTED_NAME,
            "A constant can't be `mut`",
            start,
            end,
        )
        .label("remove `mut`")
        .reason(
            "A constant never changes, so it has no mutable form; a value that changes is a \
             `var mut` inside a body.",
        )
        .next("Remove `mut`")
        .edit(TextEdit::replace(start, to, ""))
        .clean_recovery();
        p.push_error(error);
        p.skip_token();
    }
    let const_name = p.current_text().to_string();
    let name_end = p.range().1;
    name(p, "this constant");
    if p.eat(COLON) {
        ty(p, "the constant's type");
    } else {
        let error = SyntaxError::new(
            &rule::SYNTAX_VARIABLE_TYPE_REQUIRED,
            format!("`{const_name}` needs a type"),
            name_end.saturating_sub(const_name.len() as u32),
            name_end,
        )
        .label("expected `: Type` after the name")
        .reason(
            "Every constant states its type, as a signature does: `constant name: Type = value`.",
        )
        .next(format!(
            "Add the type after the name: `constant {const_name}: Type = ...`"
        ));
        p.push_error(error);
    }
    if p.eat(EQ) {
        if p.on_new_line() || p.at_eof() {
            let error = p
                .error_here(
                    &rule::SYNTAX_EXPECTED_EXPRESSION,
                    format!("`{const_name}` has no value"),
                )
                .label("expected a value after `=`")
                .reason("A constant is given its value where it is declared: `constant name: Type = value`.")
                .next(format!("Write `{const_name}`'s value after `=`"));
            p.push_error(error);
        } else {
            p.with_records(true, |p| {
                expr(p);
            });
        }
    } else {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                format!("`{const_name}` needs a value"),
            )
            .label("expected `=` and a value")
            .reason(format!(
                "A constant is given its value where it is declared: `constant name: Type = value`; found {found}."
            ))
            .next(format!("Write `= value` after `{const_name}`'s type"));
        p.push_error(error);
        skip_line(p);
    }
    m.complete(p, CONSTANT_DECL);
}

/// The `{` that opens a declaration's body: members or statements.
fn body_start(p: &mut Parser<'_>, members: bool) {
    if p.at(L_BRACE) {
        if members {
            member_list(p, Members::Declaration);
        } else {
            block(p);
        }
        return;
    }
    let found = p.found();
    let (start, _) = p.range();
    let error = SyntaxError::new(
        &rule::SYNTAX_UNEXPECTED_TOKEN,
        "Expected `{` to start the body",
        start,
        p.range().1,
    )
    .label("expected `{`")
    .reason(format!("A declaration's body is in braces; found {found}."))
    .next("Add `{` and the body, ending with `}`");
    p.push_error(error);
    skip_line(p);
}

fn type_decl(p: &mut Parser<'_>, m: crate::parser::Marker) {
    p.bump_remap(TYPE_KW);
    let type_name = p.current_text().to_string();
    name(p, "this type");
    if habits::go_struct(p, &type_name) {
        member_list(p, Members::Fields);
        m.complete(p, TYPE_DECL);
        return;
    }
    if !p.eat(EQ) && !p.at(L_BRACE) {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `=` after the type's name",
            )
            .label("expected `=`")
            .reason(format!(
                "Every type is written `type Name = Base {{ ... }}`; found {found}."
            ))
            .next(format!(
                "Write `type {type_name} = ` followed by its base and block"
            ));
        p.push_error(error);
        skip_line(p);
        m.complete(p, TYPE_DECL);
        return;
    }
    let mut base = None;
    let base_start = p.range().0;
    if p.at(L_BRACE) {
        let error = p
            .error_here(
                &rule::SYNTAX_TYPE_PARENT_REQUIRED,
                format!("`{type_name}` needs a base type"),
            )
            .label("expected a base before `{`")
            .reason(
                "Every type is written `type Name = Base { ... }`; the base says what it is \
                 built from, such as `Object`, `Enum`, `Input` or `Text`.",
            )
            .next(format!(
                "Add the base before `{{`, for example `type {type_name} = Object {{`"
            ));
        p.push_error(error);
    } else {
        base = ty(p, "the base type");
    }
    if p.at(L_BRACE) {
        let enum_body =
            base.is_some() && &p.text()[base_start as usize..p.prev_end() as usize] == "Enum";
        member_list(
            p,
            if enum_body {
                Members::Variants
            } else {
                Members::Fields
            },
        );
    } else if base.is_some() {
        let at = p.prev_end();
        let base_text = p.text()[base_start as usize..at as usize].to_string();
        let error = SyntaxError::new(
            &rule::SYNTAX_TYPE_BLOCK_REQUIRED,
            format!("`{type_name}` needs a block"),
            base_start,
            at,
        )
        .label("expected `{}` after the base")
        .reason(
            "Every type is written `type Name = Base { ... }`. Without a block it reads like \
             an alias, and Jadpo has no aliases: every type is a new type.",
        )
        .next(format!("Add `{{}}` after `{base_text}`"))
        .edit(TextEdit::insert(at, " {}"));
        p.push_error(error);
        skip_line(p);
    }
    m.complete(p, TYPE_DECL);
}

/// `metric name = Kind { by: [...] }` (area 16, "Custom metrics"): the
/// kind is read as a type's base is, and its block as a declaration's
/// members, which the checker reads.
fn metric_decl(p: &mut Parser<'_>, m: crate::parser::Marker) {
    p.bump_remap(METRIC_KW);
    name(p, "this metric");
    p.bump(EQ);
    ty(p, "the metric's kind");
    if p.at(L_BRACE) {
        member_list(p, Members::Declaration);
    } else {
        let at = p.prev_end();
        let error = SyntaxError::new(
            &rule::SYNTAX_TYPE_BLOCK_REQUIRED,
            "A metric needs a block",
            at,
            at,
        )
        .label("expected `{}` after the kind")
        .reason("A metric is written `metric name = Counter { by: [...] }`; its block says what it is counted by, and may be empty.")
        .next("Add `{}` after the kind")
        .edit(TextEdit::insert(at, " {}"));
        p.push_error(error);
        skip_line(p);
    }
    m.complete(p, METRIC_DECL);
}

fn callable(p: &mut Parser<'_>, m: crate::parser::Marker, kind: SyntaxKind, members: bool) {
    let (keyword, keyword_kind) = match kind {
        FUNCTION_DECL => ("function", FUNCTION_KW),
        ACTION_DECL => ("action", ACTION_KW),
        _ => ("query", QUERY_KW),
    };
    // `fn` and the like were reported as habits and read as `function`.
    p.bump_remap(keyword_kind);
    name(p, &format!("this {keyword}"));
    if p.at(L_PAREN) {
        param_list(p);
    } else {
        let found = p.found();
        let error = p
            .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected `(` and the parameters")
            .label("expected `(`")
            .reason(format!(
                "A {keyword} lists its parameters in brackets, even when there are none: `()`; found {found}."
            ))
            .next("Add the parameters in brackets after the name")
            .edit(p.insert_after_prev("()"));
        p.push_error(error);
    }
    if p.at(FAILS_KW) {
        fails_clause(p);
    }
    let arrow = p.range().0;
    if p.at(THIN_ARROW) {
        ret_type(p);
    } else if p.at(COLON) && !p.on_new_line() && (p.nth(1) == IDENT || p.nth(1).is_keyword()) {
        // TypeScript's and Kotlin's `): Type {`.
        let (start, end) = p.range();
        let spaced = p.prev_end() < start;
        habits::report(
            p,
            &crate::habits::COLON_RESULT,
            (":", "->"),
            (start, end),
            vec![TextEdit::replace(
                start,
                end,
                if spaced { "->" } else { " ->" },
            )],
            true,
        );
        let m = p.start();
        p.bump_remap(THIN_ARROW);
        ty(p, "the result type");
        m.complete(p, RET_TYPE);
    }
    if p.at(FAILS_KW) {
        let before = p.prev_end();
        let start = p.range().0;
        fails_clause(p);
        let end = p.prev_end();
        let clause = p.text()[start as usize..end as usize].to_string();
        let error = SyntaxError::new(
            &rule::SYNTAX_FAILS_AFTER_RESULT,
            "`fails` goes before `->`",
            start,
            end,
        )
        .label("after the result type")
        .reason("A signature says what can fail before what it returns: `fails A, B -> Result`.")
        .next(format!("Move `{clause}` before `->`"))
        .edit(TextEdit::replace(before, end, ""))
        .edit(TextEdit::insert(arrow, format!("{clause} ")));
        p.push_error(error);
    }
    if kind == QUERY_DECL && p.at(L_BRACE) {
        member_list(p, Members::Headed);
    } else {
        body_start(p, members);
    }
    m.complete(p, kind);
}

fn param_list(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    p.bump(L_PAREN);
    p.with_newlines(true, |p| {
        while !p.at(R_PAREN) && !p.at_eof() {
            if at_signature_end(p) {
                unclosed_params(p, open);
                return;
            }
            if p.at(IDENT) || p.current().is_keyword() {
                param(p);
            } else {
                let found = p.found();
                let error = p
                    .error_here(&rule::SYNTAX_EXPECTED_NAME, "Expected a parameter name")
                    .label("expected a name")
                    .reason(format!("Each parameter is `name: Type`; found {found}."))
                    .next("Write the parameter as `name: Type`");
                p.push_error(error);
                p.bump_error();
            }
            if p.eat(COMMA) {
                continue;
            }
            if p.at(R_PAREN) {
                break;
            }
            if at_signature_end(p) {
                unclosed_params(p, open);
                return;
            }
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_UNEXPECTED_TOKEN,
                    "Expected `,` or `)` after this parameter",
                )
                .label("expected `,` or `)`")
                .reason(format!(
                    "Parameters are separated by commas; found {found}."
                ))
                .next("Add `,` between the parameters");
            p.push_error(error);
            if !(p.at(IDENT) && p.on_new_line()) {
                p.bump_error();
            }
        }
        if !p.eat(R_PAREN) {
            unclosed_params(p, open);
        }
    });
    m.complete(p, PARAM_LIST);
}

fn at_signature_end(p: &Parser<'_>) -> bool {
    matches!(p.current(), THIN_ARROW | L_BRACE | FAILS_KW)
}

fn unclosed_params(p: &mut Parser<'_>, open: (u32, u32)) {
    let found = p.found();
    let (start, end) = p.range();
    let after = p.text()[..p.prev_end() as usize]
        .rsplit(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or("")
        .to_string();
    let error = SyntaxError::new(
        &rule::SYNTAX_UNEXPECTED_TOKEN,
        "This parameter list isn't closed",
        start,
        end,
    )
    .label(if p.at_eof() {
        "expected `)`".to_string()
    } else {
        format!("expected `)` before {found}")
    })
    .also(open.0, open.1, "opened here")
    .reason("The parameters end with `)`, before `fails`, `->` or the body.")
    .next(if after.is_empty() {
        "Add `)` after the last parameter".to_string()
    } else {
        format!("Add `)` after `{after}`")
    })
    .edit(p.insert_after_prev(")"));
    p.push_error(error);
}

fn param(p: &mut Parser<'_>) {
    let m = p.start();
    let param_name = p.current_text().to_string();
    name(p, "this parameter");
    if p.eat(COLON) {
        ty(p, "the parameter's type");
    } else {
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                format!("`{param_name}` needs a type"),
            )
            .label("expected `:` and a type")
            .reason("Every parameter has a type: `name: Type`.")
            .next(format!("Write `{param_name}: Type`"));
        p.push_error(error);
    }
    m.complete(p, PARAM);
}

fn fails_clause(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(FAILS_KW);
    loop {
        ty(p, "a failure");
        if !p.eat(COMMA) {
            break;
        }
    }
    m.complete(p, FAILS_CLAUSE);
}

fn ret_type(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(THIN_ARROW);
    ty(p, "the result type");
    m.complete(p, RET_TYPE);
}

/// A declared name. Reserved words are reported and kept, so the rest
/// still parses.
/// Declaration words the lexer reads as names, because a setting may use
/// them as its key (`package: Stripe.v2024_06_20`, `test: "..."`): they
/// are reserved wherever something is named (area 1, question 7).
pub const RESERVED_NAMES: &[&str] = &["package", "provide", "resource", "seed", "test", "use"];

/// The reserved words that are values, which no enum variant takes: beside
/// a `Kind?`, `Kind.none` would read as the `none` it isn't (area 2,
/// "Enums"). A field may have one of these names, being read through what
/// holds it.
pub const VALUE_WORDS: &[&str] = &["true", "false", "none"];

fn name(p: &mut Parser<'_>, what: &str) {
    match p.current() {
        IDENT if RESERVED_NAMES.contains(&p.current_text()) => {
            reserved_word(p);
            let m = p.start();
            p.bump(IDENT);
            m.complete(p, NAME);
        }
        IDENT => {
            let m = p.start();
            p.bump(IDENT);
            m.complete(p, NAME);
        }
        kind if kind.is_keyword() => {
            reserved_word(p);
            let m = p.start();
            p.bump_remap(IDENT);
            m.complete(p, NAME);
        }
        _ => {
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_EXPECTED_NAME,
                    format!("Expected a name for {what}"),
                )
                .label("expected a name")
                .reason(format!(
                    "Names are letters, digits and `_`, starting with a letter; found {found}."
                ))
                .next(format!("Give {what} a name"));
            p.push_error(error);
        }
    }
}

fn reserved_word(p: &mut Parser<'_>) {
    let word = p.current_text().to_string();
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_NAME,
            format!("`{word}` is a reserved word"),
        )
        .label("can't be a name")
        .reason(
            "Control-flow and declaration words are reserved, so they can't name a \
             declaration, parameter or variable; only a field or variant, in its type's body, \
             may take one.",
        )
        .next(format!("Choose another name than `{word}`"));
    p.push_error(error);
}

/// Whether the token `n` ahead is a reserved word written straight
/// before `.` and a name, as a domain or library named with one is
/// written (`library.borrow`). No declaration or statement starts that
/// way, so it is read as the name it was meant to be.
pub(crate) fn keyword_qualifier(p: &Parser<'_>, n: usize) -> bool {
    p.nth(n).is_keyword()
        && p.nth(n + 1) == DOT
        && p.nth_adjacent(n + 1)
        && (p.nth(n + 2) == IDENT || p.nth(n + 2).is_keyword())
        && p.nth_adjacent(n + 2)
}

/// `library.borrow`: the reserved word, reported, read as a name. The
/// tree is the one the renamed word would give, so the rest of the
/// project is still checked, and the checker leaves the error out when a domain's
/// folder is the word, since that folder is where it is reported.
fn reserved_qualifier(p: &mut Parser<'_>) {
    let word = p.current_text().to_string();
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_NAME,
            format!("`{word}` is a reserved word"),
        )
        .label("can't be a name")
        .reason(format!(
            "Control-flow and declaration words are reserved, so they can't name anything, a domain or library included; `{word}.` is read as one here."
        ))
        .next(format!("Rename what `{word}` names, and write its new name here"))
        .read_as_name();
    p.push_error(error);
}

fn name_ref(p: &mut Parser<'_>) -> bool {
    match p.current() {
        IDENT => {
            let m = p.start();
            p.bump(IDENT);
            m.complete(p, NAME_REF);
            true
        }
        _ => false,
    }
}

/// A name after `.`: any word, keywords included (`Access.public`).
fn field_name(p: &mut Parser<'_>) -> bool {
    let kind = p.current();
    if kind == IDENT || kind.is_keyword() {
        let m = p.start();
        p.bump_remap(IDENT);
        m.complete(p, NAME_REF);
        true
    } else {
        let found = p.found();
        let error = p
            .error_here(&rule::SYNTAX_EXPECTED_NAME, "Expected a name after `.`")
            .label("expected a name")
            .reason(format!(
                "A `.` is followed by the name of a field, operation or member; found {found}."
            ))
            .next("Write the name after `.`, or remove the `.`");
        p.push_error(error);
        false
    }
}

fn path(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    if !name_ref(p) {
        let found = p.found();
        let error = p
            .error_here(&rule::SYNTAX_EXPECTED_NAME, "Expected a name")
            .label("expected a name")
            .reason(format!("Found {found} where a name belongs."))
            .next("Write the name here");
        p.push_error(error);
    }
    while p.at(DOT) && !p.line_break_ends() {
        p.bump(DOT);
        if !field_name(p) {
            break;
        }
    }
    m.complete(p, PATH)
}

// --- types --------------------------------------------------------------------

fn ty(p: &mut Parser<'_>, what: &str) -> Option<CompletedMarker> {
    let start = p.range().0;
    if habits::at_go_slice(p) {
        // Go's `[]Tag`: reported, and the type after the brackets read.
        habits::go_slice(p);
        let done = ty(p, what);
        return done;
    }
    if !p.at(IDENT) {
        let found = p.found();
        if p.current().is_keyword() {
            reserved_word(p);
        } else {
            let error = p
                .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, format!("Expected {what}"))
                .label("expected a type")
                .reason(format!(
                    "A type is a name such as `Count`, `Order.id` or `List<Tag>`; found {found}."
                ))
                .next(format!("Write {what} here"));
            p.push_error(error);
            return None;
        }
    }
    let m = p.start();
    if p.current().is_keyword() {
        let path = p.start();
        let n = p.start();
        p.bump_remap(IDENT);
        n.complete(p, NAME_REF);
        path.complete(p, PATH);
    } else {
        path(p);
    }
    if p.at(L_ANGLE) && !p.line_break_ends() {
        generic_arg_list(p);
    }
    let mut done = m.complete(p, PATH_TYPE);
    // `Tag[]`, `list[Tag]` and `Tag | null` from other languages.
    if p.at(L_BRACK) && p.nth_adjacent(0) {
        if p.nth(1) == R_BRACK {
            habits::array_suffix(p, start);
        } else if let Some(jadpo) =
            habits::python_collection(&p.text()[start as usize..p.prev_end() as usize])
        {
            habits::python_brackets(p, start, jadpo);
        }
    }
    if p.at(ERROR)
        && p.current_text() == "|"
        && p.nth(1) == IDENT
        && crate::habits::is_null_word(p.nth_text(1))
        && !p.nth_on_new_line(1)
    {
        habits::null_union(p, start);
    }
    let mut levels = 0;
    while p.at(QUESTION) && !p.on_new_line() && p.enter() {
        levels += 1;
        let m = done.precede(p);
        p.bump(QUESTION);
        done = m.complete(p, NULLABLE_TYPE);
    }
    for _ in 0..levels {
        p.leave();
    }
    Some(done)
}

fn generic_arg_list(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(L_ANGLE);
    if !p.enter() {
        m.complete(p, GENERIC_ARG_LIST);
        return;
    }
    p.with_newlines(true, |p| {
        while !p.at(R_ANGLE) && !p.at_eof() {
            if ty(p, "a type").is_none() {
                break;
            }
            if !p.eat(COMMA) {
                break;
            }
        }
        if !p.eat(R_ANGLE) {
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_UNEXPECTED_TOKEN,
                    "Expected `>` to close the type's arguments",
                )
                .label("expected `>`")
                .reason(format!(
                    "`<` opened a list of types, as in `List<Tag>`; found {found}."
                ))
                .next("Add `>` after the last type");
            p.push_error(error);
        }
    });
    p.leave();
    m.complete(p, GENERIC_ARG_LIST);
}

/// Whether `<` starts a list of types (`List<Tag>`) rather than comparing.
fn generic_ahead(p: &Parser<'_>) -> bool {
    fn ty_ahead(p: &Parser<'_>, i: &mut usize, depth: u32) -> bool {
        if depth > 16 || p.nth(*i) != IDENT {
            return false;
        }
        *i += 1;
        while p.nth(*i) == DOT && p.nth(*i + 1) == IDENT {
            *i += 2;
        }
        if p.nth(*i) == L_ANGLE {
            *i += 1;
            loop {
                if !ty_ahead(p, i, depth + 1) {
                    return false;
                }
                if p.nth(*i) == COMMA {
                    *i += 1;
                    continue;
                }
                break;
            }
            if p.nth(*i) != R_ANGLE {
                return false;
            }
            *i += 1;
        }
        while p.nth(*i) == QUESTION {
            *i += 1;
        }
        true
    }
    let mut i = 1;
    loop {
        if !ty_ahead(p, &mut i, 0) {
            return false;
        }
        if p.nth(i) == COMMA {
            i += 1;
            continue;
        }
        break;
    }
    p.nth(i) == R_ANGLE
}

// --- members ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Members {
    /// A declaration's body, whose keys are settings: a reserved word is
    /// refused as one.
    Declaration,
    /// The block after a value (`TodoView { ... }`): every member has a
    /// value, and its key may be a field named with a reserved word.
    Record,
    /// A type's or entity's body, where a reserved word may name a field
    /// (area 2, "Field names").
    Fields,
    /// An `Enum`'s body, where a reserved word may name a variant as well,
    /// and a line with only a word on it is one.
    Variants,
    /// A query's or language file's body, whose keys are settings or
    /// messages as a declaration's are.
    Headed,
    /// A block inside one: a query's `group:`, `aggregate:` and `include:`,
    /// keyed by the fields of its result, and an enum's wording, keyed by
    /// its variants.
    HeadedBlock,
}

impl Members {
    /// Whether a reserved word before `:` is a name here.
    fn reserved_word_keys(self) -> bool {
        !matches!(self, Members::Declaration | Members::Headed)
    }

    /// What a `name: { ... }` block inside this one holds.
    fn nested(self) -> Members {
        match self {
            Members::Variants => Members::Fields,
            Members::Fields => Members::Declaration,
            Members::Headed => Members::HeadedBlock,
            other => other,
        }
    }
}

fn member_list(p: &mut Parser<'_>, context: Members) -> CompletedMarker {
    let m = p.start();
    let open = p.range();
    p.bump(L_BRACE);
    if !p.enter() {
        return m.complete(p, MEMBER_LIST);
    }
    let errors = p.error_count();
    p.with_newlines(false, |p| {
        p.with_records(true, |p| {
            while !p.at(R_BRACE) && !p.at_eof() {
                if ends_block(p)
                    && !p.at(FUNCTION_KW)
                    && !(context == Members::Variants && at_reserved_variant(p))
                {
                    break;
                }
                let before = p.position();
                member_item(p, context);
                if p.position() == before {
                    p.bump_error();
                }
            }
        })
    });
    p.stop_at_first_name_error(errors);
    p.leave();
    close_brace(p, open);
    m.complete(p, MEMBER_LIST)
}

fn close_brace(p: &mut Parser<'_>, open: (u32, u32)) {
    if p.eat(R_BRACE) {
        return;
    }
    let (start, end) = open;
    let found = p.found();
    let error = SyntaxError::new(
        &rule::SYNTAX_UNEXPECTED_TOKEN,
        "This `{` isn't closed",
        start,
        end,
    )
    .label("no matching `}`")
    .reason(format!(
        "Every `{{` is closed by a `}}`; found {found} before this one was."
    ))
    .next("Add `}` where the block ends");
    p.push_error(error);
}

fn at_route_entry(p: &Parser<'_>) -> bool {
    let (start, _) = p.range();
    p.at(IDENT) && is_method_word(p.text(), start as usize, p.current_text()) && p.nth(1) == SLASH
}

/// The number of tokens in a member key (`name`, `Todo.priority`) when one
/// followed by `:` starts here.
fn member_key_len(p: &Parser<'_>) -> Option<usize> {
    member_key_len_at(p, 0)
}

/// [`member_key_len`], `n` tokens ahead.
fn member_key_len_at(p: &Parser<'_>, n: usize) -> Option<usize> {
    if p.nth(n).is_keyword() && p.nth(n + 1) == COLON {
        // A field named with a reserved word (area 2).
        return Some(1);
    }
    if p.nth(n) != IDENT {
        return None;
    }
    let mut i = n + 1;
    while p.nth(i) == DOT && (p.nth(i + 1) == IDENT || p.nth(i + 1).is_keyword()) {
        i += 2;
    }
    (p.nth(i) == COLON).then_some(i - n)
}

/// [`member_key_len`] for a key whose first word is reserved:
/// `library.borrow:`.
fn keyword_key_len(p: &Parser<'_>) -> Option<usize> {
    let mut i = 1;
    while p.nth(i) == DOT && (p.nth(i + 1) == IDENT || p.nth(i + 1).is_keyword()) {
        i += 2;
    }
    (i > 1 && p.nth(i) == COLON).then_some(i)
}

/// A reserved word alone on its line in an `Enum`'s body: a variant, with
/// nothing after it that could start the declaration the word opens
/// elsewhere (`type Name = ...`).
fn at_reserved_variant(p: &Parser<'_>) -> bool {
    p.current().is_keyword() && (p.nth_on_new_line(1) || matches!(p.nth(1), R_BRACE | EOF | COMMA))
}

fn member_item(p: &mut Parser<'_>, context: Members) {
    match p.current() {
        _ if context == Members::Variants && at_reserved_variant(p) => {
            bare_member(p, context);
            if p.at(COMMA) && !p.on_new_line() {
                habits::member_comma(p);
            }
        }
        DECLINE_KW if p.nth(1) != COLON && p.in_body => decline_in_body(p),
        DECLINE_KW if p.nth(1) != COLON => declined(p, |p| {
            if p.at(DECLINE_KW) || p.at(R_BRACE) || p.at_eof() {
                no_declaration(p);
            } else {
                member_item(p, context);
            }
        }),
        DOT3 => elision(p),
        kind if kind.is_keyword() && keyword_qualifier(p, 0) && keyword_key_len(p).is_some() => {
            reserved_qualifier(p);
            member(p, context);
        }
        _ if at_decl(p) && !(p.current().is_keyword() && p.nth(1) == COLON) => decl(p),
        _ if at_route_entry(p) => route_entry(p),
        IDENT if context != Members::Record && at_rule_member(p) => rule_member(p),
        IDENT => {
            if member_key_len(p).is_some() {
                member(p, context);
            } else if habits::at_named_equals(p) {
                // `name = value` from C#, Kotlin and TypeScript.
                habits::member_equals(p, context);
            } else if p.nth_on_new_line(1) || matches!(p.nth(1), R_BRACE | EOF | COMMA) {
                bare_member(p, context);
                if p.at(COMMA) && !p.on_new_line() {
                    habits::member_comma(p);
                }
            } else {
                member_without_colon(p, context);
            }
        }
        kind if kind.is_keyword() && p.nth(1) == COLON => {
            if !context.reserved_word_keys() {
                reserved_word(p);
            }
            member(p, context);
        }
        STRING if p.nth(1) == COLON && !p.nth_on_new_line(1) => member(p, context),
        COLON => {
            let error = p
                .error_here(&rule::SYNTAX_EXPECTED_NAME, "This member has no name")
                .label("expected a name before `:`")
                .reason("Every member inside braces is `name: value`.")
                .next("Add the member's name before `:`");
            p.push_error(error);
            let m = p.start();
            p.bump(COLON);
            member_value(p, context);
            m.complete(p, MEMBER);
        }
        _ => {
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_UNEXPECTED_TOKEN,
                    format!("Expected a member, found {found}"),
                )
                .label("expected `name: value`")
                .reason("Inside braces, each line holds one member, written `name: value`.")
                .next("Write this line as `name: value`");
            p.push_error(error);
            skip_line_or_token(p);
        }
    }
}

/// `rule ends_after_start: ...`: `rule` is a word here only, before a name
/// and `:`, so a field may still be called `rule` (area 2, "Rules across
/// fields").
fn at_rule_member(p: &Parser<'_>) -> bool {
    p.current_text() == "rule"
        && (p.nth(1) == IDENT || p.nth(1).is_keyword())
        && p.nth(2) == COLON
        && !p.nth_on_new_line(1)
}

fn rule_member(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump_remap(RULE_KW);
    name(p, "this rule");
    p.bump(COLON);
    if p.on_new_line() || p.at(R_BRACE) || p.at_eof() {
        let rule_name = member_key_before_colon(p);
        let (start, end) = p.nth_range_before();
        let error = SyntaxError::new(
            &rule::SYNTAX_EXPECTED_EXPRESSION,
            format!("`rule {rule_name}:` has no condition"),
            start,
            end,
        )
        .label("expected a condition after `:`")
        .reason("A rule is `rule name: condition`, with the condition on the same line.")
        .next(format!("Write the condition after `rule {rule_name}:`"));
        p.push_error(error);
    } else {
        expr(p);
    }
    m.complete(p, RULE_MEMBER);
    member_end(p);
}

fn skip_line_or_token(p: &mut Parser<'_>) {
    let m = p.start();
    loop {
        skip_balanced(p);
        if p.at_eof() || p.at(R_BRACE) || p.on_new_line() {
            break;
        }
    }
    m.complete(p, ERROR);
}

fn elision(p: &mut Parser<'_>) {
    if !p.snippet {
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "`...` stands for code left out of an example",
            )
            .label("not Jadpo code")
            .reason("Documentation examples use `...` for code they leave out; a source file has to say what it means.")
            .next("Replace `...` with the code it stands for");
        p.push_error(error);
    }
    let m = p.start();
    p.bump(DOT3);
    m.complete(p, ELISION);
}

fn member_key(p: &mut Parser<'_>) {
    let k = p.start();
    // A quoted subject in an acceptance's `changes:` (area 18,
    // "Acceptances"): a route or another subject that isn't a dotted
    // name. Anywhere else the checker refuses it as a syntax error.
    if p.at(STRING) {
        p.bump(STRING);
        k.complete(p, MEMBER_KEY);
        return;
    }
    let n = p.start();
    p.bump_remap(IDENT);
    n.complete(p, NAME);
    while p.at(DOT) {
        p.bump(DOT);
        let n = p.start();
        p.bump_remap(IDENT);
        n.complete(p, NAME);
    }
    k.complete(p, MEMBER_KEY);
}

fn member(p: &mut Parser<'_>, context: Members) {
    let m = p.start();
    member_key(p);
    p.bump(COLON);
    member_value(p, context);
    m.complete(p, MEMBER);
    member_end(p);
}

fn member_value(p: &mut Parser<'_>, context: Members) {
    if p.at(L_BRACE) {
        member_list(p, context.nested());
        return;
    }
    if p.on_new_line() || p.at(R_BRACE) || p.at_eof() {
        let key = member_key_before_colon(p);
        let (start, end) = p.nth_range_before();
        let error = SyntaxError::new(
            &rule::SYNTAX_EXPECTED_EXPRESSION,
            format!("`{key}:` has no value"),
            start,
            end,
        )
        .label("expected a value after `:`")
        .reason("Every member inside braces is `name: value`, with the value on the same line.")
        .next(format!("Write the value after `{key}:`"));
        p.push_error(error);
        return;
    }
    if at_route_ref(p) {
        let m = p.start();
        p.bump(IDENT);
        route_path(p);
        m.complete(p, ROUTE_REF_EXPR);
        return;
    }
    p.member_value_start = Some(p.range().0);
    expr(p);
}

/// Whether a member's value names a route, `GET /orders/{order_id}` (area
/// 22): a method, then a path on the same line. Only a page's declaration
/// names one, so an action's body still refuses it.
fn at_route_ref(p: &Parser<'_>) -> bool {
    p.in_page
        && p.at(IDENT)
        && crate::lexer::HTTP_METHODS.contains(&p.current_text())
        && p.nth(1) == SLASH
        && !p.nth_on_new_line(1)
}

/// Whether the `?` here, after `lhs` from `start`, belongs to the type a
/// member's value names rather than opening an expression: a value starts
/// lower-case and a type doesn't (area 1), and the line then ends the
/// member or goes on to the next one. A value after the `?` still reads as
/// a choice from another language, `CONFIG ? 1 : 2`, since a member's type
/// is never followed by one.
fn nullable_member_type(p: &Parser<'_>, lhs: SyntaxKind, start: u32) -> bool {
    if p.member_value_start != Some(start)
        || !matches!(lhs, NAME_REF | FIELD_EXPR | GENERIC_EXPR | NULLABLE_EXPR)
    {
        return false;
    }
    let written = &p.text()[start as usize..p.prev_end() as usize];
    let names_a_type = lhs == GENERIC_EXPR
        || written
            .split('.')
            .any(|part| part.starts_with(char::is_uppercase));
    if !names_a_type {
        return false;
    }
    let mut after = 1;
    while p.nth(after) == QUESTION && !p.nth_on_new_line(after) {
        after += 1;
    }
    p.nth_on_new_line(after)
        || matches!(p.nth(after), R_BRACE | EOF)
        || member_key_len_at(p, after).is_some()
}

/// The key text of the member being parsed, for messages.
fn member_key_before_colon(p: &Parser<'_>) -> String {
    let text = &p.text()[..p.prev_end() as usize];
    let text = text.strip_suffix(':').unwrap_or(text);
    // The key starts after the last character that can't be in one, which
    // may be more than a byte long.
    let start = text
        .char_indices()
        .rfind(|&(_, c)| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .map_or(0, |(i, c)| i + c.len_utf8());
    text[start..].to_string()
}

/// After a member: a new line, `}`, or another member on the same line
/// (which the formatter moves to its own line).
fn member_end(p: &mut Parser<'_>) {
    if p.at(COMMA) && !p.on_new_line() {
        // Commas between members, from JSON and most languages.
        habits::member_comma(p);
    }
    if p.at_eof() || p.at(R_BRACE) || p.on_new_line() || p.at(DOT3) {
        return;
    }
    if p.at(IDENT) && (member_key_len(p).is_some() || p.nth(1) == R_BRACE) {
        return;
    }
    if p.current().is_keyword() && p.nth(1) == COLON {
        return;
    }
    let found = p.found();
    let error = p
        .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected the end of the line")
        .label("unexpected here")
        .reason(format!(
            "A member's value is one thing, such as a name, a call or a block; found {found} after it."
        ))
        .next("Remove it, or start a new member on its own line");
    p.push_error(error);
    skip_line(p);
}

fn bare_member(p: &mut Parser<'_>, context: Members) {
    if context == Members::Record {
        let word = p.current_text().to_string();
        let (start, end) = p.range();
        let error = SyntaxError::new(
            &rule::SYNTAX_COLON_REQUIRED,
            format!("`{word}` needs a value"),
            start,
            end,
        )
        .label("expected `name: value`")
        .reason("Every field in braces is written `name: value`; Jadpo has no shorthand that repeats the name.")
        .next(format!("Write `{word}: {word}`"))
        .edit(TextEdit::replace(start, end, format!("{word}: {word}")));
        p.push_error(error);
    }
    let m = p.start();
    let n = p.start();
    p.bump_remap(IDENT);
    n.complete(p, NAME);
    m.complete(p, BARE_MEMBER);
}

/// `format email`, `kind NotFound`, `paid { ... }`: a member missing `:`.
fn member_without_colon(p: &mut Parser<'_>, context: Members) {
    let word = p.current_text().to_string();
    let (start, end) = p.range();
    let line_end = p.text()[end as usize..]
        .find('\n')
        .map_or(p.text().len(), |i| end as usize + i);
    let value = p.text()[end as usize..line_end]
        .split("//")
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let error = SyntaxError::new(
        &rule::SYNTAX_COLON_REQUIRED,
        format!("`{word}` needs a colon before its value"),
        start,
        end,
    )
    .label(format!("expected `:` after `{word}`"))
    .reason(
        "Every member inside braces is `name: value`, with a colon even when the value is a block.",
    )
    .next(if p.nth(1) == L_BRACE {
        format!("Write `{word}: {{`")
    } else {
        format!("Write `{word}: {value}`")
    })
    .edit(TextEdit::insert(end, ":"));
    p.push_error(error);
    let m = p.start();
    let k = p.start();
    let n = p.start();
    p.bump(IDENT);
    n.complete(p, NAME);
    k.complete(p, MEMBER_KEY);
    if p.at(L_BRACE) {
        member_list(p, context.nested());
    } else if can_start_expr(p) {
        expr(p);
    }
    m.complete(p, MEMBER);
    skip_line(p);
}

/// The methods a route entry is written with (area 7): the runtime
/// answers `HEAD` and `OPTIONS` itself.
const ROUTE_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// The word a WebSocket route's entry is written with in place of a
/// method (area 7, "WebSockets"): its upgrade is a `GET`.
pub(crate) const WEBSOCKET: &str = "WEBSOCKET";

fn route_entry(p: &mut Parser<'_>) {
    let m = p.start();
    let method = p.current_text().to_string();
    if !ROUTE_METHODS.contains(&method.as_str()) && method != WEBSOCKET {
        let answered = matches!(method.as_str(), "HEAD" | "OPTIONS");
        let mut error = p
            .error_here(
                &rule::SYNTAX_EXPECTED_HTTP_METHOD,
                format!("`{method}` isn't a method a route is written with"),
            )
            .label(if answered {
                "answered by the runtime"
            } else {
                "not a route method"
            })
            .reason(if answered {
                format!(
                    "Routes are written with `GET`, `POST`, `PUT`, `PATCH` or `DELETE`, or `WEBSOCKET` for a socket; the runtime answers `{method}` for every route itself."
                )
            } else {
                "Routes are written with `GET`, `POST`, `PUT`, `PATCH` or `DELETE`, or `WEBSOCKET` for a socket.".to_string()
            });
        // A word another framework or plain English uses for a method
        // (`FETCH`), else a typo that keeps the first letter (`PSOT`).
        let meant = match method.as_str() {
            "FETCH" | "READ" | "LIST" | "SHOW" => Some("GET"),
            "CREATE" | "ADD" | "NEW" => Some("POST"),
            "UPDATE" | "EDIT" | "MODIFY" | "CHANGE" => Some("PATCH"),
            "REPLACE" | "SET" => Some("PUT"),
            "REMOVE" | "DESTROY" | "DEL" | "DROP" => Some("DELETE"),
            "WS" | "SOCKET" | "WEB_SOCKET" | "WSS" => Some(WEBSOCKET),
            _ => crate::nearest(&method, ROUTE_METHODS.iter().copied())
                .filter(|near| near.chars().next() == method.chars().next()),
        };
        error = match meant {
            Some(near) if !answered => {
                let (start, end) = p.range();
                error
                    .next(format!("Use `{near}` instead of `{method}`"))
                    .edit(TextEdit::replace(start, end, near))
            }
            _ if answered => error.next(format!("Remove the `{method}` route")),
            _ => error.next("Write the route with one of those methods"),
        };
        p.push_error(error);
    }
    p.bump(IDENT);
    route_path(p);
    body_start(p, true);
    m.complete(p, ROUTE_ENTRY);
}

fn route_path(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    let mut first = true;
    while p.at(SLASH) && (first || p.nth_adjacent(0)) {
        first = false;
        let s = p.start();
        p.bump(SLASH);
        if p.at(PATH_SEGMENT) {
            p.bump(PATH_SEGMENT);
        }
        if p.at(L_BRACE) && p.nth_adjacent(0) {
            path_param(p);
        }
        s.complete(p, ROUTE_SEGMENT);
    }
    m.complete(p, ROUTE_PATH)
}

fn path_param(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    p.bump(L_BRACE);
    p.with_newlines(true, |p| {
        name(p, "this placeholder");
        if p.eat(COLON) {
            ty(p, "the placeholder's type");
        }
        if !p.eat(R_BRACE) {
            let found = p.found();
            let error = SyntaxError::new(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "This placeholder isn't closed",
                open.0,
                open.1,
            )
            .label("no matching `}`")
            .reason(format!(
                "A path placeholder is `{{name}}` or `{{name: Type}}`; found {found}."
            ))
            .next("Add `}` after the placeholder");
            p.push_error(error);
        }
    });
    m.complete(p, PATH_PARAM);
}

// --- statements -----------------------------------------------------------------

fn block(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    let open = p.range();
    p.bump(L_BRACE);
    if !p.enter() {
        return m.complete(p, BLOCK);
    }
    let errors = p.error_count();
    let outer = std::mem::replace(&mut p.in_body, true);
    p.with_newlines(false, |p| {
        p.with_records(true, |p| {
            while !p.at(R_BRACE) && !p.at_eof() {
                if ends_block(p) {
                    break;
                }
                let before = p.position();
                block_item(p);
                if p.position() == before {
                    p.bump_error();
                }
            }
        })
    });
    p.in_body = outer;
    p.stop_at_first_name_error(errors);
    p.leave();
    close_brace(p, open);
    m.complete(p, BLOCK)
}

/// A `decline` line among a body's statements, or above a field of a value
/// built there.
fn decline_in_body(p: &mut Parser<'_>) {
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_STATEMENT,
            "A decline can't go inside a body",
        )
        .label("not a statement")
        .reason("A `decline` line stands directly above the declaration or member whose finding it declines, never among a body's statements.")
        .next("Move the `decline` line above the declaration the finding is on");
    p.push_error(error);
    skip_statement(p);
}

fn block_item(p: &mut Parser<'_>) {
    // `assert_eq!(a, b)`, `expect(a).toBe(b)` and the like.
    if matches!(p.current(), IDENT | ASSERT_KW) && habits::assertion(p) {
        return;
    }
    match p.current() {
        kind if kind.is_keyword() && keyword_qualifier(p, 0) => expr_stmt(p),
        VAR_KW => var_stmt(p),
        DECLINE_KW if p.nth(1) != COLON => {
            decline_in_body(p);
            return;
        }
        CONSTANT_KW => {
            // A fixed value inside a body is a `var` (area 3, Constants).
            let (start, end) = p.range();
            let error = SyntaxError::new(
                &rule::SYNTAX_EXPECTED_STATEMENT,
                "`constant` doesn't start a statement",
                start,
                end,
            )
            .label("write `var`")
            .reason(
                "A constant lives at the top of a file or in a library; inside a body a value \
                 that never changes is a `var`.",
            )
            .next("Use `var` instead of `constant`")
            .edit(TextEdit::replace(start, end, "var"))
            .clean_recovery();
            p.push_error(error);
            var_stmt(p);
        }
        RETURN_KW => return_stmt(p),
        IF_KW => if_stmt(p),
        FOR_KW => for_stmt(p),
        EMIT_KW => keyword_stmt(p, EMIT_KW, EMIT_STMT),
        ASSERT_KW => assert_stmt(p),
        DOT3 if p.nth_on_new_line(1) || p.nth(1) == R_BRACE => {
            elision(p);
            return;
        }
        ELSE_KW => {
            let error = p
                .error_here(&rule::SYNTAX_EXPECTED_STATEMENT, "`else` without an `if`")
                .label("no `if` before this")
                .reason("`else` follows the `}` that closes an `if` block.")
                .next("Put `else` right after the `if` block's `}`, or remove it");
            p.push_error(error);
            skip_line_or_token(p);
            return;
        }
        IDENT if member_key_len(p).is_some() => {
            member(p, Members::Declaration);
            return;
        }
        IDENT if p.at_word("while") || p.at_word("loop") => {
            let word = p.current_text().to_string();
            let error = p
                .error_here(&rule::SYNTAX_EXPECTED_STATEMENT, format!("Jadpo has no `{word}` loop"))
                .label("not a Jadpo statement")
                .reason("The only loop is `for item in items`, which always ends after its list; stop early with `return`.")
                .next("Loop over a list with `for`, or narrow it first with `list.filter`");
            p.push_error(error);
            skip_statement(p);
            return;
        }
        IDENT if habits::at_variable_keyword(p) => {
            habits::variable_keyword(p);
        }
        IDENT if (p.at_word("throw") || p.at_word("raise")) && !p.nth_on_new_line(1) => {
            habits::throw(p);
        }
        IDENT if habits::at_try_block(p) => {
            habits::try_block(p);
            return;
        }
        IDENT if p.at_word("foreach") && p.nth(1) == L_PAREN && !p.nth_on_new_line(1) => {
            for_stmt(p);
        }
        _ => expr_stmt(p),
    }
    statement_end(p);
}

fn skip_statement(p: &mut Parser<'_>) {
    let m = p.start();
    loop {
        skip_balanced(p);
        if p.at_eof() || p.at(R_BRACE) || p.on_new_line() {
            break;
        }
    }
    m.complete(p, ERROR);
}

fn statement_end(p: &mut Parser<'_>) {
    if p.at_eof() || p.at(R_BRACE) || p.on_new_line() {
        return;
    }
    let found = p.found();
    let error = p
        .error_here(
            &rule::SYNTAX_UNEXPECTED_TOKEN,
            "Expected the end of the line",
        )
        .label("unexpected here")
        .reason(format!(
            "Each statement is on a line of its own, with no `;`; found {found} after one."
        ))
        .next("Remove it, or move it to a line of its own");
    p.push_error(error);
    skip_line(p);
}

fn var_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    // `let` and the like were reported as habits and read as `var`.
    p.bump_remap(VAR_KW);
    if p.at_word("mut") {
        p.bump_remap(MUT_KW);
    } else {
        p.eat(MUT_KW);
    }
    let var_name = p.current_text().to_string();
    let name_end = p.range().1;
    name(p, "this variable");
    let typed = p.eat(COLON);
    if typed {
        ty(p, "the variable's type");
    }
    if !typed {
        missing_variable_type(p, &var_name, name_end);
    }
    if p.at(EQ) && (p.nth_on_new_line(1) || matches!(p.nth(1), R_BRACE | EOF)) {
        let (start, end) = p.range();
        let error = SyntaxError::new(
            &rule::SYNTAX_EXPECTED_EXPRESSION,
            format!("`{var_name}` has no value"),
            start,
            end,
        )
        .label("expected a value after `=`")
        .reason(
            "A variable is given its value on the line that declares it: `var name: Type = value`.",
        )
        .next(format!("Write `{var_name}`'s value after `=`"));
        p.push_error(error);
        p.bump(EQ);
    } else if p.eat(EQ) {
        stmt_value(p);
    } else {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                format!("`{var_name}` needs a value"),
            )
            .label("expected `=` and a value")
            .reason(format!(
                "A variable is given its value where it is declared: `var name: Type = value`; found {found}."
            ))
            .next(format!("Write `= value` after `{var_name}`'s type"));
        p.push_error(error);
    }
    m.complete(p, VAR_STMT);
}

/// `var price = Price(0.0)`: every variable states its type (area 2).
fn missing_variable_type(p: &mut Parser<'_>, var_name: &str, name_end: u32) {
    let mut error = SyntaxError::new(
        &rule::SYNTAX_VARIABLE_TYPE_REQUIRED,
        format!("`{var_name}` needs a type"),
        name_end.saturating_sub(var_name.len() as u32),
        name_end,
    )
    .label("expected `: Type` after the name")
    .reason("Every variable states its type, so a reader sees it where the value is introduced.");
    // `= Price(0.0)`: the type is the constructor's, and the literal takes it.
    let constructor = p.at(EQ)
        && p.nth(1) == IDENT
        && p.nth_text(1).starts_with(|c: char| c.is_ascii_uppercase())
        && p.nth(2) == L_PAREN;
    let literal_at = if p.nth(3) == MINUS { 4 } else { 3 };
    let literal = matches!(
        p.nth(literal_at),
        INT_NUMBER | DECIMAL_NUMBER | STRING | UNIT_NUMBER | TRUE_KW | FALSE_KW
    ) && p.nth(literal_at + 1) == R_PAREN
        && (p.nth_on_new_line(literal_at + 2) || p.nth(literal_at + 2) == R_BRACE);
    if constructor {
        let ty = p.nth_text(1).to_string();
        if literal {
            let (call_start, _) = p.nth_range(1);
            let (_, call_end) = p.nth_range(literal_at + 1);
            let (lit_start, _) = p.nth_range(3);
            let (_, lit_end) = p.nth_range(literal_at);
            let value = p.text()[lit_start as usize..lit_end as usize].to_string();
            error = error
                .next(format!("Write `var {var_name}: {ty} = {value}`"))
                .edit(TextEdit::insert(name_end, format!(": {ty}")))
                .edit(TextEdit::replace(call_start, call_end, value));
        } else {
            error = error
                .next(format!("Write `var {var_name}: {ty} = ...`"))
                .edit(TextEdit::insert(name_end, format!(": {ty}")));
        }
    } else {
        error = error.next(format!(
            "Add the type after the name: `var {var_name}: Type = ...`"
        ));
    }
    p.push_error(error);
}

fn stmt_value(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    p.stmt_value_start = Some(p.range().0);
    if habits::at_try_call(p) {
        // Swift's `try call()`, read as `attempt call()`.
        habits::try_call(p);
        return Some(attempt_expr(p));
    }
    if p.at(ATTEMPT_KW) {
        Some(attempt_expr(p))
    } else {
        expr(p)
    }
}

fn attempt_expr(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    let (attempt_start, _) = p.range();
    p.bump_remap(ATTEMPT_KW);
    p.attempting(expr);
    if p.at(L_BRACE) && !p.on_new_line() {
        member_list(p, Members::Record);
    } else if p.at(IDENT) && p.nth(1) == COLON && !p.on_new_line() {
        trailing_mappings(p, attempt_start);
    }
    m.complete(p, ATTEMPT_EXPR)
}

/// `attempt Count(n) invalid: TooBig`: the mappings written after the call
/// instead of in its block (area 4, "Construction failures by rule"). They
/// are kept as the block's members, so nothing else reports them, and the
/// edit moves them into a block, one per line.
fn trailing_mappings(p: &mut Parser<'_>, attempt_start: u32) {
    let before = p.prev_end();
    let (start, _) = p.range();
    let list = p.start();
    let mut written = Vec::new();
    while p.at(IDENT) && p.nth(1) == COLON && !p.on_new_line() {
        let (from, _) = p.range();
        let mapping = p.start();
        member_key(p);
        p.bump(COLON);
        if can_start_expr(p) && !p.on_new_line() {
            p.with_records(true, expr);
        }
        mapping.complete(p, MEMBER);
        written.push(p.text()[from as usize..p.prev_end() as usize].to_string());
    }
    list.complete(p, MEMBER_LIST);
    let end = p.prev_end();
    let line_start = p.text()[..attempt_start as usize]
        .rfind('\n')
        .map_or(0, |i| i + 1);
    let indent: String = p.text()[line_start..]
        .chars()
        .take_while(|c| *c == ' ')
        .collect();
    let mut block = String::from(" {");
    for mapping in &written {
        block.push_str(&format!("\n{indent}    {mapping}"));
    }
    block.push_str(&format!("\n{indent}}}"));
    let first = written.first().cloned().unwrap_or_default();
    let error = SyntaxError::new(
        &rule::SYNTAX_MAPPING_BLOCK_REQUIRED,
        "An `attempt`'s mappings go in a block after the call",
        start,
        end,
    )
    .label("after the call, not in a block")
    .reason("An `attempt` maps its failures in a block, one per line, the same form writes and integration calls use; a construction's keys are the rules that can break, with `invalid:` covering the rest.")
    .next(if written.len() == 1 {
        format!("Move `{first}` into a block after the call: `{{ {first} }}`")
    } else {
        "Move the mappings into a block after the call, one per line".to_string()
    })
    .edit(TextEdit::replace(before, end, block));
    p.push_error(error);
}

fn return_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(RETURN_KW);
    if !(p.at_eof() || p.at(R_BRACE) || p.on_new_line()) {
        stmt_value(p);
    }
    m.complete(p, RETURN_STMT);
}

fn if_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(IF_KW);
    condition(p);
    if_block(p);
    // `else if` branches are siblings in one list, however many there are:
    // a chain never nests the tree.
    while (p.at(ELSE_KW) && p.nth(1) == IF_KW) || habits::at_else_if(p) {
        if habits::at_else_if(p) {
            habits::else_if(p);
            continue;
        }
        let branch = p.start();
        p.bump(ELSE_KW);
        p.bump(IF_KW);
        condition(p);
        if_block(p);
        branch.complete(p, ELSE_IF);
    }
    if p.at(ELSE_KW) {
        let e = p.start();
        p.bump(ELSE_KW);
        if p.at(L_BRACE) {
            block(p);
        } else {
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_UNEXPECTED_TOKEN,
                    "Expected `{` or `if` after `else`",
                )
                .label("expected `{` or `if`")
                .reason(format!(
                    "`else` is followed by a block or another `if`; found {found}."
                ))
                .next("Add the `else` block in braces");
            p.push_error(error);
        }
        e.complete(p, ELSE_BRANCH);
    }
    m.complete(p, IF_STMT);
}

/// The block after an `if` or `else if` condition.
fn if_block(p: &mut Parser<'_>) {
    if p.at(L_BRACE) {
        block(p);
    } else {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `{` after the condition",
            )
            .label("expected `{`")
            .reason(format!("An `if` runs a block in braces; found {found}."))
            .next("Add `{` after the condition, and `}` after the block");
        p.push_error(error);
        skip_line(p);
    }
}

fn condition(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_PAREN) {
        let open = p.range();
        p.bump(L_PAREN);
        p.with_newlines(true, |p| {
            expr(p);
            if !p.eat(R_PAREN) {
                close_bracket_error(p, open, ")");
            }
        });
        if !p.at(L_BRACE) && infix_power(p).is_some() && !p.on_new_line() {
            let error = SyntaxError::new(
                &rule::SYNTAX_CONDITION_BRACKETS,
                "The whole condition goes in brackets",
                open.0,
                p.range().1,
            )
            .label("only part of the condition is bracketed")
            .reason("Conditions are always in brackets, `if (total > limit) {`, so the block can't be mistaken for part of the condition.")
            .next("Put brackets around the whole condition");
            p.push_error(error);
            while !p.at(L_BRACE) && !p.at_eof() && !p.on_new_line() {
                p.bump_error();
            }
        }
        m.complete(p, CONDITION);
        return;
    }
    let (start, _) = p.range();
    let checkpoint = p.error_count();
    p.with_records(false, |p| expr(p));
    let end = p.prev_end();
    if end <= start {
        // No condition at all: the expression's own error says so.
        m.complete(p, CONDITION);
        return;
    }
    let text = p.text()[start as usize..end as usize].to_string();
    let error = SyntaxError::new(
        &rule::SYNTAX_CONDITION_BRACKETS,
        "This condition needs brackets",
        start,
        end,
    )
    .label("expected `(` before the condition")
    .reason("Conditions are always in brackets, `if (total > limit) {`, so the block can't be mistaken for part of the condition.")
    .next(format!("Write `if ({text}) {{`"))
    .edit(TextEdit::insert(start, "("))
    .edit(TextEdit::insert(end, ")"));
    p.truncate_errors(checkpoint);
    p.push_error(error);
    m.complete(p, CONDITION);
}

fn close_bracket_error(p: &mut Parser<'_>, open: (u32, u32), close: &str) {
    let found = p.found();
    let error = SyntaxError::new(
        &rule::SYNTAX_UNEXPECTED_TOKEN,
        format!("Expected `{close}` to close this bracket"),
        open.0,
        open.1,
    )
    .label(format!("no matching `{close}`"))
    .reason(format!("Found {found} before the bracket was closed."))
    .next(format!("Add `{close}` where the bracket ends"));
    p.push_error(error);
}

fn for_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    let (for_start, _) = p.range();
    // `foreach` was reported with its brackets, and is read as `for`.
    p.bump_remap(FOR_KW);
    if p.at(L_PAREN) && !p.on_new_line() {
        // A loop that walks a list is read as Jadpo's form, so it needs its
        // block too: without that error, the brackets' edit would seem to
        // make the loop whole.
        if habits::for_brackets(p, for_start) {
            loop_block(p);
        } else if p.at(L_BRACE) {
            block(p);
        }
        m.complete(p, FOR_STMT);
        return;
    }
    name(p, "the loop's variable");
    if !p.eat(IN_KW) {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `in` after the loop's variable",
            )
            .label("expected `in`")
            .reason(format!(
                "A loop is `for item in items {{ }}`; found {found}."
            ))
            .next("Write `in` and the list to loop over");
        p.push_error(error);
    }
    p.with_records(false, |p| expr(p));
    loop_block(p);
    m.complete(p, FOR_STMT);
}

/// The block a loop runs, or the error that it has none.
fn loop_block(p: &mut Parser<'_>) {
    if p.at(L_BRACE) {
        block(p);
    } else {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `{` after the list",
            )
            .label("expected `{`")
            .reason(format!("A loop runs a block in braces; found {found}."))
            .next("Add the loop's block in braces");
        p.push_error(error);
    }
}

fn keyword_stmt(p: &mut Parser<'_>, keyword: SyntaxKind, kind: SyntaxKind) {
    let m = p.start();
    p.bump(keyword);
    expr(p);
    m.complete(p, kind);
}

fn assert_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(ASSERT_KW);
    // `assert emitted Event { ... }` (area 13): `emitted` is a keyword
    // only before the event's name on the same line, so a value called
    // `emitted` still reads as one.
    if p.at_word("emitted") && p.nth(1) == IDENT && !p.nth_on_new_line(1) {
        p.bump_remap(EMITTED_KW);
    }
    // `assert sent LampCommands(lamp.id)` (area 12, "Channels in tests"):
    // `sent` likewise, before the channel's name on the same line.
    if p.at_word("sent") && p.nth(1) == IDENT && !p.nth_on_new_line(1) {
        p.bump_remap(SENT_KW);
    }
    expr(p);
    if p.at(FAILS_KW) {
        let f = p.start();
        p.bump(FAILS_KW);
        ty(p, "the failure");
        f.complete(p, ASSERT_FAILS);
    }
    m.complete(p, ASSERT_STMT);
}

fn expr_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    let start = p.range().0;
    // `=` after the first value assigns.
    let saved = p.assigning;
    p.assigning = true;
    stmt_value(p);
    p.assigning = saved;
    if habits::at_increment(p) {
        habits::increment(p, start);
        m.complete(p, EXPR_STMT);
        return;
    }
    if p.at(EQ) && !p.on_new_line() {
        p.bump(EQ);
        stmt_value(p);
        m.complete(p, ASSIGN_STMT);
    } else {
        m.complete(p, EXPR_STMT);
    }
}

// --- expressions -----------------------------------------------------------------

fn can_start_expr(p: &Parser<'_>) -> bool {
    EXPRESSION_KEYWORDS.contains(&p.current())
        || keyword_qualifier(p, 0)
        || matches!(
            p.current(),
            IDENT
                | INT_NUMBER
                | DECIMAL_NUMBER
                | UNIT_NUMBER
                | STRING
                | L_PAREN
                | L_BRACK
                | MINUS
                | SLASH
                | DOT3
        )
}

pub(crate) fn expr(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    expr_bp(p, 0)
}

/// Binding power of the operator here, loosest first (area 3).
fn infix_power(p: &Parser<'_>) -> Option<(u8, SyntaxKind)> {
    let power = match p.current() {
        OR_KW => (1, OR_KW),
        AND_KW => (2, AND_KW),
        EQ2 | NEQ | IN_KW => (3, p.current()),
        IDENT if p.at_word("matches") => (3, MATCHES_KW),
        L_ANGLE | LTEQ | R_ANGLE | GTEQ => (4, p.current()),
        // `count++` and `count += 1` are habits a statement reports.
        PLUS | MINUS | STAR | SLASH if habits::at_increment(p) => return None,
        PLUS | MINUS => (5, p.current()),
        STAR | SLASH | PERCENT => (6, p.current()),
        // `&&` and `||` were reported by the lexer; read them as `and`/`or`.
        ERROR if p.current_text() == "||" => (1, OR_KW),
        ERROR if p.current_text() == "&&" => (2, AND_KW),
        _ => return None,
    };
    Some(power)
}

fn expr_bp(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    if !p.enter() {
        return None;
    }
    let result = expr_bp_inner(p, min);
    p.leave();
    result
}

fn expr_bp_inner(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    let start = p.range().0;
    let mut lhs = unary(p)?;
    // Each operator nests the tree one level deeper.
    let mut levels = 0;
    loop {
        // Operators from other languages: SQL's `AND` and `=`, `?? `, `? :`.
        if let Some((power, habit)) = habits::infix_habit(p) {
            let ternary = habit == habits::InfixHabit::Ternary;
            if power <= min || (ternary && min > 0) || p.line_break_ends() || !p.enter() {
                break;
            }
            levels += 1;
            lhs = habits::infix(p, lhs, start, power, habit);
            continue;
        }
        let Some((power, kind)) = infix_power(p) else {
            break;
        };
        // `Thing { a: x in: y }`: the next member's key, a field named with
        // the word, since no operand starts with `:`.
        if p.current().is_keyword() && p.nth(1) == COLON {
            break;
        }
        if power <= min || p.line_break_ends() || !p.enter() {
            break;
        }
        levels += 1;
        let m = lhs.precede(p);
        p.bump_remap(kind);
        expr_bp(p, power);
        lhs = m.complete(p, BIN_EXPR);
    }
    for _ in 0..levels {
        p.leave();
    }
    Some(lhs)
}

fn unary(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    match p.current() {
        kind if kind.is_keyword() && keyword_qualifier(p, 0) => {
            let start = p.range().0;
            let done = primary(p)?;
            Some(postfix(p, done, Some(start)))
        }
        NOT_KW | MINUS => {
            let m = p.start();
            p.bump_any();
            expr_bp(p, 7);
            Some(m.complete(p, PREFIX_EXPR))
        }
        // `!` was reported by the lexer, and SQL's `NOT` is reported here:
        // both read as `not`.
        ERROR if p.current_text() == "!" => {
            let m = p.start();
            p.bump_remap(NOT_KW);
            expr_bp(p, 7);
            Some(m.complete(p, PREFIX_EXPR))
        }
        IDENT if habits::at_capital_not(p) => {
            let m = p.start();
            habits::capital_not(p);
            expr_bp(p, 7);
            Some(m.complete(p, PREFIX_EXPR))
        }
        // `await x` and `new Type(x)` read as `x` and `Type(x)`.
        IDENT if habits::at_await(p) => {
            habits::await_word(p);
            unary(p)
        }
        IDENT if habits::at_new(p) => {
            habits::new_word(p);
            unary(p)
        }
        IDENT if habits::at_try_call(p) => {
            habits::try_call(p);
            let error = p
                .error_here(
                    &rule::SYNTAX_ATTEMPT_PLACEMENT,
                    "`attempt` can only start a statement",
                )
                .label("inside an expression")
                .reason(
                    "Every place a callable can stop early is at the start of a line: a `var`, \
                     an assignment, a `return`, or a statement of its own.",
                )
                .next("Move the call into its own `var` statement with `attempt`, then use the variable");
            p.push_error(error);
            let done = attempt_expr(p);
            Some(postfix(p, done, None))
        }
        ATTEMPT_KW => {
            let error = p
                .error_here(
                    &rule::SYNTAX_ATTEMPT_PLACEMENT,
                    "`attempt` can only start a statement",
                )
                .label("inside an expression")
                .reason(
                    "Every place a callable can stop early is at the start of a line: a `var`, \
                     an assignment, a `return`, or a statement of its own.",
                )
                .next("Move the call into its own `var` statement with `attempt`, then use the variable");
            p.push_error(error);
            let done = attempt_expr(p);
            Some(postfix(p, done, None))
        }
        _ => {
            let start = p.range().0;
            let done = primary(p)?;
            Some(postfix(p, done, Some(start)))
        }
    }
}

fn primary(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    let m = p.start();
    let kind = match p.current() {
        kind if kind.is_keyword() && keyword_qualifier(p, 0) => {
            reserved_qualifier(p);
            p.bump_remap(IDENT);
            NAME_REF
        }
        INT_NUMBER | DECIMAL_NUMBER | UNIT_NUMBER | STRING | TRUE_KW | FALSE_KW | NONE_KW => {
            p.bump_any();
            LITERAL
        }
        // `switch (x) {` and Kotlin's `when (x) {`, read as `match`.
        IDENT if habits::at_switch(p) => {
            habits::switch(p);
            match_expr(p);
            MATCH_EXPR
        }
        IDENT => {
            p.bump(IDENT);
            NAME_REF
        }
        // Go's `[]Tag` where a type is written as a value: the type.
        L_BRACK if habits::at_go_slice(p) => {
            habits::go_slice(p);
            p.bump(IDENT);
            NAME_REF
        }
        L_PAREN => {
            let open = p.range();
            p.bump(L_PAREN);
            p.with_newlines(true, |p| {
                p.with_records(true, |p| {
                    expr(p);
                    if !p.eat(R_PAREN) {
                        close_bracket_error(p, open, ")");
                    }
                })
            });
            PAREN_EXPR
        }
        L_BRACK => list(p),
        MATCH_KW => {
            match_expr(p);
            MATCH_EXPR
        }
        REJECT_KW => {
            p.bump(REJECT_KW);
            expr(p);
            REJECT_EXPR
        }
        PROPAGATE_KW => {
            p.bump(PROPAGATE_KW);
            PROPAGATE_EXPR
        }
        SLASH => {
            route_path(p);
            ROUTE_PATH_EXPR
        }
        DOT3 => {
            if !p.snippet {
                m.abandon(p);
                elision(p);
                return None;
            }
            p.bump(DOT3);
            ELISION_EXPR
        }
        // A typed hole: the checker says what goes here (area 2).
        UNDERSCORE => {
            p.bump(UNDERSCORE);
            HOLE_EXPR
        }
        kind if kind.is_keyword() && !p.on_new_line() && !p.at(ELSE_KW) => {
            reserved_value(p);
            p.bump_remap(IDENT);
            NAME_REF
        }
        _ => {
            m.abandon(p);
            expected_expression(p);
            return None;
        }
    };
    Some(m.complete(p, kind))
}

/// A reserved word where a value belongs. A field may be named with one,
/// but only `thing.type` reads it: alone, the word is never a name.
fn reserved_value(p: &mut Parser<'_>) {
    let word = p.current_text().to_string();
    let error = p
        .error_here(
            &rule::SYNTAX_EXPECTED_NAME,
            format!("`{word}` is a reserved word"),
        )
        .label("can't be read on its own")
        .reason(format!(
            "A field may be named with a reserved word, and is then read through what holds it, `thing.{word}`. On its own the word is never a name, so a rule's condition, which names fields alone, can't read one."
        ))
        .next(format!(
            "Read it as `thing.{word}`; in a rule's condition, rename the field"
        ));
    p.push_error(error);
}

fn expected_expression(p: &mut Parser<'_>) {
    let found = p.found();
    let (start, end) = if p.at_eof() || p.on_new_line() || p.at(R_BRACE) {
        p.nth_range_before()
    } else {
        p.range()
    };
    let error = SyntaxError::new(&rule::SYNTAX_EXPECTED_EXPRESSION, "Expected a value here", start, end)
        .label(if p.at_eof() || p.on_new_line() {
            "expected a value after this".to_string()
        } else {
            "expected a value".to_string()
        })
        .reason(format!(
            "A value is a name, a literal such as `1` or `\"text\"`, a call or a bracketed expression; found {found}."
        ))
        .next("Write the value here");
    p.push_error(error);
    if !(p.at_eof()
        || p.on_new_line()
        || matches!(p.current(), R_BRACE | R_PAREN | R_BRACK | COMMA | L_BRACE))
    {
        p.bump_error();
    }
}

/// The suffixes after a value that starts at `start` (when known, for the
/// edits of habits from other languages).
fn postfix(p: &mut Parser<'_>, lhs: CompletedMarker, start: Option<u32>) -> CompletedMarker {
    // Each suffix nests the tree one level deeper.
    let mut levels = 0;
    let mut chain = None;
    let done = postfix_levels(p, lhs, &mut levels, start, &mut chain);
    for _ in 0..levels {
        p.leave();
    }
    if let (Some(start), Some(chain)) = (start, chain) {
        habits::optional_chaining(p, start, chain);
    }
    done
}

fn postfix_levels(
    p: &mut Parser<'_>,
    mut lhs: CompletedMarker,
    levels: &mut u32,
    start: Option<u32>,
    chain: &mut Option<u32>,
) -> CompletedMarker {
    loop {
        if let Some(start) = start
            && habits::postfix_habit(p, &mut lhs, start, chain)
        {
            continue;
        }
        let suffix = matches!(p.current(), DOT | L_PAREN | L_BRACE | L_ANGLE | QUESTION);
        if suffix && !p.enter() {
            return lhs;
        }
        if suffix {
            *levels += 1;
        }
        lhs = match p.current() {
            DOT if !p.line_break_ends() => {
                let m = lhs.precede(p);
                p.bump(DOT);
                field_name(p);
                m.complete(p, FIELD_EXPR)
            }
            L_PAREN if !p.on_new_line() => {
                let m = lhs.precede(p);
                arg_list(p);
                m.complete(p, CALL_EXPR)
            }
            // `attempt Count(n) { max: TooBig }`: the block is the
            // attempt's mappings, as it is after an object literal,
            // `attempt Booking { ... } { ends_after_start: Backwards }`
            // (area 2, "Rules across fields").
            L_BRACE if p.attempted && matches!(lhs.kind(), CALL_EXPR | RECORD_EXPR) => return lhs,
            // `attempt subtotal + line.amount { currency_mismatch: ... }`:
            // only a type builds a value from a block, so a block after a
            // local's value holds the attempt's mappings (area 19, "The
            // standard operator table").
            L_BRACE
                if p.attempted
                    && matches!(lhs.kind(), NAME_REF | FIELD_EXPR)
                    && start.is_some_and(|at| p.lowercase_at(at)) =>
            {
                return lhs;
            }
            L_BRACE if p.records_allowed && !p.on_new_line() => {
                let m = lhs.precede(p);
                member_list(p, Members::Record);
                m.complete(p, RECORD_EXPR)
            }
            L_ANGLE if matches!(lhs.kind(), NAME_REF | FIELD_EXPR) && generic_ahead(p) => {
                let m = lhs.precede(p);
                generic_arg_list(p);
                m.complete(p, GENERIC_EXPR)
            }
            // `Name?` as a type, unless the `?` starts `??`, `?:` or a
            // ternary from another language. A member's type is always
            // the first: the next member may follow it on the line, which
            // looks like the arms of a ternary.
            QUESTION
                if !p.on_new_line()
                    && (start.is_some_and(|at| nullable_member_type(p, lhs.kind(), at))
                        || (!(p.nth_adjacent(1) && matches!(p.nth(1), QUESTION | COLON))
                            && !habits::ternary_ahead(p))) =>
            {
                let m = lhs.precede(p);
                p.bump(QUESTION);
                m.complete(p, NULLABLE_EXPR)
            }
            _ => return lhs,
        };
    }
}

fn arg_list(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    p.bump(L_PAREN);
    if !p.enter() {
        m.complete(p, ARG_LIST);
        return;
    }
    p.with_newlines(true, |p| {
        p.with_records(true, |p| {
            let mut named: Vec<(String, (u32, u32))> = Vec::new();
            while !p.at(R_PAREN) && !p.at_eof() {
                if matches!(p.current(), R_BRACE | R_BRACK) {
                    break;
                }
                let before = p.position();
                arg(p, &mut named);
                if p.position() == before {
                    p.bump_error();
                }
                if p.eat(COMMA) {
                    continue;
                }
                if p.at(R_PAREN) || p.at_eof() {
                    break;
                }
                let found = p.found();
                let error = p
                    .error_here(
                        &rule::SYNTAX_UNEXPECTED_TOKEN,
                        "Expected `,` or `)` after this argument",
                    )
                    .label("expected `,` or `)`")
                    .reason(format!("Arguments are separated by commas; found {found}."))
                    .next("Add `,` between the arguments, or `)` after the last one");
                p.push_error(error);
                if !(p.on_new_line() && can_start_expr(p)) {
                    while !p.at_eof() && !matches!(p.current(), COMMA | R_PAREN | R_BRACE) {
                        p.bump_error();
                    }
                    p.eat(COMMA);
                }
            }
        })
    });
    p.leave();
    if !p.eat(R_PAREN) {
        close_bracket_error(p, open, ")");
    }
    m.complete(p, ARG_LIST);
}

/// How many names `(a, b) ->` lists, when the argument starts with two or
/// more names in parentheses followed by `->`.
fn parameters_ahead(p: &Parser<'_>) -> Option<usize> {
    if !p.at(L_PAREN) {
        return None;
    }
    let mut at = 1;
    let mut names = 0;
    loop {
        if p.nth(at) != IDENT {
            return None;
        }
        names += 1;
        match p.nth(at + 1) {
            COMMA => at += 2,
            R_PAREN if names >= 2 && p.nth(at + 2) == THIN_ARROW => return Some(names),
            _ => return None,
        }
    }
}

/// `item -> expression`, or `(key, value) -> expression` with two
/// parameters or more in parentheses (area 19), when one starts here:
/// `false`, having read nothing, when none does.
fn inline_function(p: &mut Parser<'_>) -> bool {
    if p.at(IDENT) && p.nth(1) == THIN_ARROW {
        let lambda = p.start();
        name(p, "the function's parameter");
        p.bump(THIN_ARROW);
        expr(p);
        lambda.complete(p, LAMBDA_EXPR);
        return true;
    }
    let Some(names) = parameters_ahead(p) else {
        return false;
    };
    // The checker says how many the operation takes.
    let lambda = p.start();
    p.bump(L_PAREN);
    for index in 0..names {
        if index > 0 {
            p.bump(COMMA);
        }
        name(p, "the function's parameter");
    }
    p.bump(R_PAREN);
    p.bump(THIN_ARROW);
    expr(p);
    lambda.complete(p, LAMBDA_EXPR);
    true
}

fn arg(p: &mut Parser<'_>, named: &mut Vec<(String, (u32, u32))>) {
    let m = p.start();
    // `x => e`, `lambda x: e`, `|x| e`: inline functions from other
    // languages, read as `x -> e`.
    if habits::inline_function(p) {
        m.complete(p, ARG);
        return;
    }
    let equals = habits::at_named_equals(p);
    if equals {
        habits::named_equals(p);
    }
    if p.at(IDENT) && (p.nth(1) == COLON || equals) {
        let word = p.current_text().to_string();
        let range = p.range();
        if let Some((_, first)) = named.iter().find(|(name, _)| *name == word) {
            let error = SyntaxError::new(
                &rule::SYNTAX_NAMED_ARGUMENT_DUPLICATE,
                format!("`{word}:` is given twice"),
                range.0,
                range.1,
            )
            .label("given again here")
            .also(first.0, first.1, "first given here")
            .reason("Each named argument is given once.")
            .next(format!("Remove one of the `{word}:` arguments"));
            p.push_error(error);
        }
        named.push((word, range));
        name(p, "this argument");
        p.bump_remap(COLON);
        // A named argument's value may be an inline function too: a
        // batch's `each: row -> ...` (area 12).
        if !inline_function(p) {
            expr(p);
        }
    } else if inline_function(p) {
    } else {
        if let Some((first, first_range)) = named.first() {
            let (start, _) = p.range();
            let checkpoint = p.position();
            let first = first.clone();
            let first_range = *first_range;
            expr(p);
            let end = p.prev_end();
            if p.position() != checkpoint {
                let error = SyntaxError::new(
                    &rule::SYNTAX_POSITIONAL_AFTER_NAMED,
                    "A positional argument follows a named one",
                    start,
                    end,
                )
                .label("not named")
                .also(first_range.0, first_range.1, "named from here")
                .reason("Once an argument is named, every argument after it is named too.")
                .next(format!("Name this argument, or move it before `{first}:`"));
                p.push_error(error);
            }
        } else {
            expr(p);
        }
    }
    m.complete(p, ARG);
}

/// A reserved word that is a whole item of a list: a field named with it,
/// in `unique: [type, name]`, `read: [for]` or `order: [type desc]`, since
/// nothing else a list holds is a word and nothing more. `true`, `false` and
/// `none` are values in a list as they are anywhere.
fn reserved_list_name(p: &Parser<'_>) -> bool {
    p.current().is_keyword()
        && !matches!(p.current(), TRUE_KW | FALSE_KW | NONE_KW)
        && (matches!(p.nth(1), COMMA | R_BRACK) || matches!(p.nth_text(1), "asc" | "desc"))
}

/// A list, or a map literal when its first item is followed by `:`
/// (area 2, "A map literal"): which one it is, `LIST_EXPR` or `MAP_EXPR`.
fn list(p: &mut Parser<'_>) -> SyntaxKind {
    let open = p.range();
    p.bump(L_BRACK);
    if !p.enter() {
        return LIST_EXPR;
    }
    // Decided by the first item: a map when it is followed by `:`.
    let mut map: Option<bool> = None;
    p.with_newlines(true, |p| {
        p.with_records(true, |p| {
            while !p.at(R_BRACK) && !p.at_eof() {
                if matches!(p.current(), R_BRACE | R_PAREN) {
                    break;
                }
                let before = p.position();
                let item = if reserved_list_name(p) {
                    let m = p.start();
                    p.bump_remap(IDENT);
                    Some(m.complete(p, NAME_REF))
                } else {
                    expr(p)
                };
                if let Some(item) = item
                    && (p.at_word("asc") || p.at_word("desc"))
                {
                    let m = item.precede(p);
                    let kind = if p.at_word("asc") { ASC_KW } else { DESC_KW };
                    p.bump_remap(kind);
                    m.complete(p, ORDERED_EXPR);
                } else if let Some(item) = item
                    && p.at_word("nearest")
                {
                    // `F nearest v`: nearest first to the value (area 21).
                    let m = item.precede(p);
                    p.bump_remap(NEAREST_KW);
                    expr(p);
                    m.complete(p, ORDERED_EXPR);
                }
                if let Some(item) = item {
                    map_entry(p, item, &mut map);
                }
                if p.position() == before {
                    p.bump_error();
                }
                if p.eat(COMMA) {
                    continue;
                }
                if p.at(R_BRACK) || p.at_eof() {
                    break;
                }
                let found = p.found();
                let (what, items) = if map == Some(true) {
                    ("entry", "Map entries")
                } else {
                    ("item", "List items")
                };
                let error = p
                    .error_here(
                        &rule::SYNTAX_UNEXPECTED_TOKEN,
                        format!("Expected `,` or `]` after this {what}"),
                    )
                    .label("expected `,` or `]`")
                    .reason(format!("{items} are separated by commas; found {found}."))
                    .next(format!(
                        "Add `,` between the {what}s, or `]` after the last one"
                    ));
                p.push_error(error);
                if !(p.on_new_line() && can_start_expr(p)) {
                    while !p.at_eof() && !matches!(p.current(), COMMA | R_BRACK | R_BRACE) {
                        p.bump_error();
                    }
                    p.eat(COMMA);
                }
            }
        })
    });
    p.leave();
    if !p.eat(R_BRACK) {
        close_bracket_error(p, open, "]");
    }
    if map == Some(true) {
        MAP_EXPR
    } else {
        LIST_EXPR
    }
}

/// After a list's item: `: value` makes it a map literal's entry. The
/// first item decides whether the brackets hold a list or a map, and an
/// item of the other kind after it is an error.
fn map_entry(p: &mut Parser<'_>, item: CompletedMarker, map: &mut Option<bool>) {
    let entry = p.at(COLON);
    let is_map = *map.get_or_insert(entry);
    if entry {
        let m = item.precede(p);
        if !is_map {
            let error = p
                .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "A list item can't have a key")
                .label("`:` in a list")
                .reason(
                    "The first item here has no key, so the brackets hold a list; a map literal gives every entry a key and a value.",
                )
                .next("Give every item a key and `:` before its value, or remove `:` and the value from this one");
            p.push_error(error);
        }
        p.bump(COLON);
        if can_start_expr(p) {
            expr(p);
        } else {
            let found = p.found();
            let error = p
                .error_here(
                    &rule::SYNTAX_UNEXPECTED_TOKEN,
                    "Expected this entry's value",
                )
                .label("expected a value")
                .reason(format!(
                    "A map literal's entry is a key, `:` and its value; found {found}."
                ))
                .next("Write the entry's value after `:`");
            p.push_error(error);
        }
        m.complete(p, MAP_ENTRY);
    } else if is_map {
        let found = p.found();
        let error = p
            .error_here(&rule::SYNTAX_UNEXPECTED_TOKEN, "Expected `:` after this key")
            .label("expected `:`")
            .reason(format!(
                "The first entry here has a key, so the brackets hold a map, and each of its entries is a key, `:` and its value; found {found}."
            ))
            .next("Write `:` and the entry's value after the key");
        p.push_error(error);
    }
}

fn match_expr(p: &mut Parser<'_>) {
    // `switch` and `when` were reported as habits and read as `match`.
    p.bump_remap(MATCH_KW);
    p.with_records(false, |p| expr(p));
    if !p.at(L_BRACE) {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `{` and the match's arms",
            )
            .label("expected `{`")
            .reason(format!(
                "A `match` lists its arms in braces, one per line; found {found}."
            ))
            .next("Add the arms in braces after the value being matched");
        p.push_error(error);
        return;
    }
    let arms = p.start();
    let open = p.range();
    p.bump(L_BRACE);
    if !p.enter() {
        arms.complete(p, MATCH_ARM_LIST);
        return;
    }
    p.with_newlines(false, |p| {
        p.with_records(true, |p| {
            while !p.at(R_BRACE) && !p.at_eof() {
                if ends_block(p) {
                    break;
                }
                let before = p.position();
                match_arm(p);
                if p.position() == before {
                    p.bump_error();
                }
                statement_end(p);
            }
        })
    });
    p.leave();
    close_brace(p, open);
    arms.complete(p, MATCH_ARM_LIST);
}

fn match_arm(p: &mut Parser<'_>) {
    // `case P:`, `default:` and Kotlin's `else ->`, from other languages.
    if habits::switch_arm(p) {
        return;
    }
    let m = p.start();
    let pattern_start = p.range().0;
    pattern(p);
    let pattern_end = p.prev_end();
    if p.at(FAT_ARROW) {
        let (start, end) = p.range();
        habits::report(
            p,
            &crate::habits::FAT_ARROW_ARM,
            ("=>", "->"),
            (start, end),
            vec![TextEdit::replace(start, end, "->")],
            true,
        );
        p.bump_remap(THIN_ARROW);
    } else if !p.eat(THIN_ARROW) {
        let found = p.found();
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `->` after the pattern",
            )
            .label("expected `->`")
            .reason(format!("An arm is `pattern -> result`; found {found}."))
            .next("Write `->` and the arm's result after the pattern");
        p.push_error(error);
        skip_line(p);
        m.complete(p, MATCH_ARM);
        return;
    }
    if p.at(L_BRACE) {
        block(p);
    } else if p.on_new_line() || p.at(R_BRACE) || p.at_eof() {
        let (start, end) = p.nth_range_before();
        let error = SyntaxError::new(&rule::SYNTAX_EXPECTED_EXPRESSION, "This arm has no result", start, end)
            .label("expected a result after `->`")
            .reason("An arm's result is a value, `reject`, `propagate` or a block, on the same line as its pattern.")
            .next("Write the arm's result after `->`");
        p.push_error(error);
    } else if STATEMENT_KEYWORDS.contains(&p.current()) && !keyword_qualifier(p, 0) {
        // An arm with no pattern before its `->` ends before it starts.
        let pattern = p
            .text()
            .get(pattern_start as usize..pattern_end.max(pattern_start) as usize)
            .unwrap_or_default()
            .to_string();
        statement_arm(p, &pattern);
    } else {
        expr(p);
    }
    m.complete(p, MATCH_ARM);
}

/// A statement where an arm's result goes, as in `none -> assert false`:
/// read as the statement it is, with one error whose edit writes the block
/// around it (chunk 10.4e). Read alone, the word would be a reserved word
/// used as a name, which sends the reader the wrong way.
fn statement_arm(p: &mut Parser<'_>, pattern: &str) {
    let word = p.current_text().to_string();
    let (start, word_end) = p.range();
    block_item(p);
    let end = p.prev_end().max(word_end);
    let statement = p.text()[start as usize..end as usize].to_string();
    let error = SyntaxError::new(
        &rule::SYNTAX_EXPECTED_EXPRESSION,
        format!("`{word}` starts a statement, and an arm's result is a value"),
        start,
        word_end,
    )
    .label("a statement")
    .reason(format!(
        "An arm's result is a value, `reject`, `propagate` or a block; a statement such as `{word}` goes inside the block."
    ))
    .next(format!(
        "Write the statement in a block: `{pattern} -> {{ {statement} }}`"
    ))
    .edit(TextEdit::insert(start, "{ "))
    .edit(TextEdit::insert(end, " }"));
    p.push_error(error);
}

fn pattern(p: &mut Parser<'_>) {
    match p.current() {
        UNDERSCORE => {
            let m = p.start();
            p.bump(UNDERSCORE);
            m.complete(p, WILDCARD_PAT);
        }
        MINUS | INT_NUMBER | DECIMAL_NUMBER | UNIT_NUMBER | STRING | TRUE_KW | FALSE_KW
        | NONE_KW => {
            let m = p.start();
            p.eat(MINUS);
            let l = p.start();
            if matches!(
                p.current(),
                INT_NUMBER | DECIMAL_NUMBER | UNIT_NUMBER | STRING | TRUE_KW | FALSE_KW | NONE_KW
            ) {
                p.bump_any();
            }
            l.complete(p, LITERAL);
            m.complete(p, LITERAL_PAT);
        }
        IDENT if p.at_word("failure") && p.nth(1) == IDENT && !p.nth_on_new_line(1) => {
            let (start, _) = p.range();
            let (next, _) = p.nth_range(1);
            let failure = p.nth_text(1).to_string();
            let error = SyntaxError::new(
                &rule::SYNTAX_MATCH_PATTERN,
                "Failure arms have no `failure` prefix",
                start,
                start + 7,
            )
            .label("not part of a pattern")
            .reason("Failure names are types of their own, so an arm names the failure alone.")
            .next(format!("Write `{failure} -> ...`"))
            .edit(TextEdit::replace(start, next, ""));
            p.push_error(error);
            p.bump_error();
            case_pattern(p);
        }
        IDENT => case_pattern(p),
        _ => {
            let found = p.found();
            let error = p
                .error_here(&rule::SYNTAX_MATCH_PATTERN, "Expected a pattern")
                .label("expected a pattern")
                .reason(format!(
                    "An arm starts with a case such as `Status.open`, `some(x)`, a literal or `_`; found {found}."
                ))
                .next("Start the arm with the case it handles");
            p.push_error(error);
            if !matches!(p.current(), THIN_ARROW | FAT_ARROW | R_BRACE) && !p.at_eof() {
                p.bump_error();
            }
        }
    }
}

fn case_pattern(p: &mut Parser<'_>) {
    let m = p.start();
    let start = p.range().0;
    path(p);
    if p.at(L_PAREN) && !p.on_new_line() {
        let b = p.start();
        p.bump(L_PAREN);
        name(p, "the case's data");
        if !p.eat(R_PAREN) {
            let found = p.found();
            let error = p
                .error_here(&rule::SYNTAX_MATCH_PATTERN, "Expected `)` after the name")
                .label("expected `)`")
                .reason(format!(
                    "A case names its data with one name in brackets, as in `some(x)`; found {found}."
                ))
                .next("Close the brackets after the name");
            p.push_error(error);
        }
        b.complete(p, PAT_BINDING);
    } else if p.at(L_BRACE) && !p.on_new_line() {
        let case_end = p.prev_end();
        let case = p.text()[start as usize..case_end as usize].to_string();
        let variant = case.rsplit('.').next().unwrap_or("value").to_string();
        let (brace_start, _) = p.range();
        let e = p.start();
        skip_balanced(p);
        e.complete(p, ERROR);
        let brace_end = p.prev_end();
        let error = SyntaxError::new(
            &rule::SYNTAX_MATCH_PATTERN,
            "A match arm names a case's data in brackets",
            brace_start,
            brace_end,
        )
        .label("expected `(name)`")
        .reason(format!(
            "An arm binds a case's data to one name, `{case}({variant})`, and reads its fields from it, as in `{variant}.field`."
        ))
        .next(format!("Write `{case}({variant})`"))
        .edit(TextEdit::replace(case_end, brace_end, format!("({variant})")));
        p.push_error(error);
    }
    m.complete(p, CASE_PAT);
}

// --- templates -------------------------------------------------------------------

fn template_tag_text(p: &Parser<'_>) -> String {
    let mut i = 1;
    let mut words = Vec::new();
    while !matches!(p.nth(i), R_DBRACE | EOF) && i < 6 {
        words.push(p.nth_text(i).to_string());
        i += 1;
    }
    words.join(" ").replace("/ ", "/")
}

fn skip_template_tag(p: &mut Parser<'_>) {
    p.bump_any();
    while !p.at(R_DBRACE) && !p.at_eof() {
        p.bump_any();
    }
    p.eat(R_DBRACE);
}

fn at_tag(p: &Parser<'_>, word: SyntaxKind) -> bool {
    p.at(L_DBRACE) && p.nth(1) == word
}

fn at_tag_word(p: &Parser<'_>, word: &str) -> bool {
    p.at(L_DBRACE) && p.nth_word(1, word)
}

/// Whether a tag closes a block: `{{ /if }}`, `{{ /for }}`, or `{{ end }}`,
/// which once closed both and is still read, to say what does now.
fn at_end_tag(p: &Parser<'_>) -> bool {
    at_tag(p, SLASH) || at_tag_word(p, "end")
}

/// Parts up to the end of the input, or to an `{{ else }}` or the tag that
/// closes a block when inside one. Past the depth limit, the rest of the
/// template is skipped without recursing.
fn template_body(p: &mut Parser<'_>) {
    let m = p.start();
    if !p.enter() {
        while !p.at_eof() {
            p.bump_error();
        }
        m.complete(p, TEMPLATE_BODY);
        return;
    }
    while !p.at_eof() {
        if at_tag(p, ELSE_KW) || at_end_tag(p) {
            break;
        }
        match p.current() {
            TEMPLATE_TEXT => {
                let t = p.start();
                p.bump(TEMPLATE_TEXT);
                t.complete(p, TEMPLATE_LITERAL);
            }
            L_DBRACE if p.nth(1) == IF_KW => template_if(p),
            L_DBRACE if p.nth(1) == FOR_KW => template_for(p),
            L_DBRACE if p.nth_word(1, "include") => {
                let t = p.start();
                p.bump(L_DBRACE);
                p.bump_remap(INCLUDE_KW);
                expr(p);
                close_template_tag(p);
                t.complete(p, TEMPLATE_INCLUDE);
            }
            L_DBRACE => {
                let t = p.start();
                p.bump(L_DBRACE);
                expr(p);
                close_template_tag(p);
                t.complete(p, TEMPLATE_VALUE);
            }
            _ => p.bump_error(),
        }
    }
    p.leave();
    m.complete(p, TEMPLATE_BODY);
}

fn close_template_tag(p: &mut Parser<'_>) {
    if p.eat(R_DBRACE) {
        return;
    }
    let found = p.found();
    let error = p
        .error_here(
            &rule::SYNTAX_UNEXPECTED_TOKEN,
            "Expected `}}` to close this tag",
        )
        .label("expected `}}`")
        .reason(format!(
            "A template tag holds one value or keyword, then `}}}}`; found {found}."
        ))
        .next("Add `}}` at the end of the tag");
    p.push_error(error);
    while !p.at(R_DBRACE) && !p.at_eof() && !p.at(TEMPLATE_TEXT) {
        p.bump_error();
    }
    p.eat(R_DBRACE);
}

fn template_if(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    let tag = p.start();
    p.bump(L_DBRACE);
    p.bump(IF_KW);
    condition(p);
    close_template_tag(p);
    tag.complete(p, TEMPLATE_IF_TAG);
    template_body(p);
    while at_tag(p, ELSE_KW) {
        let branch = p.start();
        let tag = p.start();
        p.bump(L_DBRACE);
        p.bump(ELSE_KW);
        if p.eat(IF_KW) {
            condition(p);
        }
        close_template_tag(p);
        tag.complete(p, TEMPLATE_ELSE_TAG);
        template_body(p);
        branch.complete(p, TEMPLATE_ELSE);
    }
    end_tag(p, open, IF_KW, "if");
    m.complete(p, TEMPLATE_IF);
}

fn template_for(p: &mut Parser<'_>) {
    let m = p.start();
    let open = p.range();
    let tag = p.start();
    p.bump(L_DBRACE);
    p.bump(FOR_KW);
    name(p, "the loop's variable");
    if !p.eat(IN_KW) {
        let error = p
            .error_here(
                &rule::SYNTAX_UNEXPECTED_TOKEN,
                "Expected `in` after the loop's variable",
            )
            .label("expected `in`")
            .reason("A template loop is `{{ for item in items }}`.")
            .next("Write `in` and the list to loop over");
        p.push_error(error);
    }
    expr(p);
    close_template_tag(p);
    tag.complete(p, TEMPLATE_FOR_TAG);
    template_body(p);
    end_tag(p, open, FOR_KW, "for");
    m.complete(p, TEMPLATE_FOR);
}

fn end_tag(p: &mut Parser<'_>, open: (u32, u32), word: SyntaxKind, what: &str) {
    if at_tag(p, SLASH) && p.nth(2) == word {
        let tag = p.start();
        p.bump(L_DBRACE);
        p.bump(SLASH);
        p.bump(word);
        close_template_tag(p);
        tag.complete(p, TEMPLATE_END_TAG);
        return;
    }
    if at_tag_word(p, "end") {
        let (start, end) = p.nth_range(1);
        let error = SyntaxError::new(
            &rule::SYNTAX_UNEXPECTED_TOKEN,
            format!("This `{{{{ {what} }}}}` is closed by `{{{{ /{what} }}}}`"),
            start,
            end,
        )
        .label("doesn't say what it closes")
        .reason("The tag that closes a block says which block it closes, as an HTML tag does.")
        .next(format!("Write `{{{{ /{what} }}}}`"))
        .edit(TextEdit::replace(start, end, format!("/{what}")));
        p.push_error(error);
        let e = p.start();
        skip_template_tag(p);
        e.complete(p, ERROR);
        return;
    }
    let error = SyntaxError::new(
        &rule::SYNTAX_UNEXPECTED_TOKEN,
        format!("This `{{{{ {what} }}}}` has no `{{{{ /{what} }}}}`"),
        open.0,
        open.1,
    )
    .label("never closed")
    .reason(format!(
        "Every `{{{{ {what} }}}}` block ends with `{{{{ /{what} }}}}`, inside the block around it."
    ))
    .next(format!("Add `{{{{ /{what} }}}}` where the block ends"));
    p.push_error(error);
}

impl SyntaxError {
    fn message_override(mut self, message: &str) -> SyntaxError {
        self.message = message.to_string();
        self
    }
}
