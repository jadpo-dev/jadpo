//! The shape of the tree: where comments land (the sink's one rule), what
//! the typed AST reads back, and templates.

use jadpo_syntax::ast::{self, AstNode, Decl, SourceFile};
use jadpo_syntax::{SyntaxKind, parse_file, parse_template};

fn file(text: &str) -> SourceFile {
    let parse = parse_file(text);
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
    SourceFile::cast(parse.syntax()).expect("a source file")
}

#[test]
fn documentation_comments_are_a_declarations_first_children() {
    let source = file(
        "// a note\n\n/// Rounds to the penny.\n/// Ties go to even.\npublic function half_even(amount: Price) -> Price {\n    return amount\n}\n",
    );
    let decl = source.decls().next().expect("a declaration");
    let docs: Vec<String> = ast::doc_comments(decl.syntax())
        .iter()
        .map(|token| token.text().to_string())
        .collect();
    assert_eq!(docs, ["/// Rounds to the penny.", "/// Ties go to even."]);
    let Decl::FunctionDecl(function) = decl else {
        panic!("a function")
    };
    assert_eq!(
        function.name().expect("name").syntax().text().to_string(),
        "half_even"
    );
    assert!(function.visibility().is_some());
    assert_eq!(function.param_list().expect("params").params().count(), 1);
}

#[test]
fn a_trailing_comment_sits_beside_the_last_token_on_its_line() {
    let parse = parse_file("type Coins = Int {\n    min: 0  // never negative\n}\n");
    let comment = parse
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::COMMENT)
        .expect("the comment");
    let parent = comment.parent().expect("a parent");
    assert_eq!(
        parent.kind(),
        SyntaxKind::LITERAL,
        "with `0`, inside its node"
    );
}

#[test]
fn a_comment_on_its_own_line_leads_the_next_member() {
    let parse =
        parse_file("type Coins = Int {\n    min: 0\n    // the largest price\n    max: 100\n}\n");
    let comment = parse
        .syntax()
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::COMMENT)
        .expect("the comment");
    let member = comment.parent().expect("a parent");
    assert_eq!(member.kind(), SyntaxKind::MEMBER);
    assert!(member.text().to_string().ends_with("max: 100"));
}

#[test]
fn templates_hold_jadpo_inside_double_braces() {
    let text = "Hello {{ display_name }},\n{{ if (due_at != none) }}Due {{ temporal.format(due_at) }}.{{ else if (late) }}Late.{{ else }}No date.{{ /if }}\n{{ for todo in todos }}- {{ todo.title }}\n{{ /for }}{{ include button(label: t.open_app, url: app_url) }}\n";
    let parse = parse_template(text);
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
    assert_eq!(parse.syntax().to_string(), text);
    let kinds: Vec<SyntaxKind> = parse.syntax().descendants().map(|n| n.kind()).collect();
    for kind in [
        SyntaxKind::TEMPLATE_VALUE,
        SyntaxKind::TEMPLATE_IF,
        SyntaxKind::TEMPLATE_ELSE,
        SyntaxKind::TEMPLATE_FOR,
        SyntaxKind::TEMPLATE_INCLUDE,
        SyntaxKind::TEMPLATE_END_TAG,
    ] {
        assert!(kinds.contains(&kind), "{kind:?}");
    }
}

#[test]
fn an_unclosed_template_block_is_reported_where_it_opens() {
    let parse = parse_template("{{ if (a) }}text");
    let error = &parse.errors()[0];
    assert_eq!(error.message, "This `{{ if }}` has no `{{ /if }}`");
    assert_eq!(error.start, 0);
    let parse = parse_template("text {{ /if }}");
    assert_eq!(
        parse.errors()[0].message,
        "`{{ /if }}` has no matching `{{ if }}` or `{{ for }}`"
    );
}

