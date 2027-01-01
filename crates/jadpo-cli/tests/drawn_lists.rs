//! General pages (area 22, "General pages"; chunk PG7), as a server draws
//! them from live PostgreSQL: a list that is searched and walked a page at a
//! time by its address alone, each row opening a record's own page, with
//! what it shows, a button that goes nowhere through stages, and a way back.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips it.

use std::path::Path;

use crate::drawn_people::Send;
use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "domains/cooking/types/recipes_found.jadpo",
        "/// How many recipes fit.\ntype RecipesFound = Output {\n    how_many: Int\n}\n",
    ),
    (
        "domains/cooking/queries/count_recipes.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { FindRecipes, RecipesFound }\n\n/// How many fit.\nquery count_recipes(input: FindRecipes) -> RecipesFound {\n    from: Recipe\n    where_present: Recipe.course == input.course\n    where_present: Recipe.vegetarian == input.vegetarian\n    where_present: Recipe.minutes <= input.most_minutes\n    aggregate: {\n        how_many: count()\n    }\n}\n",
    ),
    (
        "domains/cooking/types/course.jadpo",
        "/// When in a meal it is eaten.\ntype Course = Enum {\n    starter\n    dinner\n    pudding\n}\n",
    ),
    (
        "domains/cooking/entities/recipe.jadpo",
        "use cooking/entities { Shelf }\nuse cooking/types { Course }\n\n/// Something to cook.\nentity Recipe {\n    id: Uuid\n    name: Text\n    course: Course\n    minutes: Int\n    vegetarian: Bool\n    source: Text?\n    times_cooked: Int\n    shelf_id: Shelf.id? {\n        on_delete: OnDelete.cleared\n    }\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cooking/types/find_recipes.jadpo",
        "use cooking/types { Course }\n\n/// What recipes are searched by.\ntype FindRecipes = Input {\n    course: Course {\n        optional: true\n    }\n    vegetarian: Bool {\n        optional: true\n    }\n    most_minutes: Int {\n        optional: true\n        min: 1\n    }\n    page_size: PageSize {\n        default: 2\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/cooking/types/recipe_row.jadpo",
        "use cooking/entities { Recipe }\n\n/// A recipe in the list.\ntype RecipeRow = Output {\n    pick: [Recipe.id, Recipe.name, Recipe.minutes, Recipe.course]\n}\n",
    ),
    (
        "domains/cooking/types/recipe_view.jadpo",
        "use cooking/entities { Recipe }\n\n/// One recipe.\ntype RecipeView = Output {\n    pick: [\n        Recipe.id,\n        Recipe.name,\n        Recipe.course,\n        Recipe.minutes,\n        Recipe.vegetarian,\n        Recipe.source,\n        Recipe.times_cooked,\n    ]\n}\n",
    ),
    (
        "domains/cooking/queries/find_recipes_by.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { FindRecipes, RecipeRow }\n\n/// The recipes that fit, by name.\nquery find_recipes_by(input: FindRecipes) -> Page<RecipeRow> {\n    from: Recipe\n    where_present: Recipe.course == input.course\n    where_present: Recipe.vegetarian == input.vegetarian\n    where_present: Recipe.minutes <= input.most_minutes\n    order: [Recipe.name asc]\n    page: {\n        size: input.page_size\n        after: input.after\n    }\n}\n",
    ),
    (
        "domains/cooking/queries/recipe_by_id.jadpo",
        "use cooking/entities { Recipe, RecipeNotFound }\nuse cooking/types { RecipeView }\n\n/// One recipe.\nquery recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {\n    from: Recipe\n    where: Recipe.id == recipe_id\n    missing: RecipeNotFound\n}\n",
    ),
    (
        "domains/cooking/actions/cook.jadpo",
        "use cooking/entities { Recipe, RecipeNotFound }\n\n/// Counts one more time it was cooked.\naction cook(recipe_id: Recipe.id) fails RecipeNotFound -> Unit {\n    attempt Recipe.update(recipe_id) {\n        set: {\n            times_cooked: Recipe.times_cooked + 1\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/routes/api_recipes.jadpo",
        "use cooking/actions { cook }\nuse cooking/entities { Recipe }\nuse cooking/queries { count_recipes, find_recipes_by, recipe_by_id }\nuse cooking/types { FindRecipes, RecipeRow, RecipeView, RecipesFound }\n\n/// Recipes.\nroutes ApiRecipes {\n    prefix: /api/recipes\n\n    /// Those that fit.\n    GET / {\n        authentication: RouteAuthentication.none\n        input: FindRecipes\n        output: Page<RecipeRow>\n        run: find_recipes_by(input)\n    }\n\n    /// How many fit.\n    GET /count {\n        authentication: RouteAuthentication.none\n        input: FindRecipes\n        output: RecipesFound\n        run: count_recipes(input)\n    }\n\n    /// One.\n    GET /{recipe_id: Recipe.id} {\n        authentication: RouteAuthentication.none\n        output: RecipeView\n        run: recipe_by_id(recipe_id)\n    }\n\n    /// Says it was cooked.\n    POST /{recipe_id: Recipe.id}/cook {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: cook(recipe_id)\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/see_recipes.jadpo",
        "/// Every recipe, narrowed down by what there is time for.\npage SeeRecipes {\n    path: /\n    load: GET /api/recipes\n    find_by: [course, vegetarian, most_minutes]\n    found: GET /api/recipes/count\n    each: {\n        goes_to: /recipes/{recipe_id}\n        actions: {\n            cook: {\n                on_press: POST /api/recipes/{recipe_id}/cook\n                button: Button.secondary\n                keep_offline: true\n            }\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/show_recipe.jadpo",
        "/// One recipe.\npage ShowRecipe {\n    path: /recipes/{recipe_id}\n    load: GET /api/recipes/{recipe_id}\n    show: [course, minutes, vegetarian, source, times_cooked]\n    actions: {\n        cook: {\n            on_press: POST /api/recipes/{recipe_id}/cook\n            show_at_once: { vegetarian: false }\n        }\n    }\n    links: {\n        all: /\n    }\n}\n",
    ),
    (
        "domains/cooking/translations/en_gb.jadpo",
        "translations {\n    course: {\n        starter: \"Starter\"\n        dinner: \"Dinner\"\n        pudding: \"Pudding\"\n    }\n    see_recipes: \"What to cook\" {\n        say: \"Everything we've made and liked.\"\n        fields: {\n            course: \"Course\" {\n                any: \"Any course\"\n            }\n            vegetarian: \"Vegetarian\" {\n                any: \"Any\"\n            }\n            most_minutes: \"Minutes at most\"\n        }\n        find: \"Find\"\n        found: \"Recipes: {how_many}\"\n        each: \"{name}\" {\n            say: \"{minutes} minutes\"\n            actions: {\n                cook: \"I cooked {name}\"\n            }\n        }\n        none: \"Nothing fits. Try allowing more time.\"\n        more: \"More recipes\"\n    }\n    see_picks: \"Pick a few\" {\n        fields: {\n            courses: \"Courses\"\n            shelf_ids: \"Kept on\" {\n                none: \"There are no shelves.\"\n            }\n        }\n        find: \"Find\"\n        sort: \"Sort by\" {\n            name: \"Name\"\n            slowest: \"Slowest first\"\n        }\n        each: \"{name}\" {\n            actions: {\n                time: \"Change {name}\" {\n                    fields: {\n                        minutes: \"Minutes it takes\"\n                        course: \"Course\"\n                    }\n                }\n                cook: \"Cook {name}\"\n                use_up: \"Use up {name}\" {\n                    dialog: \"Use it all up?\"\n                }\n            }\n        }\n        none: \"Nothing fits.\"\n    }\n    see_tiles: \"On tiles\" {\n        each: \"{name}\" {\n            show: {\n                minutes: \"Minutes\"\n            }\n            actions: {\n                cook: \"Cook {name}\"\n            }\n        }\n        none: \"No tiles.\"\n    }\n    work_tiles: \"The worktop\" {\n        card: \"{name}\" {\n            say: \"To cook\"\n        }\n        show: {\n            minutes: \"Minutes\"\n        }\n        actions: {\n            cook: \"Cook {name}\"\n        }\n        none: \"No tiles.\"\n    }\n    recipe_tile_card: {\n        quick: \"Quick\"\n    }\n    see_cards: \"On cards\" {\n        fields: {\n            courses: \"Courses\"\n        }\n        find: \"Find\"\n        sort: \"Sort by\" {\n            name: \"Name\"\n            slowest: \"Slowest first\"\n        }\n        none: \"No card fits.\"\n    }\n    ask_first: \"{name}\" {\n        show: {\n            minutes: \"Minutes\" {\n                hint: \"Not counting <washing up>.\"\n            }\n            name: \"Called\"\n            source: \"From\"\n        }\n        actions: {\n            cook: \"Use it up\" {\n                dialog: \"Use up {name}?\" {\n                    say: \"It can't be undone.\\nNobody else can cook it.\"\n                }\n            }\n            time: \"Change it\" {\n                dialog: \"Change {name}\"\n                fields: {\n                    minutes: \"Minutes it takes\"\n                    course: \"Course\"\n                }\n            }\n        }\n    }\n    show_recipe: \"{name}\" {\n        show: {\n            course: \"Course\"\n            minutes: \"Minutes\"\n            vegetarian: \"Vegetarian\"\n            source: \"From\"\n            times_cooked: \"Times cooked\"\n        }\n        actions: {\n            cook: \"I cooked this\"\n        }\n        links: {\n            all: \"All recipes\"\n        }\n    }\n    recipe_not_found: \"We don't have that recipe.\"\n}\n",
    ),
    (
        "domains/cooking/entities/shelf.jadpo",
        "/// Where its card is kept.\nentity Shelf {\n    id: Uuid\n    label: Text\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cooking/types/pick_recipes.jadpo",
        "use cooking/entities { Shelf }\nuse cooking/types { Course }\n\n/// What recipes are picked by, several of each.\ntype PickRecipes = Input {\n    courses: List<Course> {\n        optional: true\n    }\n    shelf_ids: List<Shelf.id> {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/cooking/types/shelf_view.jadpo",
        "use cooking/entities { Shelf }\n\n/// A shelf to pick.\ntype ShelfView = Output {\n    pick: [Shelf.id, Shelf.label]\n}\n",
    ),
    (
        "domains/cooking/queries/shelves.jadpo",
        "use cooking/entities { Shelf }\nuse cooking/types { ShelfView }\n\n/// Every shelf.\nquery shelves() -> List<ShelfView> {\n    from: Shelf\n    order: [Shelf.label asc]\n    limit: 20\n}\n",
    ),
    (
        "domains/cooking/queries/picked_recipes.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { PickRecipes, RecipeRow }\n\n/// The recipes that fit any of what was ticked, by name.\nquery picked_recipes(input: PickRecipes) -> List<RecipeRow> {\n    from: Recipe\n    where_present: Recipe.course in input.courses\n    where_present: Recipe.shelf_id in input.shelf_ids\n    order: [Recipe.name asc]\n    limit: 100\n}\n",
    ),
    (
        "domains/cooking/routes/api_picks.jadpo",
        "use cooking/actions { time_recipe }\nuse cooking/entities { Recipe }\nuse cooking/queries { picked_recipes, shelves }\nuse cooking/types { PickRecipes, RecipeRow, ShelfView, RecipeTime }\n\n/// Recipes, by several things at once.\nroutes ApiPicks {\n    prefix: /api/picks\n\n    /// Those that fit.\n    GET / {\n        authentication: RouteAuthentication.none\n        input: PickRecipes\n        output: List<RecipeRow>\n        run: picked_recipes(input)\n    }\n\n    /// What they are kept on.\n    GET /shelves {\n        authentication: RouteAuthentication.none\n        output: List<ShelfView>\n        run: shelves()\n    }\n\n    /// Says how long one really takes, and when it is eaten.\n    POST /{recipe_id: Recipe.id}/time {\n        authentication: RouteAuthentication.none\n        input: RecipeTime\n        status: SuccessStatus.no_content\n        run: time_recipe(recipe_id, input)\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/ask_first.jadpo",
        "/// One recipe, whose buttons ask before they do anything.\npage AskFirst {\n    path: /careful/{recipe_id}\n    load: GET /api/recipes/{recipe_id}\n    show: [minutes, name, source]\n    layout: Layout.tabs\n    actions: {\n        cook: {\n            on_press: POST /api/recipes/{recipe_id}/cook\n            button: Button.destructive\n            dialog: Dialog.center\n        }\n        time: {\n            on_press: POST /api/picks/{recipe_id}/time\n            button: Button.secondary\n            dialog: Dialog.side\n            fields: [minutes, course]\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/see_picks.jadpo",
        "use cooking/types { RecipeRow, ShelfView }\n\n/// Every recipe, by any of several courses and shelves.\npage SeePicks {\n    path: /picks\n    load: GET /api/picks\n    find_by: {\n        courses: {}\n        shelf_ids: {\n            from: GET /api/picks/shelves\n            name: ShelfView.label\n        }\n    }\n    sort: {\n        name: [RecipeRow.name asc]\n        slowest: [RecipeRow.minutes desc]\n    }\n    each: {\n        goes_to: /recipes/{recipe_id}\n        actions: {\n            time: {\n                on_press: POST /api/picks/{recipe_id}/time\n                fields: {\n                    minutes: {\n                        starts_as: RecipeRow.minutes\n                    }\n                    course: {\n                        starts_as: RecipeRow.course\n                    }\n                }\n            }\n            cook: {\n                on_press: POST /api/recipes/{recipe_id}/cook\n            }\n            use_up: {\n                on_press: POST /api/recipes/{recipe_id}/cook\n                button: Button.destructive\n                dialog: Dialog.center\n            }\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/types/recipe_tile.jadpo",
        "use cooking/entities { Recipe }\n\n/// A recipe on a tile the app draws.\ntype RecipeTile = Output {\n    pick: [Recipe.id, Recipe.name, Recipe.minutes]\n}\n",
    ),
    (
        "domains/cooking/queries/tiled_recipes.jadpo",
        "use cooking/entities { Recipe }\nuse cooking/types { RecipeTile }\n\n/// The recipes, by name.\nquery tiled_recipes() -> List<RecipeTile> {\n    from: Recipe\n    order: [Recipe.name asc]\n    limit: 100\n}\n",
    ),
    (
        "domains/cooking/routes/api_tiles.jadpo",
        "use cooking/queries { tiled_recipes }\nuse cooking/types { RecipeTile }\n\n/// Recipes on tiles.\nroutes ApiTiles {\n    prefix: /api/tiles\n\n    /// All of them.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<RecipeTile>\n        run: tiled_recipes()\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/see_tiles.jadpo",
        "/// Every recipe, on tiles the app draws itself.\npage SeeTiles {\n    path: /tiles\n    load: GET /api/tiles\n    layout: Layout.grid\n    each: {\n        goes_to: /recipes/{recipe_id}\n        show: [minutes]\n        actions: {\n            cook: {\n                on_press: POST /api/recipes/{recipe_id}/cook\n            }\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/work_tiles.jadpo",
        "/// The same tiles, to work from.\nboard WorkTiles {\n    path: /worktop\n    load: GET /api/tiles\n    show: [minutes]\n    actions: {\n        cook: {\n            on_press: POST /api/recipes/{recipe_id}/cook\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/components/recipe_tile_card.jadpo",
        "use cooking/types { RecipeTile }\n\n/// A recipe's tile.\ncomponent RecipeTileCard {\n    replaces: Part.card\n    takes: RecipeTile\n}\n",
    ),
    (
        "domains/cooking/components/recipe_tile_card.html",
        "{{ if (data.minutes < 40) }}\n<b class=\"quick\">{{ words.quick }}</b>\n{{ /if }}\n<div class=\"actions\">{{ jadpo.buttons }}</div>\n<h2 title=\"{{ data.name }}\">{{ jadpo.name }}</h2>\n{{ jadpo.say }}\n",
    ),
    (
        "domains/cooking/pages/see_cards.jadpo",
        "use cooking/components { Cards }\nuse cooking/types { RecipeRow }\n\n/// The same, as cards.\npage SeeCards {\n    path: /cards\n    load: GET /api/picks\n    find_by: [courses]\n    sort: {\n        name: [RecipeRow.name asc]\n        slowest: [RecipeRow.minutes desc]\n    }\n    component: Cards\n}\n",
    ),
    (
        "domains/cooking/components/cards.jadpo",
        "use cooking/types { RecipeRow }\n\n/// A recipe on each card.\ncomponent Cards {\n    takes: [RecipeRow]\n}\n",
    ),
    (
        "domains/cooking/components/cards.js",
        "function start(el) {\n  el.querySelector('.cards').dataset.ready = 'yes';\n}\n",
    ),
    (
        "domains/cooking/components/cards.html",
        "<ul class=\"cards\">\n  {{ for recipe in data }}\n  <li>{{ recipe.name }}</li>\n  {{ /for }}\n</ul>\n",
    ),
    (
        "domains/cooking/types/recipe_time.jadpo",
        "use cooking/types { Course }\n\n/// How long a recipe takes, and when it is eaten.\ntype RecipeTime = Input {\n    minutes: Int {\n        min: 1\n    }\n    course: Course\n}\n",
    ),
    (
        "domains/cooking/actions/time_recipe.jadpo",
        "use cooking/entities { Recipe, RecipeNotFound }\nuse cooking/types { RecipeTime }\n\n/// Changes how long a recipe takes, and when it is eaten.\naction time_recipe(recipe_id: Recipe.id, input: RecipeTime) fails RecipeNotFound -> Unit {\n    attempt Recipe.update(recipe_id) {\n        set: {\n            minutes: input.minutes\n            course: input.course\n        }\n    }\n}\n",
    ),
];

