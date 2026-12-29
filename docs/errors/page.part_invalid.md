# `page.part_invalid`

A page shows, searches by or does something the route it loads doesn't give or take.

## Why Jadpo refuses it

A page shows only what its route returns, and is searched only by what its
route takes. Something else would be a blank on the page, or a search that
changes nothing. The app's own pictures are files in the domain's `pictures/`
folder, so one that isn't there, or that no browser shows, is refused too.

## What it looks like

```jadpo check project=e-page-part-invalid file=app.jadpo hidden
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

```jadpo check project=e-page-part-invalid file=domains/cooking/types/course.jadpo hidden
/// When in a meal it is eaten.
type Course = Enum {
    dinner
    pudding
}
```

```jadpo check project=e-page-part-invalid file=domains/cooking/entities/recipe.jadpo hidden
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

```jadpo check project=e-page-part-invalid file=domains/cooking/types/find_recipes.jadpo hidden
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

```jadpo check project=e-page-part-invalid file=domains/cooking/types/recipe_row.jadpo hidden
use cooking/entities { Recipe }

/// A recipe in the list.
type RecipeRow = Output {
    pick: [Recipe.id, Recipe.name, Recipe.minutes]
}
```

```jadpo check project=e-page-part-invalid file=domains/cooking/types/recipe_view.jadpo hidden
use cooking/entities { Recipe }

/// One recipe.
type RecipeView = Output {
    pick: [Recipe.name, Recipe.course, Recipe.minutes]
}
```

```jadpo check project=e-page-part-invalid file=domains/cooking/queries/recipe_by_id.jadpo hidden
use cooking/entities { Recipe, RecipeNotFound }
use cooking/types { RecipeView }

/// One recipe.
query recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {
    from: Recipe
    where: Recipe.id == recipe_id
    missing: RecipeNotFound
}
```

```jadpo check project=e-page-part-invalid file=domains/cooking/queries/find_recipes_by.jadpo hidden migrate=initial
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

```jadpo check project=e-page-part-invalid file=domains/cooking/routes/api_recipes.jadpo hidden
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

```jadpo check project=e-page-part-invalid file=domains/cooking/translations/en_gb.jadpo hidden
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

```jadpo check project=e-page-part-invalid file=domains/cooking/pages/see_recipes.jadpo hidden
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

`domains/cooking/pages/show_recipe.jadpo`:

```jadpo check project=e-page-part-invalid file=domains/cooking/pages/show_recipe.jadpo expect=page.part_invalid
/// One recipe.
page ShowRecipe {
    path: /recipes/{recipe_id}
    load: GET /api/recipes/{recipe_id}
    show: [course, minuets]
    links: {
        all: /recipes
    }
}
```

```text output
error: `RecipeView` has no field `minuets`
 --> domains/cooking/pages/show_recipe.jadpo:5:20
  |
5 |     show: [course, minuets]
  |                    ^^^^^^^ the page isn't given it
  reason: A page shows only what its route returns.
  next: Use `minutes` instead of `minuets` (agent)
  fix:
    5 - show: [course, minuets]
    5 + show: [course, minutes]
  rule: page.part_invalid
  help: https://jadpo.dev/docs/errors/page.part_invalid

check failed: 1 error, 12 files

next: jadpo fix  fixes this error for you, then checks again
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the field is misspelt**, write it as the route's `output:` has it:

```jadpo check project=e-page-part-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/types/course.jadpo hidden
/// When in a meal it is eaten.
type Course = Enum {
    dinner
    pudding
}
```

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/entities/recipe.jadpo hidden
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/types/find_recipes.jadpo hidden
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/types/recipe_row.jadpo hidden
use cooking/entities { Recipe }

/// A recipe in the list.
type RecipeRow = Output {
    pick: [Recipe.id, Recipe.name, Recipe.minutes]
}
```

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/types/recipe_view.jadpo hidden
use cooking/entities { Recipe }

/// One recipe.
type RecipeView = Output {
    pick: [Recipe.name, Recipe.course, Recipe.minutes]
}
```

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/queries/recipe_by_id.jadpo hidden
use cooking/entities { Recipe, RecipeNotFound }
use cooking/types { RecipeView }

/// One recipe.
query recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {
    from: Recipe
    where: Recipe.id == recipe_id
    missing: RecipeNotFound
}
```

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/queries/find_recipes_by.jadpo hidden migrate=initial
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/routes/api_recipes.jadpo hidden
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/translations/en_gb.jadpo hidden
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

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/pages/see_recipes.jadpo hidden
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

`domains/cooking/pages/show_recipe.jadpo`:

```jadpo check project=e-page-part-invalid-fixed file=domains/cooking/pages/show_recipe.jadpo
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

The page shows each recipe's course and how long it takes.

## Related

- [General pages](../language/22-pages.md#general-pages)