#[test]
fn a_template_block_is_closed_by_its_own_word() {
    let messages = |text: &str| -> Vec<String> {
        let parse = parse_template(text);
        let errors = parse.errors().iter();
        errors.map(|error| error.message.clone()).collect()
    };
    let nested = "{{ for a in b }}\n{{ if (c) }}x{{ /if }}\n{{ /for }}";
    assert_eq!(messages(nested), Vec::<String>::new());
    assert_eq!(
        messages("{{ for a in b }}{{ if (c) }}x{{ /for }}"),
        ["This `{{ if }}` has no `{{ /if }}`"]
    );
    // What closed both before is told what closes each.
    let text = "{{ for a in b }}\n{{ if (c) }}x{{ end }}\n{{ end }}";
    assert_eq!(
        messages(text),
        [
            "This `{{ if }}` is closed by `{{ /if }}`",
            "This `{{ for }}` is closed by `{{ /for }}`"
        ]
    );
    let parse = parse_template(text);
    let mut edits: Vec<_> = parse.errors().iter().flat_map(|e| &e.edits).collect();
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.start));
    let mut fixed = text.to_string();
    for edit in edits {
        fixed.replace_range(edit.start as usize..edit.end as usize, &edit.text);
    }
    assert_eq!(fixed, nested);
}

#[test]
fn a_field_access_reads_the_name_after_the_dot() {
    let source = file("function f(a: Thing) -> Thing {\n    return a.b.c\n}\n");
    let fields: Vec<String> = source
        .syntax()
        .descendants()
        .filter_map(ast::FieldExpr::cast)
        .map(|field| {
            let left = field.expr().expect("left").syntax().to_string();
            let name = field.name_ref().expect("name").syntax().to_string();
            format!("{left} . {name}")
        })
        .collect();
    assert_eq!(fields, ["a.b . c", "a . b"]);
}

#[test]
fn use_lines_name_a_folder_and_what_they_bring_in() {
    let source = file("use shared/types { Coins, Percent }\nuse menu\n\ntype A = Int {}\n");
    let lines: Vec<(String, Vec<String>)> = source
        .use_decls()
        .map(|line| {
            let path = line
                .use_path()
                .map(|path| path.syntax().text().to_string())
                .unwrap_or_default();
            let names = line
                .use_names()
                .into_iter()
                .flat_map(|names| names.name_refs())
                .map(|name| name.syntax().text().to_string())
                .collect();
            (path, names)
        })
        .collect();
    assert_eq!(
        lines,
        [
            (
                "shared/types".to_string(),
                vec!["Coins".to_string(), "Percent".to_string()]
            ),
            ("menu".to_string(), Vec::new()),
        ]
    );
    // The declarations are counted without the `use` lines.
    assert_eq!(source.decls().count(), 1);
}

#[test]
fn use_is_reserved_where_something_is_named() {
    let parse = jadpo_syntax::parse_file("function use() -> Unit {}\n");
    assert_eq!(
        parse.errors().first().map(|e| e.message.as_str()),
        Some("`use` is a reserved word")
    );
}

#[test]
fn decline_lines_are_the_first_children_of_the_declaration_below() {
    let source = file(
        "/// Rounds for the till.\ndecline library.similar_exists: \"Rounds to 5p\"\ndecline constant.similar_exists: \"Another reason\"\npublic function till_round(price: Coins) -> Coins {\n    return price\n}\n",
    );
    let decl = source.decls().next().expect("a declaration");
    assert_eq!(decl.syntax().kind(), SyntaxKind::FUNCTION_DECL);
    let declines: Vec<(String, String)> = ast::declines(decl.syntax())
        .map(|decline| {
            (
                decline.decline_rule().expect("rule").id(),
                decline.reason().expect("reason").text().to_string(),
            )
        })
        .collect();
    assert_eq!(
        declines,
        [
            (
                "library.similar_exists".to_string(),
                "\"Rounds to 5p\"".to_string()
            ),
            (
                "constant.similar_exists".to_string(),
                "\"Another reason\"".to_string()
            ),
        ]
    );
    let docs: Vec<String> = ast::doc_comments(decl.syntax())
        .iter()
        .map(|token| token.text().to_string())
        .collect();
    assert_eq!(docs, ["/// Rounds for the till."]);
    let Decl::FunctionDecl(function) = decl else {
        panic!("a function")
    };
    assert_eq!(
        function.name().expect("name").syntax().text().to_string(),
        "till_round"
    );
}

