//! Area 22's general pages, in the checker: a `page` in a domain's `pages/`
//! folder shows a list one of the app's `GET` routes returns, or one
//! record, and leads only to pages the app has.

use jadpo_db::Layout;

use crate::support;

const FILES: [(&str, &str); 13] = [
    (
        "domains/cooking/types/recipes_found.jadpo",
        "/// How many recipes fit.\ntype RecipesFound = Output {\n    how_many: Int\n}\n",
    ),
    (
        "domains/cooking/queries/count_recipes.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { FindRecipes, RecipesFound }\n\n/// How many fit.\nquery count_recipes(input: FindRecipes) -> RecipesFound {\n    from: Recipe\n    where_present: Recipe.course == input.course\n    aggregate: {\n        how_many: count()\n    }\n}\n",
    ),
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
        "domains/cooking/actions/cook.jadpo",
        "/// Counts a meal.\naction cook() -> Unit {}\n",
    ),
    (
        "policy.jadpo",
        "use cooking\n\npolicy {\n    actions: {\n        cooking.cook: [Access.public]\n    }\n}\n",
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

const ACTION: &str = "domains/cooking/actions/cook.jadpo";
const ROUTES: &str = "domains/cooking/routes/api_recipes.jadpo";
pub(crate) const LIST: &str = "domains/cooking/pages/see_recipes.jadpo";
pub(crate) const RECORD: &str = "domains/cooking/pages/show_recipe.jadpo";
pub(crate) const WORDS: &str = "domains/cooking/translations/en_gb.jadpo";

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
pub(crate) fn with(changes: &[(&str, &str, &str)]) -> Vec<String> {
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
        "`RecipeView` doesn't say its `{recipe_id}`",
    );
}

#[test]
fn a_link_may_look_like_a_button() {
    let link =
        "all: {\n            goes_to: /recipes\n            button: Button.primary\n        }\n";
    let found = with(&[(RECORD, "all: /recipes\n", link)]);
    assert_eq!(found, Vec::<String>::new());
    one(
        RECORD,
        "all: /recipes\n",
        &link.replace("primary", "red"),
        "journey.button_invalid",
        "`button:` doesn't say how it looks",
    );
    one(
        RECORD,
        "all: /recipes\n",
        "all: {\n            button: Button.primary\n        }\n",
        "page.link_invalid",
        "`all:` doesn't say which page",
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
            "{LIST} page.link_invalid: `RecipeRow` doesn't say its `{{recipe_id}}`"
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
        "/// One recipe.\npage ShowRecipe {\n",
        "use cooking/types { RecipeView }\n\n/// One recipe.\npage ShowRecipe {\n    rows: RecipeView.tags\n",
        "page.part_invalid",
        "`rows:` isn't a list the page is given",
    );
    one(
        LIST,
        "    find_by: [course]\n",
        "    find_by: [course]\n    only: []\n",
        "journey.item_invalid",
        "A page doesn't take `only`",
    );
}

#[test]
fn a_rows_button_is_about_that_row() {
    let route = "\n    /// One.\n    GET /{recipe_id: Recipe.id} {\n";
    // A row with a button whose route's path names `ty` as `param`.
    let found = |param: &str, ty: &str, uses: &str| {
        let posts = format!(
            "\n    /// Says it was cooked.\n    POST /{{{param}: {ty}}}/cook {{\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: cook({param})\n    }}\n{route}"
        );
        let button = format!(
            "        goes_to: /recipes/{{recipe_id}}\n        actions: {{\n            cook: {{\n                on_press: POST /api/recipes/{{{param}}}/cook\n            }}\n        }}\n"
        );
        let action = format!("{uses}/// Counts a meal.\naction cook({param}: {ty})");
        with(&[
            (ACTION, "/// Counts a meal.\naction cook()", &action),
            (
                ROUTES,
                "use cooking/entities",
                "use cooking/actions { cook }\nuse cooking/entities",
            ),
            (ROUTES, route, &posts),
            (LIST, "        goes_to: /recipes/{recipe_id}\n", &button),
        ])
    };
    let recipe = "use cooking/entities { Recipe }\n\n";
    let words = found("recipe_id", "Recipe.id", recipe);
    assert!(
        words.len() == 1 && words[0].contains("see_recipes.each.actions.cook"),
        "{words:?}"
    );
    let named = found("name", "Recipe.name", recipe);
    assert!(
        named.len() == 1 && named[0].contains("see_recipes.each.actions.cook"),
        "{named:?}"
    );
    // A row's `id` never stands in for another record's.
    let other = found("other", "Recipe.name", recipe);
    assert_eq!(
        other,
        [format!(
            "{LIST} journey.route_invalid: `RecipeRow.id` doesn't name what `{{other}}` does"
        )]
    );
}

