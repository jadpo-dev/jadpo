//! Area 22's general pages, in the checker: a `page` in a domain's `pages/`
//! folder shows a list one of the app's `GET` routes returns, or one
//! record, and leads only to pages the app has.

use jadpo_db::Layout;

use crate::support;

const FILES: [(&str, &str); 9] = [
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/cooking/types/course.jadpo",
        "/// When in a meal it is eaten.\ntype Course = Enum {\n    dinner\n    pudding\n}\n",
    ),
    (
        "domains/cooking/entities/recipe.jadpo",
        "use cooking/types { Course }\n\n/// Something to cook.\nentity Recipe {\n    id: Uuid\n    name: Text\n    course: Course\n    vegetarian: Bool\n    tags: List<Text>\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cooking/types/find_recipes.jadpo",
        "use cooking/types { Course }\n\n/// What recipes are searched by.\ntype FindRecipes = Input {\n    course: Course {\n        optional: true\n    }\n    page_size: PageSize {\n        default: 20\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/cooking/types/recipe_row.jadpo",
        "use cooking/entities { Recipe }\n\n/// A recipe in the list.\ntype RecipeRow = Output {\n    pick: [Recipe.id, Recipe.name]\n}\n",
    ),
    (
        "domains/cooking/types/recipe_view.jadpo",
        "use cooking/entities { Recipe }\n\n/// One recipe.\ntype RecipeView = Output {\n    pick: [Recipe.name, Recipe.course, Recipe.vegetarian, Recipe.tags]\n}\n",
    ),
    (
        "domains/cooking/queries/find_recipes_by.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { FindRecipes, RecipeRow }\n\n/// The recipes that fit.\nquery find_recipes_by(input: FindRecipes) -> Page<RecipeRow> {\n    from: Recipe\n    where_present: Recipe.course == input.course\n    order: [Recipe.name asc]\n    page: {\n        size: input.page_size\n        after: input.after\n    }\n}\n",
    ),
    (
        "domains/cooking/queries/recipe_by_id.jadpo",
        "use cooking/entities { Recipe, RecipeNotFound }\nuse cooking/types { RecipeView }\n\n/// One recipe.\nquery recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {\n    from: Recipe\n    where: Recipe.id == recipe_id\n    missing: RecipeNotFound\n}\n",
    ),
    (
        "domains/cooking/routes/api_recipes.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/queries { find_recipes_by, recipe_by_id }\nuse cooking/types { FindRecipes, RecipeRow, RecipeView }\n\n/// Recipes.\nroutes ApiRecipes {\n    prefix: /api/recipes\n\n    /// Those that fit.\n    GET / {\n        authentication: RouteAuthentication.none\n        input: FindRecipes\n        output: Page<RecipeRow>\n        run: find_recipes_by(input)\n    }\n\n    /// One.\n    GET /{recipe_id: Recipe.id} {\n        authentication: RouteAuthentication.none\n        output: RecipeView\n        run: recipe_by_id(recipe_id)\n    }\n}\n",
    ),
];

const LIST: &str = "domains/cooking/pages/see_recipes.jadpo";
const RECORD: &str = "domains/cooking/pages/show_recipe.jadpo";
const WORDS: &str = "domains/cooking/translations/en_gb.jadpo";

const PAGES: [(&str, &str); 3] = [
    (
        LIST,
        "/// Every recipe.\npage SeeRecipes {\n    path: /recipes\n    load: GET /api/recipes\n    find_by: [course]\n    each: {\n        goes_to: /recipes/{recipe_id}\n    }\n}\n",
    ),
    (
        RECORD,
        "/// One recipe.\npage ShowRecipe {\n    path: /recipes/{recipe_id}\n    load: GET /api/recipes/{recipe_id}\n    show: [course, vegetarian]\n    links: {\n        all: /recipes\n    }\n}\n",
    ),
    (
        WORDS,
        "translations {\n    course: {\n        dinner: \"Dinner\"\n        pudding: \"Pudding\"\n    }\n    see_recipes: \"What to cook\" {\n        fields: {\n            course: \"Course\" {\n                any: \"Any course\"\n            }\n        }\n        find: \"Find\"\n        each: \"{name}\"\n        none: \"Nothing fits.\"\n        more: \"More recipes\"\n    }\n    show_recipe: \"{name}\" {\n        show: {\n            course: \"Course\"\n            vegetarian: \"Vegetarian\"\n        }\n        links: {\n            all: \"All recipes\"\n        }\n    }\n    recipe_not_found: \"We don't have that recipe.\"\n}\n",
    ),
];