#[test]
fn a_decline_line_above_a_member_or_a_library_function_belongs_to_it() {
    let source = file(
        "type Box = Object {\n    decline personal.unread: \"Kept for the regulator\"\n    width: Int\n}\n\nlibrary rounding {\n    decline library.similar_exists: \"Rounds down\"\n    function capped(amount: Int) -> Int {\n        return amount\n    }\n}\n",
    );
    let owners: Vec<SyntaxKind> = source
        .syntax()
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::DECLINE)
        .filter_map(|node| node.parent())
        .map(|parent| parent.kind())
        .collect();
    assert_eq!(owners, [SyntaxKind::MEMBER, SyntaxKind::FUNCTION_DECL]);
}

/// The keyword sets the editor offers (area 14, "Completion") are the ones
/// the parser starts declarations, statements and expressions with.
#[test]
fn the_keyword_sets_start_what_they_say() {
    let first = |text: &str| {
        parse_file(text)
            .syntax()
            .children()
            .next()
            .map(|node| node.kind())
    };
    for kind in jadpo_syntax::DECLARATION_KEYWORDS {
        let word = kind.text().expect("a keyword");
        let found = first(&format!("{word} thing {{}}\n"));
        assert!(
            found.is_some_and(|kind| kind != SyntaxKind::ERROR),
            "`{word}` starts {found:?}"
        );
    }
    for word in jadpo_syntax::CONTEXTUAL_DECLARATIONS {
        let text = if *word == "test" {
            "test \"it works\" {}\n".to_string()
        } else {
            format!("{word} thing {{}}\n")
        };
        let found = first(&text);
        assert!(
            found.is_some_and(|kind| kind != SyntaxKind::ERROR),
            "`{word}` starts {found:?}"
        );
    }
    let in_body = |line: &str| {
        let parse = parse_file(&format!("action a() -> Int {{\n    {line}\n}}\n"));
        let block = parse
            .syntax()
            .descendants()
            .find(|node| node.kind() == SyntaxKind::BLOCK)
            .expect("a block");
        block.children().next().expect("a statement")
    };
    for kind in jadpo_syntax::STATEMENT_KEYWORDS {
        let word = kind.text().expect("a keyword");
        let statement = in_body(&format!("{word} x"));
        assert!(
            !matches!(statement.kind(), SyntaxKind::EXPR_STMT | SyntaxKind::ERROR),
            "`{word}` starts {:?}",
            statement.kind()
        );
    }
    for kind in jadpo_syntax::EXPRESSION_KEYWORDS {
        let word = kind.text().expect("a keyword");
        let statement = in_body(&format!("return {word} x"));
        let value = statement.children().next().map(|node| node.kind());
        assert!(
            value.is_some_and(|kind| kind != SyntaxKind::ERROR),
            "`{word}` starts {value:?}"
        );
    }
}

#[test]
fn an_inline_function_reads_back_one_or_two_parameters() {
    let source = file(
        "function f(a: Thing) -> Thing {\n    return map.filter(list.map(a, item -> item), (key, value) -> key)\n}\n",
    );
    let names: Vec<Vec<String>> = source
        .syntax()
        .descendants()
        .filter_map(ast::LambdaExpr::cast)
        .map(|lambda| {
            lambda
                .names()
                .map(|name| name.syntax().text().to_string())
                .collect()
        })
        .collect();
    assert_eq!(names, [vec!["item"], vec!["key", "value"]]);
    // A parenthesised expression is still one: only names followed by `->`
    // are parameters.
    let source = file("function f(a: Thing) -> Thing {\n    return g((a), b)\n}\n");
    assert_eq!(
        source
            .syntax()
            .descendants()
            .filter_map(ast::LambdaExpr::cast)
            .count(),
        0
    );
}

#[test]
fn emitted_is_a_keyword_only_before_an_events_name() {
    // `assert emitted Event { ... }` (area 13): the event's record is the
    // assertion's value.
    let source = file(
        "test \"a todo is done\" {\n    assert emitted TodoDone {\n        todo_id: id\n    }\n    assert emitted == 2\n}\n",
    );
    let asserts: Vec<ast::AssertStmt> = source
        .syntax()
        .descendants()
        .filter_map(ast::AssertStmt::cast)
        .collect();
    assert_eq!(asserts.len(), 2);
    assert!(asserts[0].emitted_kw_token().is_some());
    assert!(matches!(asserts[0].expr(), Some(ast::Expr::RecordExpr(_))));
    // A value called `emitted` still reads as one.
    assert!(asserts[1].emitted_kw_token().is_none());
    assert!(matches!(asserts[1].expr(), Some(ast::Expr::BinExpr(_))));
}

