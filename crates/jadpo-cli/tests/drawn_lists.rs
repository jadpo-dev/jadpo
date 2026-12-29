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
        "domains/cooking/types/course.jadpo",
        "/// When in a meal it is eaten.\ntype Course = Enum {\n    starter\n    dinner\n    pudding\n}\n",
    ),
    (
        "domains/cooking/entities/recipe.jadpo",
        "use cooking/types { Course }\n\n/// Something to cook.\nentity Recipe {\n    id: Uuid\n    name: Text\n    course: Course\n    minutes: Int\n    vegetarian: Bool\n    source: Text?\n    times_cooked: Int\n\n    policy: {\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/cooking/types/find_recipes.jadpo",
        "use cooking/types { Course }\n\n/// What recipes are searched by.\ntype FindRecipes = Input {\n    course: Course {\n        optional: true\n    }\n    vegetarian: Bool {\n        optional: true\n    }\n    most_minutes: Int {\n        optional: true\n        min: 1\n    }\n    page_size: PageSize {\n        default: 2\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n",
    ),
    (
        "domains/cooking/types/recipe_row.jadpo",
        "use cooking/entities { Recipe }\n\n/// A recipe in the list.\ntype RecipeRow = Output {\n    pick: [Recipe.id, Recipe.name, Recipe.minutes]\n}\n",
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
        "use cooking/actions { cook }\nuse cooking/entities { Recipe }\nuse cooking/queries { find_recipes_by, recipe_by_id }\nuse cooking/types { FindRecipes, RecipeRow, RecipeView }\n\n/// Recipes.\nroutes ApiRecipes {\n    prefix: /api/recipes\n\n    /// Those that fit.\n    GET / {\n        authentication: RouteAuthentication.none\n        input: FindRecipes\n        output: Page<RecipeRow>\n        run: find_recipes_by(input)\n    }\n\n    /// One.\n    GET /{recipe_id: Recipe.id} {\n        authentication: RouteAuthentication.none\n        output: RecipeView\n        run: recipe_by_id(recipe_id)\n    }\n\n    /// Says it was cooked.\n    POST /{recipe_id: Recipe.id}/cook {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: cook(recipe_id)\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/see_recipes.jadpo",
        "/// Every recipe, narrowed down by what there is time for.\npage SeeRecipes {\n    path: /\n    load: GET /api/recipes\n    find_by: [course, vegetarian, most_minutes]\n    each: {\n        goes_to: /recipes/{recipe_id}\n        actions: {\n            cook: {\n                on_press: POST /api/recipes/{recipe_id}/cook\n                button: Button.secondary\n            }\n        }\n    }\n}\n",
    ),
    (
        "domains/cooking/pages/show_recipe.jadpo",
        "/// One recipe.\npage ShowRecipe {\n    path: /recipes/{recipe_id}\n    load: GET /api/recipes/{recipe_id}\n    show: [course, minutes, vegetarian, source, times_cooked]\n    actions: {\n        cook: {\n            on_press: POST /api/recipes/{recipe_id}/cook\n        }\n    }\n    links: {\n        all: /\n    }\n}\n",
    ),
    (
        "domains/cooking/translations/en_gb.jadpo",
        "translations {\n    course: {\n        starter: \"Starter\"\n        dinner: \"Dinner\"\n        pudding: \"Pudding\"\n    }\n    see_recipes: \"What to cook\" {\n        say: \"Everything we've made and liked.\"\n        fields: {\n            course: \"Course\" {\n                any: \"Any course\"\n            }\n            vegetarian: \"Vegetarian\" {\n                any: \"Any\"\n            }\n            most_minutes: \"Minutes at most\"\n        }\n        find: \"Find\"\n        each: \"{name}\" {\n            say: \"{minutes} minutes\"\n            actions: {\n                cook: \"I cooked {name}\"\n            }\n        }\n        none: \"Nothing fits. Try allowing more time.\"\n        more: \"More recipes\"\n    }\n    show_recipe: \"{name}\" {\n        show: {\n            course: \"Course\"\n            minutes: \"Minutes\"\n            vegetarian: \"Vegetarian\"\n            source: \"From\"\n            times_cooked: \"Times cooked\"\n        }\n        actions: {\n            cook: \"I cooked this\"\n        }\n        links: {\n            all: \"All recipes\"\n        }\n    }\n    recipe_not_found: \"We don't have that recipe.\"\n}\n",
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

const SOUP: &str = "00000000-0000-4000-8000-0000000000a1";

/// Each row's address and name, in order.
fn rows(html: &str) -> Vec<(&str, &str)> {
    html.split_once("<ul class=\"rows\">")
        .and_then(|(_, rest)| rest.split_once("</ul>"))
        .map_or("", |(rows, _)| rows)
        .split("<li><a href=\"")
        .skip(1)
        .filter_map(|row| {
            let (to, rest) = row.split_once("\">")?;
            Some((to, rest.split_once("</a>")?.0))
        })
        .collect()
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
    let (status, second) = opened(&format!("/{}", more(&first).expect("more")));
    assert_eq!(status, 200, "{second}");
    assert_eq!(names(&second), ["Curry", "Fish pie"], "{second}");
    let (_, last) = opened(&format!("/{}", more(&second).expect("more")));
    assert_eq!(names(&last), ["Soup &amp; &lt;bread&gt;"], "{last}");
    assert_eq!(more(&last), None);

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
        ("Course", "Starter"),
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
}
