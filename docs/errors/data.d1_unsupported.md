# `data.d1_unsupported`

A query or a write of a store on D1 needs a statement SQLite has no form of.

## Why Jadpo refuses it

A D1 store runs the statements a PostgreSQL store runs, translated to
SQLite in one place
([Actions on D1](../language/05-data.md#actions-on-d1)). A few have no
SQLite form Jadpo writes yet, such as ordering by an enum's declared
order. `jadpo check` works out every statement a D1 store's queries and
writes send once the project has no other error, and refuses the query
or the write whose statement it can't translate, so the driver never
meets one at run time.

Jadpo won't choose between moving the records to PostgreSQL and
changing what the query does: the first changes where the data lives,
and the second what the app does.

## What it looks like

A bakery keeps its recipes in D1 and lists them easiest first.

```jadpo check project=e-d1-unsupported file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.d1
        }
    }
}
```

```jadpo check project=e-d1-unsupported file=domains/recipes/types/difficulty.jadpo hidden
/// How hard a recipe is, easiest first.
type Difficulty = Enum {
    easy
    medium
    hard
}
```

```jadpo check project=e-d1-unsupported file=domains/recipes/entities/recipe.jadpo hidden migrate=initial
use recipes/types { Difficulty }

/// A recipe a bakery shares.
entity Recipe {
    id: Uuid
    title: Text {
        max_length: 200
    }
    difficulty: Difficulty

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=e-d1-unsupported file=domains/recipes/types/recipe_view.jadpo hidden
use recipes/entities { Recipe }

/// A recipe in a list.
type RecipeView = Output {
    pick: [Recipe.id, Recipe.title]
}
```

domains/recipes/queries/find_recipes.jadpo:

```jadpo check project=e-d1-unsupported file=domains/recipes/queries/find_recipes.jadpo expect=data.d1_unsupported
use recipes/entities { Recipe }
use recipes/types { RecipeView }

/// The recipes, easiest first.
query find_recipes() -> List<RecipeView> {
    from: Recipe
    order: [Recipe.difficulty asc, Recipe.id asc]
    limit: 20
}
```

```text output
error: `find_recipes` reads the D1 store `main` with a statement SQLite can't run
 --> domains/recipes/queries/find_recipes.jadpo:5:1
  |
5 | query find_recipes() -> List<RecipeView> {
  | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ the query
  reason: A D1 store runs the statements a PostgreSQL store runs, translated to SQLite, and the function `array_position` has no SQLite form yet.
  next: Keep these records in a store with `driver: Driver.postgres`, or change `find_recipes` to do without it (human)
  rule: data.d1_unsupported
  help: https://jadpo.dev/docs/errors/data.d1_unsupported

check failed: 1 error, 5 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides where the recipes are kept, or the order a list shows them in.

## How to fix it

**If the records can live in PostgreSQL**, give them a store with
`driver: Driver.postgres`. **If the query can do without what SQLite
lacks**, change it: here, order by the title instead.

```jadpo fragment
    order: [Recipe.title asc, Recipe.id asc]
```

`jadpo sql find_recipes` shows the SQLite a D1 store's query sends.

## Related

- [Actions on D1](../language/05-data.md#actions-on-d1)
- [`jadpo sql`](../language/14-tooling.md#jadpo-sql)