/// The recipes, as `jadpo dev` serves them, or built for `target`.
pub(crate) fn files(target: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    let (limits, counted) = match target {
        Some("wasm") => (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        ),
        _ => ("", ""),
    };
    let deployed = target.map_or_else(String::new, |target| {
        files.push((
            "config.jadpo",
            "config {\n    database_url: PostgresUrl\n}\n".to_string(),
        ));
        format!(
            "    connections: {{\n{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n    }}\n{counted}    deployables: {{\n        recipes: {{\n            serves: [main]\n            target: Target.{target}\n        }}\n    }}\n"
        )
    });
    files.push((
        "app.jadpo",
        format!(
            "application {{\n    display_name: \"Supper\"\n{deployed}    apis: {{\n        main: {{\n            prefix: /api\n        }}\n    }}\n}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
        ),
    ));
    files
}

const FREEZER: &str = "00000000-0000-4000-8000-0000000000b1";
const PANTRY: &str = "00000000-0000-4000-8000-0000000000b2";
const SOUP: &str = "00000000-0000-4000-8000-0000000000a1";

/// Each row's address and name, in order.
fn rows(html: &str) -> Vec<(&str, &str)> {
    html.split_once("<ul class=\"rows\">")
        .and_then(|(_, rest)| rest.split_once("</ul>"))
        .map_or("", |(rows, _)| rows)
        .split("<li><a href=\"")
        .skip(1)
        .filter_map(|row| {
            let (to, rest) = row.split_once('>')?;
            Some((to.split('"').next()?, rest.split_once("</a>")?.0))
        })
        .collect()
}

