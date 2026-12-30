# `page.link_invalid`

A page leads to an address no page of the app has, or to one whose placeholders nothing fills.

## Why Jadpo refuses it

Someone who followed the link would be told there is no such page. When a
page's address changes, this finds every link to it.

A link on every page, in the app's `site:`, can hold only what is the same for
every page:

- `on_press:` names a route with no placeholders and no input that must be given,
  and needs a `goes_to:` for where the person is taken.
- `shown_to:` is `Viewer.signed_in` or `Viewer.signed_out`, in an app that has a
  `browser_session:`.
- `count:` comes from a route whose placeholders the browser
  [keeps](../language/22-pages.md#kept-between-visits).

## What it looks like

```jadpo check project=e-page-link-invalid file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/types/course.jadpo hidden
/// When in a meal it is eaten.
type Course = Enum {
    dinner
    pudding
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/entities/recipe.jadpo hidden
use cooking/types { Course }

/// Something to cook.
entity Recipe {
    id: Uuid
    name: Text
    course: Course
    minutes: Int

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/types/find_recipes.jadpo hidden
use cooking/types { Course }

/// What recipes are searched by.
type FindRecipes = Input {
    course: Course {
        optional: true
    }
    page_size: PageSize {
        default: 20
    }
    after: PageCursor {
        optional: true
    }
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/types/recipe_row.jadpo hidden
use cooking/entities { Recipe }

/// A recipe in the list.
type RecipeRow = Output {
    pick: [Recipe.id, Recipe.name, Recipe.minutes]
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/types/recipe_view.jadpo hidden
use cooking/entities { Recipe }

/// One recipe.
type RecipeView = Output {
    pick: [Recipe.name, Recipe.course, Recipe.minutes]
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/queries/recipe_by_id.jadpo hidden
use cooking/entities { Recipe, RecipeNotFound }
use cooking/types { RecipeView }

/// One recipe.
query recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {
    from: Recipe
    where: Recipe.id == recipe_id
    missing: RecipeNotFound
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/queries/find_recipes_by.jadpo hidden migrate=initial
use cooking/entities { Recipe }
use cooking/types { FindRecipes, RecipeRow }

/// The recipes that fit, by name.
query find_recipes_by(input: FindRecipes) -> Page<RecipeRow> {
    from: Recipe
    where_present: Recipe.course == input.course
    order: [Recipe.name asc]
    page: {
        size: input.page_size
        after: input.after
    }
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/routes/api_recipes.jadpo hidden
use cooking/entities { Recipe }
use cooking/types { FindRecipes, RecipeRow, RecipeView }
use cooking/queries { find_recipes_by, recipe_by_id }

/// Recipes.
routes ApiRecipes {
    prefix: /api/recipes

    /// Those that fit.
    GET / {
        authentication: RouteAuthentication.none
        input: FindRecipes
        output: Page<RecipeRow>
        run: find_recipes_by(input)
    }

    /// One.
    GET /{recipe_id: Recipe.id} {
        authentication: RouteAuthentication.none
        output: RecipeView
        run: recipe_by_id(recipe_id)
    }
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/translations/en_gb.jadpo hidden
translations {
    course: {
        dinner: "Dinner"
        pudding: "Pudding"
    }
    see_recipes: "What to cook" {
        fields: {
            course: "Course" {
                any: "Any course"
            }
        }
        find: "Find"
        each: "{name}" {
            say: "{minutes} minutes"
        }
        none: "Nothing fits. Try another course."
        more: "More recipes"
    }
    show_recipe: "{name}" {
        show: {
            course: "Course"
            minutes: "Minutes"
        }
        links: {
            all: "All recipes"
        }
    }
    recipe_not_found: "We don't have that recipe."
}
```

```jadpo check project=e-page-link-invalid file=domains/cooking/pages/show_recipe.jadpo hidden
/// One recipe.
page ShowRecipe {
    path: /recipes/{recipe_id}
    load: GET /api/recipes/{recipe_id}
    show: [course, minutes]
    links: {
        all: /recipes
    }
}
```

`domains/cooking/pages/see_recipes.jadpo`:

```jadpo check project=e-page-link-invalid file=domains/cooking/pages/see_recipes.jadpo expect=page.link_invalid
/// Every recipe, narrowed down by course.
page SeeRecipes {
    path: /recipes
    load: GET /api/recipes
    find_by: [course]
    each: {
        goes_to: /recipe/{recipe_id}
    }
}
```

```text output
error: No page of the app is at `/recipe/{recipe_id}`
 --> domains/cooking/pages/see_recipes.jadpo:7:18
  |
7 |         goes_to: /recipe/{recipe_id}
  |                  ^^^^^^^^^^^^^^^^^^^ leads nowhere
  reason: Someone who follows it would be told there is no such page.
  next: Use `/recipes/{recipe_id}` (agent)
  fix:
    7 - goes_to: /recipe/{recipe_id}
    7 + goes_to: /recipes/{recipe_id}
  rule: page.link_invalid
  help: https://jadpo.dev/docs/errors/page.link_invalid

check failed: 1 error, 12 files

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the address is misspelt or has changed**, write it as the other page's
`path:` does:

```jadpo check project=e-page-link-invalid-fixed file=app.jadpo hidden
application {
    apis: {
        main: {
            prefix: /api
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/types/course.jadpo hidden
/// When in a meal it is eaten.
type Course = Enum {
    dinner
    pudding
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/entities/recipe.jadpo hidden
use cooking/types { Course }

/// Something to cook.
entity Recipe {
    id: Uuid
    name: Text
    course: Course
    minutes: Int

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/types/find_recipes.jadpo hidden
use cooking/types { Course }

/// What recipes are searched by.
type FindRecipes = Input {
    course: Course {
        optional: true
    }
    page_size: PageSize {
        default: 20
    }
    after: PageCursor {
        optional: true
    }
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/types/recipe_row.jadpo hidden
use cooking/entities { Recipe }

/// A recipe in the list.
type RecipeRow = Output {
    pick: [Recipe.id, Recipe.name, Recipe.minutes]
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/types/recipe_view.jadpo hidden
use cooking/entities { Recipe }

/// One recipe.
type RecipeView = Output {
    pick: [Recipe.name, Recipe.course, Recipe.minutes]
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/queries/recipe_by_id.jadpo hidden
use cooking/entities { Recipe, RecipeNotFound }
use cooking/types { RecipeView }

/// One recipe.
query recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {
    from: Recipe
    where: Recipe.id == recipe_id
    missing: RecipeNotFound
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/queries/find_recipes_by.jadpo hidden migrate=initial
use cooking/entities { Recipe }
use cooking/types { FindRecipes, RecipeRow }

/// The recipes that fit, by name.
query find_recipes_by(input: FindRecipes) -> Page<RecipeRow> {
    from: Recipe
    where_present: Recipe.course == input.course
    order: [Recipe.name asc]
    page: {
        size: input.page_size
        after: input.after
    }
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/routes/api_recipes.jadpo hidden
use cooking/entities { Recipe }
use cooking/types { FindRecipes, RecipeRow, RecipeView }
use cooking/queries { find_recipes_by, recipe_by_id }

/// Recipes.
routes ApiRecipes {
    prefix: /api/recipes

    /// Those that fit.
    GET / {
        authentication: RouteAuthentication.none
        input: FindRecipes
        output: Page<RecipeRow>
        run: find_recipes_by(input)
    }

    /// One.
    GET /{recipe_id: Recipe.id} {
        authentication: RouteAuthentication.none
        output: RecipeView
        run: recipe_by_id(recipe_id)
    }
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/translations/en_gb.jadpo hidden
translations {
    course: {
        dinner: "Dinner"
        pudding: "Pudding"
    }
    see_recipes: "What to cook" {
        fields: {
            course: "Course" {
                any: "Any course"
            }
        }
        find: "Find"
        each: "{name}" {
            say: "{minutes} minutes"
        }
        none: "Nothing fits. Try another course."
        more: "More recipes"
    }
    show_recipe: "{name}" {
        show: {
            course: "Course"
            minutes: "Minutes"
        }
        links: {
            all: "All recipes"
        }
    }
    recipe_not_found: "We don't have that recipe."
}
```

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/pages/show_recipe.jadpo hidden
/// One recipe.
page ShowRecipe {
    path: /recipes/{recipe_id}
    load: GET /api/recipes/{recipe_id}
    show: [course, minutes]
    links: {
        all: /recipes
    }
}
```

`domains/cooking/pages/see_recipes.jadpo`:

```jadpo check project=e-page-link-invalid-fixed file=domains/cooking/pages/see_recipes.jadpo
/// Every recipe, narrowed down by course.
page SeeRecipes {
    path: /recipes
    load: GET /api/recipes
    find_by: [course]
    each: {
        goes_to: /recipes/{recipe_id}
    }
}
```

Each row now opens its recipe.

## Related

- [General pages](../language/22-pages.md#general-pages)
- [A header and footer](../language/22-pages.md#a-header-and-footer)