/// A page about one record may leave for another site by itself, and a row
/// only for an address its own route returns.
#[test]
fn a_record_may_leave_for_another_site_and_a_row_needs_a_route() {
    const SETTING: (&str, &str, &str) = (
        "app.jadpo",
        "locales {\n",
        "config {\n    shop: Url\n}\n\nlocales {\n",
    );
    let button = |ty: &str| {
        format!(
            "    actions: {{\n        buy: {{\n            leaves_for: {ty}.shop_at {{\n                only: config.shop\n            }}\n        }}\n    }}\n"
        )
    };
    let found = |changes: &[(&str, &str, &str)]| -> Vec<String> {
        let shop = [
            SETTING,
            (
                "domains/cooking/entities/recipe.jadpo",
                "    tags: List<Text>\n",
                "    tags: List<Text>\n    shop_at: Url?\n",
            ),
            (
                "domains/cooking/types/recipe_view.jadpo",
                "Recipe.tags]",
                "Recipe.tags, Recipe.shop_at]",
            ),
        ];
        with(&[&shop, changes].concat())
    };
    assert_eq!(
        found(&[
            (
                RECORD,
                "/// One recipe.\n",
                "use cooking/types { RecipeView }\n\n/// One recipe.\n",
            ),
            (
                RECORD,
                "    links: {\n",
                &(button("RecipeView") + "    links: {\n")
            ),
            (
                WORDS,
                "        links: {\n",
                "        actions: {\n            buy: \"Buy what it needs\"\n        }\n        links: {\n",
            ),
        ]),
        Vec::<String>::new()
    );
    let row = button("RecipeRow").replace("\n    ", "\n        ");
    let refused = found(&[(
        LIST,
        "        goes_to: /recipes/{recipe_id}\n",
        &format!("        goes_to: /recipes/{{recipe_id}}\n    {row}"),
    )]);
    assert!(
        refused.contains(&format!(
            "{LIST} journey.button_invalid: `buy` is on a row, and calls no route"
        )),
        "{refused:?}"
    );
}

#[test]
fn a_records_rows_are_a_list_of_its_own() {
    one(
        RECORD,
        "/// One recipe.\npage ShowRecipe {\n",
        "use cooking/types { RecipeView }\n\n/// One recipe.\npage ShowRecipe {\n    rows: RecipeView.tags\n",
        "page.part_invalid",
        "`rows:` isn't a list the page is given",
    );
    one(
        LIST,
        "    find_by: [course]\n",
        "    find_by: [course]\n    actions: {}\n",
        "page.part_invalid",
        "`actions:` is about one record, and `GET /api/recipes` returns a list",
    );
}

#[test]
fn a_button_opens_a_page_the_app_has() {
    let ends = |to: &str| {
        with(&[
            (
                ACTION,
                "/// Counts a meal.\naction cook()",
                "use cooking/entities { Recipe }\n\n/// Counts a meal.\naction cook(recipe_id: Recipe.id)",
            ),
            (
                ROUTES,
                "use cooking/entities",
                "use cooking/actions { cook }\nuse cooking/entities",
            ),
            (
                ROUTES,
                "    /// One.\n",
                "    /// Cooks it.\n    POST /{recipe_id: Recipe.id}/cook {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: cook(recipe_id)\n    }\n\n    /// One.\n",
            ),
            (
                LIST,
                "        goes_to: /recipes/{recipe_id}\n",
                &format!(
                    "        goes_to: /recipes/{{recipe_id}}\n        actions: {{\n            cook: {{\n                on_press: POST /api/recipes/{{recipe_id}}/cook\n                goes_to: {to}\n            }}\n        }}\n"
                ),
            ),
        ])
    };
    let of = |found: Vec<String>| -> Vec<String> {
        found
            .into_iter()
            .filter(|line| line.contains("page.link_invalid"))
            .collect()
    };
    assert!(of(ends("/recipes")).is_empty(), "{:?}", ends("/recipes"));
    assert_eq!(of(ends("/nowhere")).len(), 1, "{:?}", ends("/nowhere"));
    assert_eq!(
        of(ends("/recipes/{recipe_id}")),
        [format!(
            "{LIST} page.link_invalid: Nothing gives `goes_to:` its `{{recipe_id}}`"
        )]
    );
}

