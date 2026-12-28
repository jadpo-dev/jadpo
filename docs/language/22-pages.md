---
title: Pages
area: 22
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Pages
<!-- topic: pages -->

An app can describe its web pages, and Jadpo draws them: its server makes
the finished HTML and sends it to the browser. You write what people see and
do. Jadpo takes the rest from the app, such as a record's stages, the
answers a route needs and the ways it can refuse.

Pages are optional. An app without them is a backend, and any website or
phone app can call it over HTTP ([HTTP](07-http.md)).

A page reads from and sends to the app's routes, and never names a query or
an action. So a route's sign-in, checks, limits and business logic apply to
a page as they do to every other caller.

Nothing on this page is built yet, so its examples are fragments
([What is built](#what-is-built)).

## Journeys
<!-- topic: journeys -->

A journey is one thing a person does from start to finish, such as placing an
order: the form they fill in, then the page where they follow what they
asked for. A record with stages
([Lifecycle](05-data.md#lifecycle)) has one page, which changes as the record
moves on.

Here a customer follows an order at a workshop's store.
`domains/orders/journeys/place_order.jadpo`:

```jadpo fragment
use orders/entities { Order }

/// A customer orders materials and collects them.
journey PlaceOrder {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}

    stages: Order.stage {
        placed: {
            waits_for: {
                store: 4h
            }
        }
        ready: {
            waits_for: {
                customer: 7d
            }
        }
        collected: {
            ends: Ending.goal
        }
        cancelled: {
            ends: Ending.stopped
        }
    }
}
```

| Line | What it does |
|---|---|
| `journey PlaceOrder {` | Names the journey. It is one file in its domain's `journeys/` folder. |
| `path: /orders/{order_id}` | The page's address. `{order_id}` is the order being followed. |
| `load: GET /api/orders/{order_id}` | The route the page reads. What the route returns is all the page can show. |
| `stages: Order.stage {` | The field that holds the record's stage. The page has one entry for each. |
| `waits_for: {` | Who the order waits for at this stage, and how long is normal. |
| `ends: Ending.goal` | The journey ends here, as the person hoped. `Ending.stopped` ends it another way. |

### What the compiler checks

- **The route exists and only reads.** `load:` names a `GET` route of the
  app, written as `jadpo routes` lists it, with the API's prefix.
- **The address gives the route what it needs.** Each `{name}` in `load:` is
  in `path:`.
- **Every stage is there.** The entity's stage field is an enum its lifecycle
  changes, and each of its values has an entry. A stage added to the app
  later is an error here until the page covers it.
- **Every stage says what happens next.** It has `waits_for:` or `ends:`, and
  never both. A stage a transition leads out of doesn't end the journey.
- **A page and a route never want one address.** One program may serve both,
  so give the API a prefix, as `/api` above
  ([APIs and versions](07-http.md#apis-and-versions)).

## What is built
<!-- topic: pages-built -->

A feature not built yet is `toolchain.not_built_yet` where it is written.

| Feature | Status |
|---|---|
| `journey`, its address, its route and its stages | Not built yet. |
| A journey's words, in each language | Not built yet. |
| A journey's form | Not built yet. |
| A journey's buttons | Not built yet. |
| Who may open a page, and who sees what | Not built yet. |
| Drawing pages | Not built yet: `jadpo dev` and `jadpo build` serve the app's routes only. |

### Errors

- [`journey.item_invalid`](../errors/journey.item_invalid.md)
- [`journey.path_invalid`](../errors/journey.path_invalid.md)
- [`journey.path_taken`](../errors/journey.path_taken.md)
- [`journey.route_invalid`](../errors/journey.route_invalid.md)
- [`journey.stage_missing`](../errors/journey.stage_missing.md)
- [`journey.stage_next_required`](../errors/journey.stage_next_required.md)
- [`journey.stages_invalid`](../errors/journey.stages_invalid.md)