/// Cards the app draws itself, with Jadpo's own name and buttons where its
/// template puts them, whatever a record holds.
fn tiles_are_the_app_s(send: Send<'_>, sql: &dyn Fn(&str)) {
    let opened = |path: &str| send("GET", path, &[], "");
    // Text that looks like the place of a piece is only text.
    sql("UPDATE recipe SET name = U&'Curry \\E0000\\E001' WHERE name = 'Curry';");
    let (status, html) = opened("/tiles");
    assert_eq!(status, 200, "{html}");
    let tiles: Vec<&str> = html
        .split("<li class=\"component-recipe-tile-card\">")
        .skip(1)
        .collect();
    assert_eq!(tiles.len(), 5, "{html}");
    for tile in &tiles {
        assert_eq!(tile.matches("<form").count(), 1, "{tile}");
        assert_eq!(
            tile.matches("<a data-opens href=\"/recipes/").count(),
            1,
            "{tile}"
        );
        let (buttons, name) = tile.split_once("<h2").expect("its heading");
        assert!(buttons.contains("<div class=\"actions\"><"), "{tile}");
        assert!(name.contains("<a data-opens href=\"/recipes/"), "{tile}");
        assert!(!tile.contains("<dt>Minutes</dt>"), "{tile}");
    }
    let quick = tiles.iter().filter(|tile| tile.contains(">Quick</b>"));
    let quick: Vec<_> = quick.collect();
    assert_eq!(quick.len(), 1, "{html}");
    assert!(
        quick[0].contains("title=\"Soup &amp; &lt;bread&gt;\""),
        "{html}"
    );
    // A board's cards are the same ones, each with the one heading its
    // template writes.
    let (status, html) = opened("/worktop");
    assert_eq!(status, 200, "{html}");
    let cards = html.split("<li class=\"component-recipe-tile-card\">");
    let cards: Vec<&str> = cards.skip(1).collect();
    assert_eq!(cards.len(), 5, "{html}");
    for card in cards {
        assert_eq!(card.matches("<h2").count(), 1, "{card}");
        assert!(card.contains("</h2>\n<p>To cook</p>"), "{card}");
        assert_eq!(card.matches("<form").count(), 1, "{card}");
    }
    sql("UPDATE recipe SET name = 'Curry' WHERE name LIKE 'Curry%';");
}