/// The recipes, each with a picture, shown in the list and on its own page.
/// The problems once `app.jadpo` has `site`, with `words` for it in the
/// shared English file.
fn on_every_page(site: &str, words: &str) -> Vec<String> {
    let app = FILES.iter().find(|(path, _)| *path == "app.jadpo");
    let (_, app) = app.expect("app.jadpo");
    let app = app.replacen("application {\n", &format!("application {{\n{site}"), 1);
    let words = format!("translations {{\n{words}}}\n");
    let mut files: Vec<(&str, &str)> = FILES.iter().chain(&PAGES).copied().collect();
    files.retain(|(path, _)| *path != "app.jadpo");
    files.push(("app.jadpo", &app));
    if words.contains("site") {
        files.push(("shared/translations/en_gb.jadpo", &words));
    }
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|problem| !problem.contains("`api/main.jadpo_record` is missing"));
    found
}

/// The problems of a page of words that holds `items`, none of them about
/// its own words.
fn of_words(items: &str) -> Vec<String> {
    let page = format!("/// About us.\npage About {{\n{items}}}\n");
    let mut files: Vec<(&str, &str)> = FILES.iter().chain(&PAGES).copied().collect();
    files.push(("domains/cooking/pages/about.jadpo", &page));
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|problem| !problem.contains("`api/main.jadpo_record` is missing"));
    found
}

#[test]
fn a_page_of_words_loads_nothing() {
    let path = "    path: /about\n";
    let found = of_words(&format!("{path}    sections: [story, sending]\n")).join("\n");
    for key in ["about`", "about.sections.story`", "about.sections.sending`"] {
        assert!(found.contains(key), "{key}\n{found}");
    }
    assert!(!found.contains("journey."), "{found}");
    for (items, told) in [
        (
            format!("{path}    sections: [story, story]\n"),
            "page.part_invalid: The section `story` is listed twice",
        ),
        (
            format!("{path}    sections: story\n"),
            "page.part_invalid: `sections:` doesn't list the page's sections",
        ),
        (
            "    path: /about/{topic}\n".to_string(),
            "journey.route_invalid: Nothing uses `{topic}` in the path of `About`",
        ),
        (
            format!("{path}    sections: [story]\n    layout: Layout.tabs\n"),
            "page.part_invalid: `layout:` has too little to lay out",
        ),
        (
            format!("{path}    sections: [story]\n    layout: Layout.columns\n"),
            "page.part_invalid: `layout:` has too little to lay out",
        ),
        (
            format!("{path}    sections: [story, sending]\n    layout: Layout.grid\n"),
            "page.part_invalid: `Layout.grid` is for a list, and this page has none",
        ),
        (
            format!("{path}    load: GET /api/recipes\n    layout: Layout.messages\n"),
            "page.part_invalid: `Layout.messages` can't tell who wrote each `RecipeRow`",
        ),
        (
            format!("{path}    sections: [story]\n    layout: Layout.pile\n"),
            "page.part_invalid: `layout:` doesn't say how the page is laid out",
        ),
        (
            format!("{path}    load: GET /api/recipes\n    layout: Layout.tabs\n"),
            "page.part_invalid: `Layout.tabs` is for words, and this page is a list",
        ),
        (
            format!("{path}    show: [name]\n"),
            "journey.item_invalid: `About` has no `load:`",
        ),
        (
            format!("{path}    load: GET /recipes\n    sections: [story]\n"),
            "page.part_invalid: `sections:` is for a page that loads nothing",
        ),
    ] {
        let found = of_words(&items).join("\n");
        assert!(found.contains(told), "{items}\n{found}");
    }
}