/// The project's problems, once each `(file, from, to)` is changed.
fn with(changes: &[(&str, &str, &str)]) -> Vec<String> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .chain(&PAGES)
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (path, from, to) in changes {
        let (_, text) = files
            .iter_mut()
            .find(|(held, _)| held == path)
            .expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

/// What changing one file is told, leaving out the words nobody has
/// written or needs any more.
#[track_caller]
fn one(path: &str, from: &str, to: &str, rule: &str, message: &str) {
    let found: Vec<String> = with(&[(path, from, to)])
        .into_iter()
        .filter(|problem| !problem.contains("translation."))
        .collect();
    assert_eq!(found, [format!("{path} {rule}: {message}")]);
}

#[test]
fn a_list_and_a_record_have_no_problems() {
    assert_eq!(with(&[]), Vec::<String>::new());
}

#[test]
fn a_page_leads_only_to_pages_there_are() {
    one(
        LIST,
        "goes_to: /recipes/{recipe_id}",
        "goes_to: /recipe/{recipe_id}",
        "page.link_invalid",
        "No page of the app is at `/recipe/{recipe_id}`",
    );
    one(
        LIST,
        "goes_to: /recipes/{recipe_id}",
        "goes_to: \"/recipes\"",
        "page.link_invalid",
        "`goes_to:` doesn't say which page",
    );
    one(
        RECORD,
        "all: /recipes\n",
        "all: /recipes/{recipe_id}\n",
        "page.link_invalid",
        "Nothing gives `all` its `{recipe_id}`",
    );
}

#[test]
fn a_row_fills_in_the_address_it_opens() {
    let found = with(&[(
        "domains/cooking/types/recipe_row.jadpo",
        "[Recipe.id, Recipe.name]",
        "[Recipe.name]",
    )]);
    assert_eq!(
        found,
        [format!(
            "{LIST} page.link_invalid: A row doesn't say its `{{recipe_id}}`"
        )]
    );
}

#[test]
fn each_part_suits_what_the_route_returns() {
    one(
        LIST,
        "    find_by: [course]\n",
        "    find_by: [course]\n    show: [name]\n",
        "page.part_invalid",
        "`show:` is about one record, and `GET /api/recipes` returns a list",
    );
    one(
        RECORD,
        "    show: [course, vegetarian]\n",
        "    show: [course, vegetarian]\n    each: {\n        goes_to: /recipes\n    }\n",
        "page.part_invalid",
        "`each:` is about a list's rows, and `GET /api/recipes/{recipe_id}` returns one record",
    );
}

#[test]
fn a_page_shows_only_what_it_can_write() {
    let shows = |fields: &str| {
        with(&[(RECORD, "show: [course, vegetarian]", fields)])
            .into_iter()
            .filter(|problem| problem.contains("page.part_invalid"))
            .count()
    };
    // One it hasn't, and one that is a list.
    assert_eq!(shows("show: [cours, vegetarian]"), 1);
    assert_eq!(shows("show: [course, vegetarian, tags]"), 1);
}

#[test]
fn a_page_opens_before_anyone_has_searched() {
    let found = with(&[(
        "domains/cooking/types/find_recipes.jadpo",
        "    course: Course {\n        optional: true\n    }\n",
        "    course: Course\n",
    )]);
    assert!(
        found.iter().any(|problem| problem
            .contains("page.part_invalid: The page can't open before `course` is given")),
        "{found:?}"
    );
}

#[test]
fn a_paged_list_can_be_asked_for_more() {
    let found = with(&[
        (
            "domains/cooking/types/find_recipes.jadpo",
            "    after: PageCursor {\n        optional: true\n    }\n",
            "",
        ),
        (
            "domains/cooking/queries/find_recipes_by.jadpo",
            "        after: input.after\n",
            "",
        ),
    ]);
    assert!(
        found.iter().any(|problem| problem
            .contains("journey.route_invalid: `GET /api/recipes` can't be asked for more rows")),
        "{found:?}"
    );
}

#[test]
fn two_pages_never_share_an_address() {
    let found = with(&[(
        RECORD,
        "path: /recipes/{recipe_id}",
        "path: /api/recipes/{recipe_id}",
    )]);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("journey.path_taken")),
        "{found:?}"
    );
}

#[test]
fn every_word_a_page_says_is_asked_for() {
    for (from, key) in [
        ("        none: \"Nothing fits.\"\n", "see_recipes.none"),
        ("        more: \"More recipes\"\n", "see_recipes.more"),
        ("        find: \"Find\"\n", "see_recipes.find"),
        (
            "            vegetarian: \"Vegetarian\"\n",
            "show_recipe.show.vegetarian",
        ),
        (
            "            all: \"All recipes\"\n",
            "show_recipe.links.all",
        ),
        (
            " {\n                any: \"Any course\"\n            }",
            "see_recipes.fields.course.any",
        ),
    ] {
        let found = with(&[(WORDS, from, "")]);
        assert!(
            found.iter().any(|problem| problem.contains(key)),
            "{key}: {found:?}"
        );
    }
}

#[test]
fn a_shown_enum_has_words() {
    let found = with(&[
        (LIST, "    find_by: [course]\n", ""),
        (
            WORDS,
            "    course: {\n        dinner: \"Dinner\"\n        pudding: \"Pudding\"\n    }\n",
            "",
        ),
    ]);
    assert!(
        found.iter().any(
            |problem| problem.contains("The values of `Course` have no words")
                && problem.starts_with(RECORD)
        ),
        "{found:?}"
    );
}

#[test]
fn what_is_not_built_yet_is_never_ignored() {
    one(
        LIST,
        "    find_by: [course]\n",
        "    find_by: [course]\n    only: []\n",
        "toolchain.not_built_yet",
        "`only:` in a page isn't built yet",
    );
}