/// Several courses and shelves ticked at once, by the address alone, in an
/// order that was picked, as rows and as a component's cards.
fn several_are_ticked(origin: &str, send: Send<'_>, sql: &dyn Fn(&str)) {
    let opened = |path: &str| send("GET", path, &[], "");
    sql(&format!(
        "INSERT INTO shelf (id, label) VALUES ('{FREEZER}', 'Freezer'), ('{PANTRY}', 'Pantry');
         UPDATE recipe SET shelf_id = '{FREEZER}' WHERE name IN ('Beef stew', 'Apple pie');
         UPDATE recipe SET shelf_id = '{PANTRY}' WHERE name = 'Curry';"
    ));
    let names = |html: &str| -> Vec<String> {
        let rows = rows(html);
        rows.iter().map(|(_, name)| (*name).to_string()).collect()
    };
    let ticked = |html: &str, name: &str, value: &str| {
        let (_, rest) = html
            .split_once(&format!("name=\"{name}\" value=\"{value}\""))
            .unwrap_or_else(|| panic!("no box for {name} {value}: {html}"));
        rest.starts_with(" checked")
    };
    // Nothing ticked is everything, with nothing to call that.
    let (status, all) = opened("/picks");
    assert_eq!(status, 200, "{all}");
    assert_eq!(names(&all).len(), 5, "{all}");
    assert!(all.contains("type=\"checkbox\""), "{all}");
    assert!(!ticked(&all, "courses", "starter"), "{all}");
    // As a browser sends two boxes with one name, and as the route takes it.
    let (status, two) = opened("/picks?courses=starter&courses=pudding");
    assert_eq!(status, 200, "{two}");
    assert_eq!(
        names(&two),
        ["Apple pie", "Soup &amp; &lt;bread&gt;"],
        "{two}"
    );
    assert!(ticked(&two, "courses", "starter"), "{two}");
    assert!(ticked(&two, "courses", "pudding"), "{two}");
    assert!(!ticked(&two, "courses", "dinner"), "{two}");
    let both = format!("/picks?courses=dinner&shelf_ids={FREEZER}&shelf_ids={PANTRY}");
    let (_, found) = opened(&both);
    assert_eq!(names(&found), ["Beef stew", "Curry"], "{found}");
    assert!(ticked(&found, "shelf_ids", FREEZER), "{found}");
    // What isn't one of them is said beside the boxes.
    let (status, wrong) = opened("/picks?courses=dinner&courses=brunch");
    assert_eq!(status, 422, "{wrong}");
    assert!(wrong.contains("id=\"find-courses-wrong\""), "{wrong}");
    assert!(ticked(&wrong, "courses", "dinner"), "{wrong}");

    // Another order keeps what was ticked, and searching again keeps the
    // order.
    let to =
        format!("?courses=dinner&amp;shelf_ids={FREEZER}&amp;shelf_ids={PANTRY}&amp;_sort=slowest");
    assert!(found.contains(&format!("<a href=\"{to}\">")), "{found}");
    let (_, slowest) = opened("/picks?courses=dinner&_sort=slowest");
    assert_eq!(
        names(&slowest),
        ["Beef stew", "Fish pie", "Curry"],
        "{slowest}"
    );
    assert!(
        slowest.contains("<input type=\"hidden\" name=\"_sort\" value=\"slowest\">"),
        "{slowest}"
    );
    assert_eq!(names(&opened("/picks?_sort=other").1), names(&all));

    // The first button stays where it is, and so would any that asks
    // something there. What a menu's button opens is outside the menu.
    let (_, row) = all.split_once(">Curry</a>").expect("Curry's row");
    let (_, menu) = row
        .split_once("<button type=\"button\" class=\"secondary\" popovertarget=\"others-each-")
        .expect("a menu");
    let (menu, dialogs) = menu.split_once("</div>").expect("its end");
    assert!(
        menu.contains(">More</button><div popover class=\"others\" id=\"others-each-"),
        "{menu}"
    );
    assert!(menu.contains(">Cook Curry</button>"), "{menu}");
    assert!(menu.contains(">Use up Curry</button>"), "{menu}");
    assert!(!menu.contains("Change Curry"), "{menu}");
    assert!(dialogs.starts_with("<dialog class=\"dialog\""), "{dialogs}");
    // Two questions stay as they are on a phone, and three fold away.
    assert!(!all.contains("class=\"filters\""), "{all}");
    let (_, three) = opened("/?course=dinner&most_minutes=60");
    assert!(
        three.contains("<details class=\"filters\"><summary>Filters <span>(2)</span></summary><form method=\"get\" class=\"find\">"),
        "{three}"
    );
    let (_, wrong) = opened("/?most_minutes=soon");
    assert!(
        wrong.contains("<details class=\"filters\" open>"),
        "{wrong}"
    );

    // A question starts at what the row has already, and at what was sent
    // when that was refused.
    let (_, curry) = found.split_once(">Curry</a>").expect("Curry's row");
    let minutes = |value: &str| {
        format!("name=\"minutes\" type=\"text\" inputmode=\"numeric\" value=\"{value}\"")
    };
    assert!(curry.contains(&minutes("45")), "{curry}");
    let dinner = "name=\"course\" value=\"dinner\" checked";
    assert!(curry.contains(dinner), "{curry}");
    let held = |name: &str| {
        let (_, rest) = curry
            .split_once(&format!("name=\"{name}\" value=\""))
            .expect("the field");
        rest.split_once('"').expect("its value").0
    };
    let press = |minutes: &str| {
        let body = format!(
            "minutes={minutes}&course=dinner&_key={}{minutes}&_press={}&_row.recipe_id={}",
            held("_key"),
            held("_press"),
            held("_row.recipe_id"),
        );
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
        ];
        send("POST", &both, &headers, &body)
    };
    let (status, none) = press("0");
    assert_eq!(status, 422, "{none}");
    assert!(none.contains(&minutes("0")), "{none}");
    assert!(none.contains(&minutes("180")), "{none}");
    assert_eq!(press("50").0, 303);
    assert!(opened(&both).1.contains(&minutes("50")));

    // A component is given them in that order, and isn't drawn for none.
    let cards = |html: &str| -> Vec<String> {
        let (_, rest) = html.split_once("<ul class=\"cards\">").expect("cards");
        let (list, _) = rest.split_once("</ul>").expect("its end");
        let items = list.split("<li>").skip(1);
        items
            .map(|item| item.split("</li>").next().unwrap_or_default().to_string())
            .collect()
    };
    let (status, html) = opened("/cards?courses=dinner&_sort=slowest");
    assert_eq!(status, 200, "{html}");
    assert_eq!(cards(&html), ["Beef stew", "Fish pie", "Curry"], "{html}");
    assert!(!html.contains("No card fits."), "{html}");
    sql("DELETE FROM recipe WHERE course = 'starter';");
    let (status, html) = opened("/cards?courses=starter");
    assert_eq!(status, 200, "{html}");
    assert!(
        html.contains("<p class=\"none\">No card fits.</p>"),
        "{html}"
    );
    assert!(!html.contains("class=\"cards\""), "{html}");
}