/// A page of words in a project that has the pictures `kitchen.png` and
/// `kitchen_tall.png`, 4 by 3 pixels and 3 by 4, and `notes.png`, which is
/// no picture.
fn with_pictures(items: &str) -> Vec<String> {
    let page = format!(
        "use cooking/types {{ RecipeRow }}\n\n/// The way in.\npage Home {{\n    path: /\n{items}}}\n"
    );
    let page = match items.contains("RecipeRow") {
        true => page,
        false => page.replace("use cooking/types { RecipeRow }\n\n", ""),
    };
    let mut files: Vec<(&str, &str)> = FILES.iter().chain(&PAGES).copied().collect();
    let (wide, tall) = (support::png(4, 3), support::png(3, 4));
    files.push(("domains/cooking/pages/home.jadpo", &page));
    files.push(("domains/cooking/pictures/kitchen.png", &wide));
    files.push(("domains/cooking/pictures/kitchen_tall.png", &tall));
    files.push(("domains/cooking/pictures/notes.png", "not a picture"));
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|problem| !problem.contains("`api/main.jadpo_record` is missing"));
    found
}

const FRONT: &str = "    picture: {\n        file: \"kitchen.png\"\n        phone: \"kitchen_tall.png\"\n    }\n    sections: {\n        picked: {\n            load: GET /api/recipes\n            each: {\n                goes_to: /recipes/{recipe_id}\n            }\n        }\n        story: {\n            picture: \"kitchen.png\"\n            links: {\n                all: {\n                    goes_to: /recipes\n                    button: Button.primary\n                }\n            }\n        }\n        sending: {}\n    }\n";

#[test]
fn a_front_page_has_pictures_buttons_and_records() {
    let found = with_pictures(FRONT);
    // What nothing shows is told of, and every word is asked for.
    assert!(
        found.iter().any(|problem| problem
            == "domains/cooking/pictures/notes.png layout.asset_unreferenced: `notes.png` isn't used by any declaration"),
        "{found:#?}"
    );
    let told = found.join("\n");
    for key in [
        "home`",
        "home.picture`",
        "home.sections.picked`",
        "home.sections.picked.each`",
        "home.sections.picked.none`",
        "home.sections.story.picture`",
        "home.sections.story.links.all`",
        "home.sections.sending`",
    ] {
        assert!(told.contains(key), "{key}\n{told}");
    }
    assert!(!told.contains("kitchen"), "{told}");
    for wrong in ["page.", "journey."] {
        assert!(!told.contains(wrong), "{told}");
    }
}

#[test]
fn what_a_front_page_cant_have_is_told() {
    for (from, to, told) in [
        (
            "picture: \"kitchen.png\"",
            "picture: \"kitchn.png\"",
            "page.part_invalid: `domains/cooking/pictures/` holds no `kitchn.png`",
        ),
        (
            "picture: \"kitchen.png\"",
            "picture: \"notes.png\"",
            "page.part_invalid: `notes.png` isn't a picture a browser shows",
        ),
        (
            "picture: \"kitchen.png\"",
            "picture: kitchen",
            "page.part_invalid: `picture:` doesn't name a picture",
        ),
        (
            "        file: \"kitchen.png\"\n",
            "",
            "page.part_invalid: `picture:` has no `file:`",
        ),
        (
            "goes_to: /recipes\n",
            "goes_to: /recipe\n",
            "page.link_invalid: No page of the app is at `/recipe`",
        ),
        (
            "load: GET /api/recipes\n",
            "load: GET /api/recipes/{recipe_id}\n",
            "journey.route_invalid: Nothing gives `load:` its `{recipe_id}`",
        ),
        (
            "            load: GET /api/recipes\n",
            "",
            "page.part_invalid: `each:` is about a list's rows, and the section `picked` loads none",
        ),
        (
            "load: GET /api/recipes\n",
            "load: GET /api/recipes\n            picture: \"kitchen.png\"\n",
            "page.part_invalid: The section `picked` has a list and a picture",
        ),
        (
            "load: GET /api/recipes\n",
            "load: GET /api/recipes\n            layout: Layout.grid\n",
            "page.part_invalid: `layout:` in a section is `Layout.row`",
        ),
        (
            "            picture: \"kitchen.png\"\n",
            "            picture: \"kitchen.png\"\n            layout: Layout.row\n",
            "page.part_invalid: `Layout.row` is for a list, and this section has none",
        ),
        (
            "goes_to: /recipes/{recipe_id}\n",
            "goes_to: /recipes/{recipe_id}\n                actions: {\n                    cook: {\n                        on_press: POST /api/recipes\n                    }\n                }\n",
            "A list's `each:` in a section doesn't take `actions`",
        ),
        (
            "goes_to: /recipes/{recipe_id}\n",
            "goes_to: /recipes/{recipe_id}\n                map: RecipeRow.name\n",
            "page.part_invalid: `map:` isn't a place the page is given",
        ),
    ] {
        assert_eq!(FRONT.matches(from).count(), 1, "{from}");
        let found = with_pictures(&FRONT.replace(from, to)).join("\n");
        assert!(found.contains(told), "{told}\n{found}");
    }
    let loaded = with(&[(
        RECORD,
        "    show: [course",
        "    picture: \"kitchen.png\"\n    show: [course",
    )])
    .join("\n");
    assert!(
        loaded
            .contains("page.part_invalid: `picture:` is for a list, or a page that loads nothing"),
        "{loaded}"
    );
}