#[test]
fn sent_is_a_keyword_only_before_a_channels_name() {
    // `assert sent Channel(key)` and `assert sent Channel(key) == message`
    // (area 12, "Channels in tests"): the channel's call is the value, or
    // the left of its comparison.
    let source = file(
        "test \"a lamp hears it\" {\n    assert sent LampCommands(lamp.id)\n    assert sent LampCommands(lamp.id) == command\n    assert sent == 2\n}\n",
    );
    let asserts: Vec<ast::AssertStmt> = source
        .syntax()
        .descendants()
        .filter_map(ast::AssertStmt::cast)
        .collect();
    assert_eq!(asserts.len(), 3);
    assert!(asserts[0].sent_kw_token().is_some());
    assert!(matches!(asserts[0].expr(), Some(ast::Expr::CallExpr(_))));
    assert!(asserts[1].sent_kw_token().is_some());
    assert!(matches!(asserts[1].expr(), Some(ast::Expr::BinExpr(_))));
    // A value called `sent` still reads as one.
    assert!(asserts[2].sent_kw_token().is_none());
}

/// `_` where a value goes is a typed hole, a value the checker answers
/// (area 2, "Typed holes"); in a pattern it stays the wildcard.
#[test]
fn an_underscore_value_is_a_hole_and_a_pattern_a_wildcard() {
    let parse = parse_file(
        "function f(status: Status) -> Count {\n    var count: Count = _\n    return match status {\n        _ -> g(_, count)\n    }\n}\n",
    );
    assert!(parse.errors().is_empty(), "{:#?}", parse.errors());
    let kinds: Vec<SyntaxKind> = parse
        .syntax()
        .descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                SyntaxKind::HOLE_EXPR | SyntaxKind::WILDCARD_PAT
            )
        })
        .map(|node| node.kind())
        .collect();
    assert_eq!(
        kinds,
        [
            SyntaxKind::HOLE_EXPR,
            SyntaxKind::WILDCARD_PAT,
            SyntaxKind::HOLE_EXPR
        ]
    );
}

#[test]
fn a_map_literal_holds_its_entries_and_an_empty_one_is_a_list() {
    let source = file(
        "constant charges: Charges = [\n    Region.mainland: 395,\n    Region.islands: Pence(base * 2)\n]\n\nconstant none_yet: Charges = []\n",
    );
    let values: Vec<ast::Expr> = source
        .syntax()
        .descendants()
        .filter(|node| node.parent().map(|p| p.kind()) == Some(SyntaxKind::CONSTANT_DECL))
        .filter_map(ast::Expr::cast)
        .collect();
    let [ast::Expr::MapExpr(map), ast::Expr::ListExpr(empty)] = values.as_slice() else {
        panic!("a map literal and an empty list: {values:#?}")
    };
    let entries: Vec<(String, String)> = map
        .entries()
        .map(|entry| {
            (
                entry.key().expect("a key").syntax().text().to_string(),
                entry.value().expect("a value").syntax().text().to_string(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("Region.mainland".to_string(), "395".to_string()),
            ("Region.islands".to_string(), "Pence(base * 2)".to_string())
        ]
    );
    assert_eq!(empty.exprs().count(), 0);
}

#[test]
fn a_journeys_member_names_a_route() {
    let source = file(
        "journey PlaceOrder {\n    path: /orders/{order_id}\n    load: GET /api/orders/{order_id}\n\n    stages: Order.stage {\n        placed: {\n            check: POST /api/orders\n        }\n    }\n}\n",
    );
    let Some(Decl::JourneyDecl(journey)) = source.decls().next() else {
        panic!("a journey")
    };
    assert!(journey.name().is_some());
    let routes: Vec<String> = journey
        .syntax()
        .descendants()
        .filter_map(ast::RouteRefExpr::cast)
        .map(|route| route.syntax().text().to_string())
        .collect();
    assert_eq!(routes, ["GET /api/orders/{order_id}", "POST /api/orders"]);
}

#[test]
fn journey_is_a_name_where_no_declaration_starts() {
    file("type Trip = Object {\n    journey: Text\n}\n");
}