/// Buttons that ask first: closed until pressed, and open again beside why
/// it was refused.
fn buttons_ask_first(origin: &str, send: Send<'_>, sql: &dyn Fn(&str)) {
    const RECIPE: &str = "0b9e6b1e-3f0a-4d8c-9a55-1f2f3c4d5e6f";
    sql(&format!(
        "UPDATE recipe SET id = '{RECIPE}', source = 'Gran & co' WHERE name = 'Curry';"
    ));
    let at = format!("/careful/{RECIPE}");
    let (status, html) = send("GET", &at, &[], "");
    assert_eq!(status, 200, "{html}");
    for drawn in [
        "<button type=\"button\" class=\"destructive\" command=\"show-modal\" commandfor=\"dialog-cook\" aria-haspopup=\"dialog\">Use it up</button><dialog class=\"dialog\" id=\"dialog-cook\" aria-labelledby=\"dialog-cook-title\" closedby=\"any\"><form method=\"post\"><h2 id=\"dialog-cook-title\">Use up Curry?</h2><p>It can&#39;t be undone.</p><p>Nobody else can cook it.</p>",
        "command=\"close\" commandfor=\"dialog-cook\">Go back</button><button type=\"submit\" class=\"destructive\" name=\"_press\" value=\"",
        "<dialog class=\"dialog side\" id=\"dialog-time\"",
        // What is short is beside its name, and each text is a tab.
        "<dl class=\"facts\"><div><dt><span id=\"show-minutes\">Minutes</span><button type=\"button\" class=\"explain\" popovertarget=\"hint-minutes\" aria-labelledby=\"show-minutes\" aria-describedby=\"hint-minutes\"></button><span popover id=\"hint-minutes\">Not counting &lt;washing up&gt;.</span></dt><dd>45</dd></div></dl><div class=\"buttons\">",
        "<div class=\"tabs\"><details name=\"tabs\" open><summary>Called</summary><div><p>Curry</p></div></details><details name=\"tabs\"><summary>From</summary><div><p>Gran &amp; co</p></div></details></div>",
        // It isn't beside anything in there.
        "commandfor=\"dialog-time\">Go back</button><button type=\"submit\" class=\"primary\"",
        "/_jadpo/page-",
    ] {
        assert!(html.contains(drawn), "{drawn}\n{html}");
    }
    let (_, form) = html.split_once("id=\"dialog-time\"").expect("its dialog");
    let held = |name: &str| {
        let (_, rest) = form
            .split_once(&format!("name=\"{name}\" value=\""))
            .expect("the field");
        rest.split_once('"').expect("its value").0
    };
    let press = |minutes: &str| {
        let body = format!(
            "minutes={minutes}&course=dinner&_key={}{minutes}&_press={}",
            held("_key"),
            held("_press"),
        );
        let headers = [
            ("content-type", "application/x-www-form-urlencoded"),
            ("origin", origin),
        ];
        send("POST", &at, &headers, &body)
    };
    let (status, html) = press("0");
    assert_eq!(status, 422, "{html}");
    assert!(
        html.contains("closedby=\"any\" open><p class=\"refused\" role=\"alert\">"),
        "{html}"
    );
    assert_eq!(html.matches("class=\"refused\"").count(), 1, "{html}");
    assert_eq!(html.matches("closedby=\"any\">").count(), 1, "{html}");
    assert!(!html.contains("<!--"), "{html}");
    assert_eq!(press("45").0, 303);
}