#[test]
fn a_sites_icon_is_a_square_png() {
    let told = |icon: &str| {
        let mut files: Vec<(&str, &str)> = FILES.iter().chain(&PAGES).copied().collect();
        files.push(("icon.png", icon));
        let mut found = support::problems(Layout::Project, &files);
        found.retain(|problem| problem.contains("icon.png"));
        found.join("\n")
    };
    assert_eq!(told(&support::png(512, 512)), "");
    for (icon, problem) in [
        (
            support::png(512, 300),
            "`icon.png` is 512 by 300 pixels, not square",
        ),
        (
            support::png(32, 32),
            "`icon.png` is 32 pixels wide, and it must be",
        ),
        (
            support::png(2048, 2048),
            "`icon.png` is 2048 pixels wide, and it must be",
        ),
        (
            support::png(512, 512) + &"x".repeat(200_000),
            "`icon.png` is 200 KB, and an icon is at most",
        ),
        ("not a picture".to_string(), "`icon.png` isn't a PNG"),
    ] {
        let found = told(&icon);
        assert!(
            found.contains(&format!("page.part_invalid: {problem}")),
            "{found}"
        );
    }
}

#[test]
fn an_app_says_its_address_once() {
    let words = "    site: \"The Recipe Box\"\n";
    let said = |origin: &str, config: &str, signs_in: bool| {
        let site = format!("    site: {{\n        origin: {origin}\n    }}\n");
        let app = FILES.iter().find(|(path, _)| *path == "app.jadpo");
        let (_, app) = app.expect("app.jadpo");
        let app = app.replacen("application {\n", &format!("application {{\n{site}"), 1);
        let words = format!("translations {{\n{words}}}\n");
        let config = format!("config {{\n    {config}\n}}\n");
        let mut files: Vec<(&str, &str)> = FILES.iter().chain(&PAGES).copied().collect();
        files.retain(|(path, _)| *path != "app.jadpo");
        files.push(("app.jadpo", &app));
        files.push(("config.jadpo", &config));
        files.push(("shared/translations/en_gb.jadpo", &words));
        if signs_in {
            files.push((
                "authentication.jadpo",
                "authentication {\n    browser_session: {\n        cookie: \"box\"\n        origin: config.home\n    }\n}\n",
            ));
        }
        let mut found = support::problems(Layout::Project, &files);
        found.retain(|problem| problem.contains("page.") || problem.contains("configuration."));
        found
    };
    assert_eq!(
        said("config.home", "home: Url", false),
        Vec::<String>::new()
    );
    for (origin, config, signs_in, told) in [
        (
            "\"https://box.example\"",
            "home: Url",
            false,
            "The app's address is written in the source",
        ),
        (
            "home",
            "home: Url",
            false,
            "`origin:` doesn't read a setting",
        ),
        (
            "config.home",
            "home: Text",
            false,
            "`origin:` reads `home`, which isn't a `Url`",
        ),
        (
            "config.home",
            "home: Url",
            true,
            "The app's address is said twice",
        ),
    ] {
        assert_eq!(
            said(origin, config, signs_in),
            [format!("app.jadpo page.origin_invalid: {told}")]
        );
    }
}