/// The whole of what someone with no script does: looks, narrows it down,
/// walks to the end, opens one, presses its button and goes back.
pub(crate) fn a_recipe_is_found_and_cooked(origin: &str, send: Send<'_>, sql: &dyn Fn(&str)) {
    let opened = |path: &str| send("GET", path, &[], "");
    let (status, html) = opened("/");
    assert_eq!(status, 200, "{html}");
    assert!(html.contains("<h1>What to cook</h1>"), "{html}");
    assert!(
        html.contains("Nothing fits. Try allowing more time."),
        "{html}"
    );

    sql(&format!(
        "INSERT INTO recipe (id, name, course, minutes, vegetarian, source, times_cooked) VALUES
          ('{SOUP}', 'Soup & <bread>', 'starter', 30, true, NULL, 0),
          (gen_random_uuid(), 'Apple pie', 'pudding', 90, true, 'Gran', 4),
          (gen_random_uuid(), 'Beef stew', 'dinner', 180, false, NULL, 1),
          (gen_random_uuid(), 'Curry', 'dinner', 45, true, NULL, 0),
          (gen_random_uuid(), 'Fish pie', 'dinner', 60, false, NULL, 0);"
    ));
    let names = |html: &str| -> Vec<String> {
        rows(html)
            .iter()
            .map(|(_, name)| (*name).to_string())
            .collect()
    };
    let more = |html: &str| -> Option<String> {
        let (_, rest) = html.split_once("<p class=\"more\"><a href=\"")?;
        Some(rest.split_once('"')?.0.replace("&amp;", "&"))
    };
    // A page at a time, to the end.
    let (_, first) = opened("/");
    assert_eq!(names(&first), ["Apple pie", "Beef stew"], "{first}");
    assert!(first.contains("<p>90 minutes</p>"), "{first}");
    // All there are, on every page of them, and those that fit once it is
    // narrowed down.
    let found = |html: &str, many: u32| {
        let said = format!("<p class=\"found\">Recipes: {many}</p>");
        assert!(html.contains(&said), "{many}: {html}");
    };
    found(&first, 5);
    let (status, second) = opened(&format!("/{}", more(&first).expect("more")));
    assert_eq!(status, 200, "{second}");
    assert_eq!(names(&second), ["Curry", "Fish pie"], "{second}");
    let (_, last) = opened(&format!("/{}", more(&second).expect("more")));
    assert_eq!(names(&last), ["Soup &amp; &lt;bread&gt;"], "{last}");
    assert_eq!(more(&last), None);
    found(&last, 5);
    found(&opened("/?course=dinner").1, 3);

    // Narrowed down as a browser sends its form, blanks and all, and what
    // was picked is still picked, on the next page too.
    let (status, found) = opened("/?course=dinner&vegetarian=&most_minutes=");
    assert_eq!(status, 200, "{found}");
    assert_eq!(names(&found), ["Beef stew", "Curry"], "{found}");
    assert!(
        found.contains("<option value=\"dinner\" selected>Dinner</option>"),
        "{found}"
    );
    assert!(
        found.contains("<option value=\"\">Any course</option>"),
        "{found}"
    );
    let on = more(&found).expect("more");
    assert!(on.starts_with("?course=dinner&after="), "{on}");
    let (_, rest) = opened(&format!("/{on}"));
    assert_eq!(names(&rest), ["Fish pie"], "{rest}");
    assert!(
        rest.contains("<option value=\"dinner\" selected>"),
        "{rest}"
    );
    let (_, quick) = opened("/?vegetarian=yes&most_minutes=50");
    assert_eq!(
        names(&quick),
        ["Curry", "Soup &amp; &lt;bread&gt;"],
        "{quick}"
    );
    assert!(quick.contains("value=\"50\""), "{quick}");
    // What a mail program adds to a link is no mistake.
    assert_eq!(opened("/?utm_source=mail").0, 200);

    // A mistake is said beside its answer, which is kept.
    let (status, wrong) = opened("/?course=dinner&most_minutes=lots");
    assert_eq!(status, 422, "{wrong}");
    assert!(wrong.contains("<h1>What to cook</h1>"), "{wrong}");
    assert!(wrong.contains("id=\"find-most_minutes-wrong\""), "{wrong}");
    assert!(wrong.contains("value=\"lots\""), "{wrong}");
    assert!(
        wrong.contains("<option value=\"dinner\" selected>"),
        "{wrong}"
    );
    assert!(rows(&wrong).is_empty(), "{wrong}");

    // A row's button acts on that row, and leaves the list as it was
    // searched.
    let searched = "/?course=dinner&vegetarian=yes";
    let (_, html) = opened(searched);
    let (_, row) = html.split_once("<ul class=\"rows\">").expect("rows");
    assert!(row.contains(">I cooked Curry</button>"), "{html}");
    let held = |name: &str| {
        let (_, rest) = row
            .split_once(&format!("name=\"{name}\" value=\""))
            .expect("the field");
        rest.split_once('"').expect("its value").0
    };
    let body = format!(
        "_key={}&_press={}&_row.recipe_id={}",
        held("_key"),
        held("_press"),
        held("_row.recipe_id"),
    );
    let form = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("origin", origin),
    ];
    for _ in 0..2 {
        assert_eq!(send("POST", searched, &form, &body).0, 303);
    }
    let (_, curry) = opened(rows(&html)[0].0);
    assert!(curry.contains("<dt>Times cooked</dt><dd>1</dd>"), "{curry}");

    // A row opens its own page, which leaves out what there is none of.
    let soup = rows(&last)[0].0.to_string();
    assert_eq!(soup, format!("/recipes/{SOUP}"));
    let (status, html) = opened(&soup);
    assert_eq!(status, 200, "{html}");
    assert!(html.contains("<h1>Soup &amp; &lt;bread&gt;</h1>"), "{html}");
    for (name, value) in [
        ("Course", "<span class=\"tag\">Starter</span>"),
        ("Minutes", "30"),
        ("Vegetarian", "Yes"),
        ("Times cooked", "0"),
    ] {
        assert!(
            html.contains(&format!("<dt>{name}</dt><dd>{value}</dd>")),
            "{name}: {html}"
        );
    }
    assert!(!html.contains("<dt>From</dt>"), "{html}");
    assert!(
        html.contains("<li><a href=\"/\">All recipes</a></li>"),
        "{html}"
    );
    assert!(html.contains("<body class=\"page-show-recipe\">"), "{html}");

    // What its button will make of it is drawn ahead, heading and all.
    let (_, then) = html
        .split_once("<template data-then=\".cook\">")
        .unwrap_or_else(|| panic!("{html}"));
    let (then, _) = then.split_once("</template>").expect("its end");
    assert!(then.starts_with("<h1>Soup &amp; "), "{then}");
    assert!(then.contains("<dt>Vegetarian</dt><dd>No</dd>"), "{then}");
    assert!(html.contains("<form method=\"post\" data-now>"), "{html}");

    // Its button is pressed once, however often it is sent.
    let value = |name: &str| {
        let (_, rest) = html
            .split_once(&format!("name=\"{name}\" value=\""))
            .expect("the field");
        rest.split_once('"').expect("its value").0
    };
    let body = format!("_key={}&_press={}", value("_key"), value("_press"));
    let headers = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("origin", origin),
    ];
    for _ in 0..2 {
        assert_eq!(send("POST", &soup, &headers, &body).0, 303);
    }
    let (_, html) = opened(&soup);
    assert!(html.contains("<dt>Times cooked</dt><dd>1</dd>"), "{html}");

    let (status, html) = opened("/recipes/00000000-0000-4000-8000-0000000000ff");
    assert_eq!(status, 404, "{html}");
    assert!(
        html.contains("We don't have that recipe.")
            || html.contains("We don&#39;t have that recipe."),
        "{html}"
    );
    tiles_are_the_app_s(send, sql);
    // The app has no icon, and a browser that asks for one is told nothing
    // is wrong.
    assert_eq!(send("GET", "/favicon.ico", &[], "").0, 204);
    buttons_ask_first(origin, send, sql);
    several_are_ticked(origin, send, sql);
}