#[test]
fn every_page_has_the_same_links() {
    let site = "    site: {\n        header: {\n            all: /recipes\n        }\n        footer: {\n            all: /recipes\n        }\n    }\n";
    let words = "    site: \"The Recipe Box\" {\n        header: {\n            all: \"Recipes\"\n        }\n        footer: {\n            all: \"All of them\"\n        }\n    }\n";
    assert_eq!(on_every_page(site, words), Vec::<String>::new());
    let unsaid = on_every_page(site, "").join("\n");
    assert!(unsaid.contains("no language file for `site`"), "{unsaid}");
    let half = on_every_page(site, "    site: \"The Recipe Box\"\n").join("\n");
    for word in ["header", "footer"] {
        assert!(half.contains(&format!("site.{word}.all`")), "{half}");
    }
    let lost = on_every_page(&site.replacen("/recipes", "/recipe", 1), words);
    assert_eq!(
        lost,
        ["app.jadpo page.link_invalid: No page of the app is at `/recipe`"]
    );
    let pushy = site.replacen(
        "all: /recipes",
        "all: {\n                goes_to: /recipes\n                button: Button.primary\n            }",
        1,
    );
    assert_eq!(
        on_every_page(&pushy, words),
        ["app.jadpo page.link_invalid: `all` can't look like a button here"]
    );
}

const PICTURED: [(&str, &str, &str); 7] = [
    (
        "app.jadpo",
        "    apis: {",
        "    connections: {\n        pictures: {\n            driver: Driver.disk\n            path: \"/var/lib/recipes\"\n        }\n    }\n    apis: {",
    ),
    (
        "domains/cooking/entities/recipe.jadpo",
        "    name: Text\n",
        "    name: Text\n    picture: File? {\n        store: pictures\n        max_size: 5mb\n    }\n",
    ),
    (
        "domains/cooking/types/recipe_row.jadpo",
        "Recipe.name]",
        "Recipe.name, Recipe.picture]",
    ),
    (
        "domains/cooking/types/recipe_view.jadpo",
        "[Recipe.name,",
        "[Recipe.name, Recipe.picture,",
    ),
    (
        LIST,
        "        goes_to: /recipes/{recipe_id}\n",
        "        goes_to: /recipes/{recipe_id}\n        photo: RecipeRow.picture\n",
    ),
    (LIST, "/// ", "use cooking/types { RecipeRow }\n\n/// "),
    (
        RECORD,
        "/// One recipe.\npage ShowRecipe {\n",
        "use cooking/types { RecipeView }\n\n/// One recipe.\npage ShowRecipe {\n    photo: RecipeView.picture\n",
    ),
];

#[test]
fn a_photo_is_a_file_its_route_returns_and_is_put_into_words() {
    let told = |more: &[(&str, &str, &str)]| {
        let mut all = PICTURED.to_vec();
        all.extend_from_slice(more);
        with(&all)
    };
    // What each shows has to be said.
    let found = told(&[]);
    assert_eq!(found.len(), 2, "{found:#?}");
    for key in ["see_recipes.each.photo", "show_recipe.photo"] {
        assert!(
            found
                .iter()
                .any(|told| told.contains(&format!("translation.wording_missing: `{key}` has no"))),
            "{key}: {found:#?}"
        );
    }
    for (path, from, to) in [
        (LIST, "photo: RecipeRow.picture", "photo: RecipeRow.name"),
        (RECORD, "photo: RecipeView.picture", "photo: picture"),
    ] {
        let found = told(&[(path, from, to)]);
        assert!(
            found.contains(&format!(
                "{path} page.part_invalid: `photo:` isn't a file the page is given"
            )),
            "{found:#?}"
        );
    }
    let found = told(&[(
        LIST,
        "    each: {",
        "    photo: RecipeRow.picture\n    each: {",
    )]);
    assert!(
        found.iter().any(|told| told
            .contains("`photo:` is about one record, and `GET /api/recipes` returns a list")),
        "{found:#?}"
    );
}

#[test]
fn a_map_shows_a_place_its_route_returns() {
    let place = "`map:` isn't a place the page is given";
    let mut all = PICTURED.to_vec();
    let photo = "photo: RecipeView.picture";
    all.push((RECORD, photo, "map: RecipeView.name"));
    let found = with(&all);
    assert!(
        found.contains(&format!("{RECORD} page.part_invalid: {place}")),
        "{found:#?}"
    );
    for (to, message) in [
        ("    each: {\n        map: RecipeRow.name\n", place),
        (
            "    map: RecipeRow.name\n    each: {\n",
            "`map:` is about one record, and `GET /api/recipes` returns a list",
        ),
    ] {
        let found = with(&[(LIST, "    each: {\n", to)]);
        assert!(
            found.contains(&format!("{LIST} page.part_invalid: {message}")),
            "{found:#?}"
        );
    }
}

#[test]
fn a_price_is_money_and_more_photos_are_a_list_its_route_returns() {
    let told = |from: &str, to: &str| {
        let mut all = PICTURED.to_vec();
        all.push((RECORD, from, to));
        with(&all)
    };
    let photo = "photo: RecipeView.picture";
    for (to, message) in [
        (
            "price: RecipeView.name",
            "`price:` isn't money the page is given",
        ),
        (
            "photo: RecipeView.picture { more: RecipeView.name }",
            "`more:` isn't a list the page is given",
        ),
    ] {
        let found = told(photo, to);
        assert!(
            found.contains(&format!("{RECORD} page.part_invalid: {message}")),
            "{found:#?}"
        );
    }
    let mut all = PICTURED.to_vec();
    all.push((
        LIST,
        "    each: {",
        "    price: RecipeRow.name\n    each: {",
    ));
    let found = with(&all);
    assert!(
        found.iter().any(|told| told
            .contains("`price:` is about one record, and `GET /api/recipes` returns a list")),
        "{found:#?}"
    );
}

#[test]
fn a_wording_writes_an_enum_as_the_language_files_call_it() {
    let written = (
        WORDS,
        "show_recipe: \"{name}\"",
        "show_recipe: \"{name}, {course}\"",
    );
    assert_eq!(with(&[written]), Vec::<String>::new());
    let unworded = (
        WORDS,
        "    course: {\n        dinner: \"Dinner\"\n        pudding: \"Pudding\"\n    }\n",
        "",
    );
    let found = with(&[written, unworded]);
    let told = format!("{WORDS} journey.form_invalid: The values of `Course` have no words");
    assert_eq!(
        found.iter().filter(|held| **held == told).count(),
        1,
        "{found:#?}"
    );
}

/// The field is there, so saying there is no such field would send whoever
/// reads it looking for a misspelling.
#[test]
fn a_wording_says_which_fields_it_cannot_write() {
    let found = with(&[(
        WORDS,
        "show_recipe: \"{name}\"",
        "show_recipe: \"{name}, {tags}\"",
    )]);
    assert_eq!(
        found,
        [format!(
            "{WORDS} translation.placeholder_unknown: A page's words can't write `{{tags}}`"
        )]
    );
}

const FIND: &str = "domains/cooking/types/find_recipes.jadpo";
const FOUND: &str = "domains/cooking/queries/find_recipes_by.jadpo";

/// The list searched by any of several courses.
const SEVERAL: [(&str, &str, &str); 5] = [
    (FIND, "    course: Course {", "    courses: List<Course> {"),
    (
        FOUND,
        "Recipe.course == input.course",
        "Recipe.course in input.courses",
    ),
    (
        "domains/cooking/queries/count_recipes.jadpo",
        "Recipe.course == input.course",
        "Recipe.course in input.courses",
    ),
    (LIST, "find_by: [course]", "find_by: [courses]"),
    (
        WORDS,
        "            course: \"Course\" {\n                any: \"Any course\"\n            }\n",
        "            courses: \"Courses\"\n",
    ),
];

/// Ticking none is leaving it open, so nothing is worded for that.
#[test]
fn a_list_is_searched_by_several_values() {
    assert_eq!(with(&SEVERAL), Vec::<String>::new());
    let mut worded = SEVERAL;
    worded[4].2 =
        "            courses: \"Courses\" {\n                any: \"Any\"\n            }\n";
    let found = with(&worded);
    assert!(
        matches!(found.as_slice(), [one] if one.contains("see_recipes.fields.courses.any")),
        "{found:?}"
    );
}

/// The list's route returning all of them at once.
const WHOLE: [(&str, &str, &str); 5] = [
    (
        FIND,
        "    page_size: PageSize {\n        default: 20\n    }\n    after: PageCursor {\n        optional: true\n    }\n",
        "",
    ),
    (FOUND, "-> Page<RecipeRow>", "-> List<RecipeRow>"),
    (
        FOUND,
        "    page: {\n        size: input.page_size\n        after: input.after\n    }\n",
        "    limit: 100\n",
    ),
    (ROUTES, "output: Page<RecipeRow>", "output: List<RecipeRow>"),
    (WORDS, "        more: \"More recipes\"\n", ""),
];