#[test]
fn jadpo_dev_draws_a_list_and_the_pages_it_opens() {
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("drawn_lists");
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files(None));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("drawn_lists").expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    a_recipe_is_found_and_cooked(
        "http://localhost",
        &|method, path, headers, body| {
            let reply = dev.send(method, path, headers, body);
            (reply.status, reply.body().to_string())
        },
        &|sql| crate::drawn_people::changed(&url, sql),
    );

    // A press the page may keep for later is known for longer than it is kept.
    let days = "SELECT DISTINCT extract(day FROM kept_until - stored_at)::int::text FROM jadpo_idempotency_keys ORDER BY 1";
    assert_eq!(crate::deployable::rows(&url, days), [["1"], ["8"]]);

    // A browser that reads gzip is sent a page, and its script, that way.
    let gzip = [("accept-encoding", "gzip, deflate, br")];
    let plain = dev.send("GET", "/tiles", &[], "");
    let squeezed = dev.send("GET", "/tiles", &gzip, "");
    assert_eq!(plain.header("content-encoding"), None);
    assert_eq!(squeezed.header("content-encoding"), Some("gzip"));
    for page in [&plain, &squeezed] {
        assert!(page.headers("vary").contains(&"accept-encoding"));
    }
    assert!(squeezed.bytes().len() < plain.bytes().len() / 2);
    let route = dev.send("GET", "/api/tiles", &gzip, "");
    assert_eq!(route.header("content-encoding"), None);

    // The list and how many it has come from two routes, and are one request
    // to whoever opens the page. Another server has counted nothing yet.
    drop(dev);
    let dev = crate::http::Dev::start_on(&root, &url);
    let opens = |_| {
        let page = dev.send("GET", "/", &[("accept", "text/html")], "");
        (page.status, page.body().contains("class=\"found\""))
    };
    let most = jadpo_std::http::ADDRESS_LIMIT.requests;
    assert!((0..most).map(opens).all(|page| page == (200, true)));
    assert!((0..most).map(opens).any(|(status, _)| status == 429));
    crate::page_quality::hold();
}