const SORT: &str = "    find_by: [course]\n    sort: {\n        name: [RecipeRow.name asc]\n        last: [RecipeRow.name desc]\n    }\n";
const USES: (&str, &str, &str) = (
    LIST,
    "/// Every recipe.\n",
    "use cooking/types { RecipeRow }\n\n/// Every recipe.\n",
);

#[test]
fn a_list_can_be_put_in_an_order() {
    let sorted = |sort: &str, more: &[(&str, &str, &str)]| {
        with(&[&[USES, (LIST, "    find_by: [course]\n", sort)], more].concat())
    };
    let worded = (
        WORDS,
        "        none: \"Nothing fits.\"\n",
        "        sort: \"Sort by\" {\n            name: \"Name\"\n            last: \"Name, backwards\"\n        }\n        none: \"Nothing fits.\"\n",
    );
    let whole = [&WHOLE[..], &[worded]].concat();
    assert_eq!(sorted(SORT, &whole), Vec::<String>::new());
    // It can't say what comes first of rows it hasn't been given.
    assert_eq!(
        sorted(SORT, &[worded]),
        [format!(
            "{LIST} page.part_invalid: `sort:` needs every row, and `GET /api/recipes` returns a page of them"
        )]
    );
    let other = SORT.replace("RecipeRow.name desc", "RecipeRow.minutes desc");
    assert_eq!(
        sorted(&other, &whole),
        [format!(
            "{LIST} page.part_invalid: `last` isn't an order rows can be put in"
        )]
    );
    one(
        RECORD,
        "    show: [course, vegetarian]\n",
        "    show: [course, vegetarian]\n    sort: {}\n",
        "page.part_invalid",
        "`sort:` is about a list, and `GET /api/recipes/{recipe_id}` returns one record",
    );
}

/// A search has no record to start from.
#[test]
fn only_a_buttons_question_starts_as_something() {
    one(
        LIST,
        "    find_by: [course]\n",
        "    find_by: {\n        course: {\n            starts_as: name\n        }\n    }\n",
        "journey.form_invalid",
        "`course` has nothing to start as",
    );
}

/// How many there are, searched as the page is.
#[test]
fn a_list_says_how_many_there_are() {
    let counted = |found: &str, more: &[(&str, &str, &str)]| {
        let asked = format!("    find_by: [course]\n    found: {found}\n");
        let route = (
            ROUTES,
            "    /// One.\n",
            "    /// How many fit.\n    GET /count {\n        authentication: RouteAuthentication.none\n        input: FindRecipes\n        output: RecipesFound\n        run: count_recipes(input)\n    }\n\n    /// One.\n",
        );
        let uses = (
            ROUTES,
            "use cooking/queries { find_recipes_by, recipe_by_id }\nuse cooking/types { FindRecipes, RecipeRow, RecipeView }\n",
            "use cooking/queries { count_recipes, find_recipes_by, recipe_by_id }\nuse cooking/types { FindRecipes, RecipeRow, RecipeView, RecipesFound }\n",
        );
        let whole = [route, uses];
        with(
            &[
                &whole[..],
                &[(LIST, "    find_by: [course]\n", &*asked)],
                more,
            ]
            .concat(),
        )
    };
    let words = (
        WORDS,
        "        each: \"{name}\"\n",
        "        found: \"Recipes: {how_many}\"\n        each: \"{name}\"\n",
    );
    assert_eq!(
        counted("GET /api/recipes/count", &[words]),
        Vec::<String>::new()
    );
    let wrong = |found: &str, message: &str| {
        let problems = counted(found, &[words]);
        let wanted = format!("{LIST} {message}");
        assert!(problems.contains(&wanted), "{problems:#?}");
    };
    wrong(
        "GET /api/recipes",
        "journey.route_invalid: `GET /api/recipes` doesn't return one record",
    );
    wrong(
        "GET /api/recipes/{recipe_id}",
        "journey.route_invalid: Nothing gives `found:` its `{recipe_id}`",
    );
    one(
        RECORD,
        "    show: [course, vegetarian]\n",
        "    show: [course, vegetarian]\n    found: GET /api/recipes\n",
        "page.part_invalid",
        "`found:` is about a list, and `GET /api/recipes/{recipe_id}` returns one record",
    );
}
