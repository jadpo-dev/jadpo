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

So far Jadpo draws a page's words and buttons, with no form or styling
([What is built](#what-is-built)).

## Journeys
<!-- topic: journeys -->

A journey is one thing a person does from start to finish, such as placing an
order: the form they fill in, then the page where they follow what they
asked for. A record with stages
([Lifecycle](05-data.md#lifecycle)) has one page, which changes as the record
moves on.

Here is a small store, where a customer orders something and collects it.
`app.jadpo` puts the API under `/api`, which leaves the plain addresses for
pages, and lists the languages they are read in, here one:

```jadpo check project=journey-store file=app.jadpo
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

An order has three stages, in `domains/orders/types/order_stage.jadpo`:

```jadpo check project=journey-store file=domains/orders/types/order_stage.jadpo
/// Where an order is.
type OrderStage = Enum {
    placed
    collected
    cancelled
}
```

Its lifecycle moves it between them, in
`domains/orders/entities/order.jadpo`:

```jadpo check project=journey-store file=domains/orders/entities/order.jadpo migrate=initial
use orders/types { OrderStage }

/// An order for collection.
entity Order {
    id: Uuid
    stage: OrderStage

    lifecycle: {
        initial: {
            stage: OrderStage.placed
        }
        transitions: {
            hand_over: {
                when: stage == OrderStage.placed
                set: {
                    stage: OrderStage.collected
                }
            }
            cancel: {
                when: stage == OrderStage.placed
                set: {
                    stage: OrderStage.cancelled
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

A route returns one order, in `domains/orders/routes/api_orders.jadpo`:

```jadpo check project=journey-store file=domains/orders/routes/api_orders.jadpo
use orders/entities { Order }
use orders/types { OrderView }
use orders/queries { find_order }

/// Orders.
routes ApiOrders {
    prefix: /api/orders

    /// One order.
    GET /{order_id: Order.id} {
        authentication: RouteAuthentication.none
        output: OrderView
        run: find_order(order_id)
    }
}
```

What it returns is in `domains/orders/types/order_view.jadpo`, and the query
it runs in `domains/orders/queries/find_order.jadpo`:

```jadpo check project=journey-store file=domains/orders/types/order_view.jadpo
use orders/types { OrderStage }

/// An order as its customer sees it.
type OrderView = Output {
    stage: OrderStage
}
```

```jadpo check project=journey-store file=domains/orders/queries/find_order.jadpo
use orders/entities { Order, OrderNotFound }
use orders/types { OrderView }

/// One order.
query find_order(order_id: Order.id) fails OrderNotFound -> OrderView {
    from: Order
    where: Order.id == order_id
    missing: OrderNotFound
}
```

The journey is the page the customer follows their order on.
`domains/orders/journeys/place_order.jadpo`:

```jadpo check project=journey-store file=domains/orders/journeys/place_order.jadpo
use orders/entities { Order }

/// A customer orders something and collects it.
journey PlaceOrder {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}

    stages: Order.stage {
        placed: {
            waits_for: {
                store: 4h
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

What the page says at each stage is in
`domains/orders/translations/en_gb.jadpo` ([Words](#words)), beside the
wording of the failure its route can answer with:

```jadpo check project=journey-store file=domains/orders/translations/en_gb.jadpo
translations {
    place_order: {
        stages: {
            placed: "We've got your order" {
                say: "We'll have it ready within a few hours."
            }
            collected: "All done" {
                say: "Thanks for coming in."
            }
            cancelled: "Cancelled" {
                say: "You don't need to do anything."
            }
        }
    }
    order_not_found: "We can't find that order."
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

## Forms
<!-- topic: journey-forms -->

A journey can start with a form, which makes the record its page then
follows. `form:` names the route the answers are sent to and the steps that
ask for them. Here someone books a repair and chooses who mends their
bicycle:

```jadpo fragment
journey FollowRepair {
    path: /repairs/{repair_id}
    load: GET /api/repairs/{repair_id}

    form: {
        on_submit: POST /api/repairs
        steps: {
            bicycle: {
                fields: [bicycle, note]
            }
            who: {
                fields: {
                    mechanic_id: {
                        from: GET /api/repairs/mechanics
                        name: MechanicView.name
                    }
                }
            }
        }
        if_refused: {
            MechanicBusy: {
                back_to: mechanic_id
            }
        }
    }
    ...
}
```

| Line | What it does |
|---|---|
| `on_submit: POST /api/repairs` | The route the answers are sent to. Its input says what they are. |
| `steps: {` | The form, a screen at a time, in this order. |
| `fields: [bicycle, note]` | The answers this step asks for, each a field of the route's input. |
| `from: GET /api/repairs/mechanics` | The route that lists the mechanics to choose from. |
| `name: MechanicView.name` | What each choice is called. `price:` and `left:` name the fields that say what one costs and how many are left. |
| `if_refused: {` | What to do when the route refuses the answers. |
| `back_to: mechanic_id` | Goes back to this answer, with the rest still filled in. |

A step with a choice in it writes `fields:` as a block, where a field with
nothing more to say is `bicycle: {}`. An enum needs no `from:`, since its
values are the choices, by the words the language files give them
([Enums with wording](10-configuration-and-time.md#enums-with-wording)). A list whose rows hold another record's id is a
basket: the person adds as many as they want.

### What the compiler checks in a form

- **Every answer the route needs is asked for once, and nothing else is.** A
  field that is optional or has a `default:` can be left out.
- **Nobody types another record's id.** A field that holds one says which
  route lists the choices.
- **Every refusal a person can put right goes back to an answer.** Those are
  the route's failures whose kind is `conflict`, `invalid_value`, `not_found`
  or `rejected`
  ([Failure kinds](04-failures.md#failure-kinds)).
- **Sending it opens the page.** The route returns what the page's address
  needs: a field with the placeholder's name, or the only one of its type.
- **Every value of an enum it asks for has words**, so nobody chooses between
  names from the code.
- **The form's address is free.** It is the page's `path:` up to its first
  placeholder: `/repairs` for `/repairs/{repair_id}`.

## Buttons
<!-- topic: journey-buttons -->

What can be done at a stage is in its `actions:`. Each entry is a button,
which calls one of the app's routes. Here a shop packs a parcel, then hands
it over:

```jadpo fragment
journey FollowParcel {
    ...
    stages: Parcel.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
            actions: {
                ready: {
                    on_press: POST /api/parcels/{parcel_id}/ready
                    needs: ParcelView.packed
                }
            }
        }
        ready: {
            waits_for: {
                customer: 2d
            }
            actions: {
                hand_over: {
                    on_press: POST /api/parcels/{parcel_id}/hand-over
                    button: Button.secondary
                    fields: [taken_by]
                }
            }
        }
        ...
    }
}
```

| Line | What it does |
|---|---|
| `ready: {` | Names the button. Its words are kept under this name. |
| `on_press: POST /api/parcels/{parcel_id}/ready` | The route a press calls. Its `{parcel_id}` comes from the page's address. |
| `needs: ParcelView.packed` | The button can't be pressed until this is true. It is a `Bool` the page's route returns. |
| `button: Button.secondary` | Draws it beside the main button. Left out, it is `Button.primary`. |
| `fields: [taken_by]` | What it asks before it calls the route, written as [a form's](#forms) are. |

`needs:` may also name a `Bool` of a list's rows, as in
`needs: OrderLineView.packed`. Then it has to be true for every row.

When only the app can tell that a press won't work, the button says which
failures to explain:

```jadpo fragment
if_refused: {
    ShopClosed: {}
}
```

The page then shows the failure's own words. With `back_to: taken_by` in the
block, it also goes back to that answer.

### What the compiler checks in a button

- **It can work at its stage.** The compiler follows the route to the
  transitions its action makes. If none of them can start from this stage,
  the button is refused.
- **Nobody is refused without warning.** Each failure of the route whose kind
  is `conflict`, `invalid_value` or `rejected` is in `if_refused:`, except one
  that `needs:` prevents.
- **Someone else being quicker needs nothing.** A failure given only by a
  transition's own `conflict:` means the record has moved on. The page says so,
  and shows its new stage.
- **It asks for what its route needs**, and for nothing else.

The compiler can't tell which failure `needs:` prevents, so it takes your word
for one.

## Leaving for another site
<!-- topic: leaving-for-another-site -->

A button can send someone to another site, such as one that takes payments,
and they come back to the same page. Here a shop holds a cake while its buyer
pays for it:

```jadpo fragment
journey BuyCake {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}

    stages: Order.stage {
        to_pay: {
            waits_for: {
                customer: 1h
            }
            actions: {
                pay: {
                    on_press: POST /api/orders/{order_id}/pay
                    leaves_for: OrderView.pay_at {
                        only: config.pay_site
                    }
                }
            }
        }
        paying: {
            waits_for: {
                customer: 1h
            }
            actions: {
                carry_on: {
                    leaves_for: OrderView.pay_at {
                        only: config.pay_site
                    }
                }
            }
        }
        ...
    }
}
```

| Line | What it does |
|---|---|
| `on_press: POST /api/orders/{order_id}/pay` | Calls the route first. Its action asks the payment site for a payment, and returns the address to pay at. |
| `leaves_for: OrderView.pay_at {` | Then sends the browser to that address, a `Url` in what the route returned. |
| `only: config.pay_site` | The one site the address may be on: a `Url` setting that isn't secret. |

`carry_on` has no `on_press:`, so it changes nothing. It leaves for the
address the page's own route returns, for someone who came back without
paying. Such a button takes no `fields:` or `if_refused:`, and everyone who
can open the page sees it.

- **It goes to that site and no other.** The address has to be `https://`, and
  its host and port have to be those of `only:`. The rest of the setting, such
  as a path, isn't compared. For anything else the page says "We can't open the
  other site just now.", and the server logs a fault. An `http://` address on
  this machine works in `jadpo dev` and `jadpo test`, for a stand-in.
- **An empty address goes nowhere.** When the field is `none`, the page opens
  again at the stage the order has reached.
- **The page never holds the address.** Jadpo reads it when the button is
  pressed, so an old tab can't lead to a payment for an order that has moved
  on.
- **It works with no JavaScript,** as every button does.

### Coming back

Give the payment site the page's own address to send people back to. Whatever
happened there, the page shows the stage the order is at.

- **Coming back doesn't mean they paid.** Anyone can open that address. Only
  the payment site's own signed message moves the order on
  ([Receiving from outside](11-integrations.md#receiving-from-outside)), and it still
  arrives when someone pays and closes the browser.
- **They are still signed in.** A browser leaves the session's cookie out when
  another site sends someone here, so the page opens itself once more and is
  then sent it. It needs no JavaScript.
- **They are often back before the message is.** Have a stage for it, as
  `paying` is here, and say in its words that you're waiting to hear.
- **Refused or given up** are stages too, or go back to `to_pay`, so the page
  offers to try again.
- **Pressing twice** calls the route once. Two tabs call it twice, so have the
  action return the payment already open, as this one does for an order that is
  `paying`. Payment sites also take a reference, such as the order's `id`, and
  open one payment for it.

### Putting back what nobody paid for

An order that holds stock has to let it go again if nobody pays.
[`later.run`](12-jobs-and-events.md#running-an-action-later-laterrun) does it,
asked for as the order is made:

```jadpo check project=pay-hold file=app.jadpo hidden
application {}
```

```jadpo check project=pay-hold file=domains/shop/types/cakes.jadpo hidden
/// How many cakes.
type Cakes = Int {
    min: 0
    max: 1000
}
```

```jadpo check project=pay-hold file=domains/shop/failures/sold_out.jadpo hidden
/// Every cake is sold or held.
type SoldOut = Failure {
    kind: FailureKind.conflict
    message: "That cake is sold out."
}
```

```jadpo check project=pay-hold file=domains/shop/failures/order_moved.jadpo hidden
/// The order has moved on.
type OrderMoved = Failure {
    kind: FailureKind.conflict
    message: "This order has already moved on."
}
```

```jadpo check project=pay-hold file=domains/shop/fixtures/one_cake.jadpo hidden
use shop/entities { Cake }
use shop/types { Cakes }

/// The last cake.
fixture one_cake() -> Cake {
    return Cake.create {
        set: {
            left: Cakes(1)
        }
    }
}
```

```jadpo check project=pay-hold file=domains/shop/types/order_stage.jadpo hidden
/// Where an order has got to.
type OrderStage = Enum {
    to_pay
    paid
    let_go
}
```

```jadpo check project=pay-hold file=domains/shop/entities/cake.jadpo hidden
use shop/types { Cakes }

/// A cake, and how many are left.
entity Cake {
    id: Uuid
    left: Cakes

    policy: {
        create: [Access.system]
        read: [Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=pay-hold file=domains/shop/entities/order.jadpo hidden
use shop/entities { Cake }
use shop/types { OrderStage }

/// One cake, held back until it is paid for or let go.
entity Order {
    id: Uuid
    cake_id: Cake.id {
        on_delete: OnDelete.restricted
    }
    stage: OrderStage

    lifecycle: {
        initial: {
            stage: OrderStage.to_pay
        }
        transitions: {
            take: {
                when: stage == OrderStage.to_pay
                set: {
                    stage: OrderStage.paid
                }
            }
            let_go: {
                when: stage == OrderStage.to_pay
                set: {
                    stage: OrderStage.let_go
                }
            }
        }
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
        update: [Access.system]
    }
}
```

`domains/shop/actions/place_order.jadpo`:

```jadpo check project=pay-hold file=domains/shop/actions/place_order.jadpo
use shop/entities { Cake, CakeNotFound, Order }
use shop/types { Cakes }
use shop/failures { SoldOut }
use shop/actions { let_go_order }

/// Holds a cake for an hour, for someone to pay for.
action place_order(cake_id: Cake.id) fails CakeNotFound, SoldOut -> Order {
    attempt Cake.update(cake_id) {
        set: {
            left: Cakes(Cake.left - 1) {
                min: SoldOut
            }
        }
    }
    var order: Order = attempt Order.create {
        set: {
            cake_id: cake_id
        }
    }
    later.run(after: 1h, key: order.id, run: let_go_order(order.id))
    return order
}
```

`domains/shop/actions/let_go_order.jadpo`:

```jadpo check project=pay-hold file=domains/shop/actions/let_go_order.jadpo
use shop/entities { Cake, CakeNotFound, Order, OrderNotFound }
use shop/types { Cakes, OrderStage }
use shop/failures { OrderMoved, SoldOut }

/// Puts a cake nobody paid for back on sale.
action let_go_order(order_id: Order.id) fails CakeNotFound, OrderMoved, OrderNotFound, SoldOut {
    var order: Order = attempt Order.get(order_id)
    if (order.stage == OrderStage.to_pay) {
        attempt Order.let_go(order) {
            conflict: {
                Order.let_go: OrderMoved
            }
        }
        attempt Cake.update(order.cake_id) {
            set: {
                left: Cakes(Cake.left + 1) {
                    max: SoldOut
                }
            }
        }
    }
}
```

`domains/shop/actions/keep_taken.jadpo`:

```jadpo check project=pay-hold file=domains/shop/actions/keep_taken.jadpo migrate=initial
use shop/entities { Order, OrderNotFound }
use shop/failures { OrderMoved }

/// The money came, so the cake is theirs.
action keep_taken(order_id: Order.id) fails OrderMoved, OrderNotFound {
    attempt Order.take(order_id) {
        conflict: {
            Order.take: OrderMoved
        }
    }
    later.cancel(order_id)
}
```

`domains/shop/actions/place_order.test.jadpo`:

```jadpo check project=pay-hold file=domains/shop/actions/place_order.test.jadpo
use shop/entities { Cake, Order }
use shop/types { OrderStage }
use shop/actions { keep_taken }
use shop/fixtures { one_cake }

test "a cake nobody pays for goes back on sale after an hour" {
    clock: "2026-12-25T18:00:00Z"
    var cake: Cake = one_cake()
    var unpaid: Order = attempt place_order(cake.id)
    clock.advance(59m)
    var while_held: Cake = attempt Cake.get(cake.id)
    assert while_held.left == 0
    clock.advance(1m)
    var after_hour: Cake = attempt Cake.get(cake.id)
    assert after_hour.left == 1
    var let_go: Order = attempt Order.get(unpaid.id)
    assert let_go.stage == OrderStage.let_go
}

test "a cake someone paid for stays theirs" {
    clock: "2026-12-25T18:00:00Z"
    var cake: Cake = one_cake()
    var unpaid: Order = attempt place_order(cake.id)
    attempt keep_taken(unpaid.id)
    clock.advance(2h)
    var sold: Cake = attempt Cake.get(cake.id)
    assert sold.left == 0
}
```

- `later.run(after: 1h, …)` lets the order go an hour after it was made.
- `let_go_order` puts the cake back only for an order nobody has paid for.
- `later.cancel(order_id)` withdraws that once the money comes.

Have the payment site close its own payment sooner than that, or someone could
pay for a cake you have already put back on sale.

## Who sees what
<!-- topic: journey-people -->

A page never says who may use it. That follows from the routes it uses and
the app's policy ([Grants](09-policy.md#grants)):

- **Signing in.** If the route in `load:` needs someone signed in, the page
  asks them to sign in first ([Signing in from a
  page](#signing-in-from-a-page)).
- **Opening the page.** Whoever policy lets read the record can open it.
- **Buttons.** Each person sees only the buttons their part in the record or
  their role lets them use. The route still checks every press.

One page can serve several kinds of people. Here someone claims money back,
their manager approves it and finance pays it:

```jadpo fragment
journey ClaimMoney {
    path: /claims/{claim_id}
    load: GET /api/claims/{claim_id}
    made_for: Claim.claimant_id

    stages: Claim.stage {
        submitted: {
            waits_for: {
                Claim.manager_id: 2d
            }
            actions: {
                approve: {
                    on_press: POST /api/claims/{claim_id}/approve
                }
                withdraw: {
                    on_press: POST /api/claims/{claim_id}/withdraw
                    button: Button.secondary
                }
            }
        }
        approved: {
            waits_for: {
                FinanceRole.payer: 5d
            }
            ...
        }
        ...
    }
}
```

| Line | What it does |
|---|---|
| `made_for: Claim.claimant_id` | The page's words speak to the person this field names. |
| `Claim.manager_id: 2d` | The claim waits for the person this field names, usually for two days. |
| `FinanceRole.payer: 5d` | It waits for anyone with this role. |

A person is named as policy names them: a field of the record that refers to a
user, or a role. A plain name, such as `customer: 2d`, is for someone who does
their part somewhere else.

`only: [FinanceRole.payer]` keeps a page to people with a role. It can leave
people out and never lets more in.

### What the compiler checks about people

- **It knows whom the words are for.** Once policy lets several kinds of
  people open the page, `made_for:` is needed.
- **Everyone reads words that are true for them.** The person a stage waits
  for has words of their own, and so does everyone else
  ([Words](#words)).
- **Whoever a stage waits for can do it there.** Someone named as policy names
  them can open the page and has a button that moves the record on.
- **Every button is for somebody.** One that nobody who opens the page may use
  is refused.

What depends on another record can't be told from the page, so it isn't
refused here.

## Words
<!-- topic: journey-words -->

A journey holds no words. What its page says is in its domain's language
files ([Translations as messages](10-configuration-and-time.md#translations-as-messages)),
under the journey's name in lower_snake_case, nested as the journey is:

```jadpo fragment
translations {
    place_order: {
        stages: {
            placed: "We've got your order" {
                say: "We'll have it ready within a few hours."
            }
            ...
        }
    }
}
```

| Line | What it does |
|---|---|
| `place_order: {` | Words the journey `PlaceOrder`. |
| `stages: {` | What the page says at each of its stages. |
| `placed: "We've got your order" {` | The page's title while the order is `placed`. The block after it holds what goes under the title. |
| `say: "We'll have it ready within a few hours."` | The text under the title. |

A form's words are under `form:`, beside `stages:`:

```jadpo fragment
form: {
    steps: {
        who: "Who should mend it?" {
            say: "They all know their bicycles."
            fields: {
                mechanic_id: "Mechanic" {
                    hint: "You can change this later."
                    none: "Nobody is free this week."
                }
            }
        }
        ...
    }
    check: "Check your booking" {
        send: "Book it"
    }
}
```

| Words | What they are | Needed |
|---|---|---|
| a step's own, and its `say:` | What the step asks, and the text under it. | `say:` is optional |
| a field's own, and its `hint:` | What the answer is called, and help with it. | `hint:` is optional |
| `none:` | What a choice says when there is nothing to choose, or a basket when it is empty. | yes, with `from:` |
| `add:`, `count:`, `remove:` | A basket's buttons, and what the number of one is called. | yes, in a basket |
| `total:` | What the price of them all is called. | yes, in a basket with `price:` |
| `left: { some: none: short: }` | How many are left, that none are, and in a basket, that too few are. | yes, with `left:` |
| `check:` and its `send:` | The title where the answers are checked, and the button that sends them. | yes |

A choice's words may write what its route returns for it, as in
`add: "Add {name}"`. The rest of a form's words can't write any value,
because nothing has been sent yet.

A button's words are under its stage:

```jadpo fragment
packing: "Being packed" {
    actions: {
        ready: "Ready to collect" {
            needs: "Pack everything first."
        }
    }
}
```

| Words | What they are | Needed |
|---|---|---|
| a button's own | What the button says. | yes |
| `needs:` | Why it can't be pressed yet. | yes, with `needs:` |
| `fields:` | What it asks, as in a form. | yes, with `fields:` |

On a page with `made_for:`, a stage's own words speak to that person. What
the others read is under `seen_by:`, by the last part of their name:

```jadpo fragment
submitted: "Waiting for your manager" {
    say: "You can take it back until they decide."
    seen_by: {
        manager_id: "Can you approve this?"
        others: "Waiting for a manager"
    }
}
```

| Words | What they are | Needed |
|---|---|---|
| `manager_id:` | What the person this stage waits for reads. | yes |
| `others:` | What everyone else reads. | yes, when there is anyone else |
| anyone else's name | What they read instead of `others:`. | no |

Each can have a `say:` of its own.

- **Every stage has a title in every language.** That is each supported
  locale that isn't [in progress](10-configuration-and-time.md#locales-in-progress).
- **`say:` is optional**, and once one language has it for a stage, every
  language does.
- **A wording may write what the route returns.** `{field}` is a field of the
  route's output that is text, a number, an amount of money or a percentage
  ([Messages](10-configuration-and-time.md#messages) says how each is
  written).
- **They are translations like any other.** A translation made from words
  that have since changed is found, and
  [a translation service](10-configuration-and-time.md#exchanging-translations-with-a-service)
  is sent each one, as `orders.place_order.stages.placed` and
  `orders.place_order.stages.placed.say`.

## Drawing pages
<!-- topic: drawing-pages -->

A page is served at its `path:` by whatever serves the app's routes:
`jadpo dev`, a native deployable or a Worker. A deployable that serves the
API holding the page's `load:` route serves the page too.

When someone opens a page, Jadpo:

1. runs the route in `load:` as that person, with its sign-in, checks and
   rate limits
2. finds the stage the record is at in what the route answered
3. tells which of the page's people this is, by reading the record under the
   policy grants that name each of them
4. sends finished HTML, in the language the browser asks for among those the
   app supports.

A page never holds anything its route wouldn't send that person. It needs no
JavaScript.

If someone is several of a page's people, whoever the stage waits for comes
first, then `made_for:`, then anyone with words of their own.

**When the route refuses,** the page has the route's status and says what the
language files say for that failure
([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)).
Jadpo fills in the failure's fields itself. A time with no zone of its own is
shown in UTC, and says so. Someone `only:` leaves out gets 403
`not_permitted`.

**What every page is sent with:**

| Header | What it does |
|---|---|
| `Cache-Control: no-store` | No cache keeps a page, which may show one person's record. |
| `Content-Security-Policy` | No script runs, no style but Jadpo's is used, nothing loads from another site, a button leads only to this site or the one its `only:` names, and no other site can put the page in a frame. |
| `X-Content-Type-Options: nosniff` | A browser reads the page only as HTML. |
| `Referrer-Policy: same-origin` | Another site isn't told the page's address. |

Text from a record is always shown as text, never read as HTML.

## Pressing a button
<!-- topic: pressing-buttons -->

Each button is a small form sent to the page's own address, so it works with no
JavaScript. Jadpo calls the button's route as that person, with every check the
route makes of any caller, then opens the page again at its new stage.

- **Another site can't press it.** A press has to come from a page of this
  site, whose address is the browser session's `origin:` or, without one, the
  server's own. Anything else gets 403 `not_permitted`.
- **Pressing twice does it once.** Each button drawn has its own
  [idempotency key](07-http.md#idempotent-writes).
- **A refusal is shown on the page,** above the record's stage as it is now,
  with the failure's own words and status.
- **A button that has to wait** is drawn but can't be pressed, with the words
  of its `needs:`.

- **What a button asks for** is above it, and a mistake is shown beside the
  answer it is about, with everything typed still there.

## Filling in a form
<!-- topic: filling-in-forms -->

A form has an address of its own, the page's `path:` up to its first
placeholder. `/repairs/{repair_id}` has its form at `/repairs`. It shows one
step at a time, then every answer to look over, and works with no JavaScript.

| When someone | What happens |
|---|---|
| goes on to the next step | Each answer is checked by the rules of its type. A mistake is shown beside its answer. |
| goes back | Nothing has to be put right first, and nothing typed is lost. |
| has answered every step | They see all their answers, each with a button to change it, and the button that sends them. |
| changes one of those | They come straight back to their answers. |
| sends it | Jadpo calls the route of `on_submit:` as that person, and opens the page of the record it made. |

If the route refuses with a failure under `if_refused:`, the form goes back to
that answer and shows the failure's words beside it. Any other refusal is shown
above the answers, which are all kept, so it can be sent again. Sending twice
does it once.

What each answer's type is asked with:

| Type | What someone sees |
|---|---|
| `Text` | A line, or a box of several lines when its `max_length:` is over 200 |
| `Int`, `Decimal` | A line, with a phone's number keys |
| `Email`, `Url` | A line, with a phone's keys for one |
| `CalendarDate` | The browser's date picker |
| `Bool` | Yes or no |
| an enum | Its values to choose from |
| another record's id | What `from:` lists, with its price and how many are left. One with none left can't be chosen. |

Seven choices or fewer are all shown, and more are a list that opens. When
`from:` returns a page of results, only its first page can be chosen from.

- **Nothing is kept on the server until it is sent.** Answers go to the browser
  and back with each step, so closing the page forgets them, and none is in the
  page's address.
- **A route that needs someone signed in** asks them as soon as its form is
  opened, not when it is sent ([Signing in from a
  page](#signing-in-from-a-page)).
- **Another site can't send it,** as it can't press a button.
- **Jadpo's own words**, such as "Continue" and "Enter an answer.", are shipped
  in `en_gb` and `en_us`. You word them for any other locale, or reword them,
  under `jadpo: { }`
  ([Jadpo's and packages' text](10-configuration-and-time.md#jadpos-and-packages-text)).

A form that asks for anything else, a list or a basket among them, isn't drawn
yet, nor is a button that does: the page is drawn without it.

## Signing in from a page
<!-- topic: signing-in-from-a-page -->

When a page or a form needs someone signed in and nobody is, Jadpo sends them
to a sign-in page, then back to where they were. There is nothing to write:
the page offers what `sign_in:` in `authentication.jadpo` names
([Ways to sign in](08-identity.md#ways-to-sign-in)).

| `sign_in:` has | The sign-in page at `/sign-in` shows |
|---|---|
| `magic_link:` | A box for their email address, then one for the code in the email. The email's link works too. |
| `providers:` | A button for each, such as "Continue with Google" |
| only `passkey:` | Nothing: there is no sign-in page, since a passkey needs JavaScript. The page answers 401. |

With `generate_routes: false`, an app writes its own sign-in routes, and so its
own sign-in page.

- **The email's link** opens a page with one button, "Sign in". Opening the
  link doesn't sign anyone in, because some mail services open every link to
  check it.
- **It only goes back to this site.** An address on another site is ignored,
  and they go to `/`.
- **It never says whether an address has an account.** The page says the same
  for every address.
- **Every limit is the sign-in routes' own,** since the page calls them as your
  own frontend would.
- **If a session ends** while a page is open, pressing a button asks them to
  sign in and doesn't press it. Sending a form shows that they need to sign in,
  and the browser's back button returns to their answers.
- **Your own sign-in page is used instead** if one of the app's routes or
  journeys is at `/sign-in`, or at the path in `magic_link:`'s `link:`. It gets
  the address to go back to as `?return_to=`.

The words come in `en_gb` and `en_us`, and you change them as you do [a form's
own](#filling-in-a-form).

## How pages look
<!-- topic: how-pages-look -->

Every page comes styled, with nothing to set up: one column that fits a phone
or a desktop, a green main button, and light or dark as the reader's device
asks.

- **It is sent inside the page,** about 2 KB compressed, so a first visit
  waits for nothing else before it is drawn. The page's policy lets in that
  style and no other.
- **Its typeface, Hanken Grotesk, is served by your app,** never a font
  service: 62 KB, which a browser fetches once and keeps. The device's own is
  shown until it arrives, and for an alphabet it doesn't have.
- **Colour is never the only sign.** A mistake has an icon and words, and is
  beside the answer it is about.
- **Text can be made larger** in the browser, and everything grows with it.
- **Someone who asks their device for less motion** sees none.

### Your brand colour

Give the app its brand colour in `app.jadpo`, and its pages' main buttons,
links and chosen options take it, light and dark:

```jadpo check project=brand-colour file=app.jadpo
application {
    theme: {
        brand: "#c8324f"
    }
}
```

Jadpo works out the other shades from it: the button pointed at, the text on
it, and a link on a dark page. It uses your colour as it is wherever it can
be read. Where it can't, Jadpo makes it only as much darker or lighter as it
takes to reach the contrast WCAG AA asks of text, and keeps its hue. A pale
colour, such as a yellow, keeps its shade and gets dark text.

Anything but `#` and six digits is
[`theme.settings_invalid`](../errors/theme.settings_invalid.md). A mistake
stays red whatever the brand, so a red brand's buttons look much like errors;
the icon and the words still tell them apart.

### Your own colours and sizes

Jadpo's design has the names below, and an app adds its own in `theme:`:

```jadpo check project=app-css file=app.jadpo
application {
    theme: {
        brand: "#1f5fd1"
        colours: {
            sale: {
                light: "#b3261e"
                dark: "#ff9a9a"
            }
        }
        sizes: {
            poster: 320
        }
    }
}
```

- **A colour has two shades,** for a light page and a dark one.
- **A size is in pixels** at the browser's usual text size, and grows with the
  text when a reader makes that larger.
- **A name is written `on_offer` here and `--on-offer` in CSS.** It can't be one
  of Jadpo's.

| Jadpo's colours | For |
|---|---|
| `--brand`, `--on-brand`, `--brand-hover` | The main button, the text on it, and the button pointed at |
| `--mark` | A link, and a chosen option |
| `--page`, `--panel` | Behind everything, and behind a quiet part |
| `--text`, `--muted` | Words, and quieter words |
| `--line`, `--edge` | A line between things, and the edge of a box to type in |
| `--second`, `--second-hover` | Any other button |
| `--error`, `--error-soft` | A mistake, and behind one |

Jadpo's sizes are `--size-4`, `--size-8`, `--size-12`, `--size-14`,
`--size-16`, `--size-24`, `--size-32`, `--size-48` and `--size-64`, each named
by its pixels, and `--corner`, how round a corner is.

### Your own CSS

Write `app.css` beside `app.jadpo`. It is ordinary CSS, for every page the app
has. Here the store's main button is black, or white on a dark page, and an
order's page has a larger heading:

```jadpo check project=journey-store file=app.css
.primary {
    background: var(--text);
    color: var(--page);
}

.page-place-order h1 {
    font-size: var(--size-48);
    max-width: 20ch;
}
```

Your CSS always wins over Jadpo's, whatever the selectors. It is sent inside
the page with its comments left out.

**What you can style:** any element, such as `h1` and `main`, and these
classes, which stay the same from release to release:

| Class | What it is |
|---|---|
| `.page-<journey>` | Every page of one journey: `PlaceOrder` is `.page-place-order`. Jadpo's sign-in page is `.page-sign-in`. |
| `.buttons` | The row of a page's buttons |
| `.primary`, `.secondary`, `.quiet` | A main button, one beside it, and one that goes back |
| `.link` | A button that looks like a link |
| `.needs` | Why a button can't be pressed yet |
| `.step` | "Step 1 of 3" |
| `.field`, `.label`, `.hint` | One question, its label and its hint |
| `.choices`, `.choice`, `.price`, `.left`, `.none` | What there is to choose from, one of them, its price, how many are left, and that there are none |
| `.wrong`, `.refused` | A mistake beside its answer, and a refusal above the page |
| `.answers` | Every answer, before it is sent |

**What `jadpo check` refuses:**

- **A colour or a fixed size written out,** such as `#ff0000`, `red` or `13px`:
  [`theme.value_raw`](../errors/theme.value_raw.md) names the closest you have.
  Everything else is yours to write: `inherit`, `50%`, `60ch`, `1.4`, `0`, a line
  up to `3px` wide, and the widths in `@media ( )`.
- **What would quietly do nothing,** such as a misspelt class or name, or a
  block that is never closed:
  [`theme.css_invalid`](../errors/theme.css_invalid.md).
- **Anything loaded from another site,** which a page's policy would stop. A
  picture can come from one of the app's own routes, `url(/...)`.

For a size or colour you need only once, name it in `theme:` and use the name.

You can't replace a part of the page with one of your own yet.

## What is built
<!-- topic: pages-built -->

A feature not built yet is `toolchain.not_built_yet` where it is written.

| Feature | Status |
|---|---|
| `journey`, its address, its route and its stages | Built, and drawn. |
| A journey's words, in each language | Built, and drawn. |
| A journey's form | Built, and drawn, except one with a list or a basket. |
| A journey's buttons | Built, and drawn. |
| A button that leaves for another site, `leaves_for:` | Built. |
| Who may open a page, and who sees what | Built, and drawn. |
| Drawing a page's words, buttons and form | Built, in `jadpo dev`, native deployables and Workers. |
| Asking someone to sign in, then bringing them back | Built, by an email or a provider. With passkeys alone, a page answers 401. |
| Drawing lists and baskets | Not built yet: a form or a button that asks for one isn't drawn. |
| Jadpo's own look | Built. |
| An app's own brand colour, `theme: { brand: }` | Built. |
| An app's own colours and sizes, and `app.css` | Built. |
| Replacing a part of a page, and keeping a look until you choose the new one | Not built yet. |

### Errors

- [`journey.button_invalid`](../errors/journey.button_invalid.md)
- [`journey.button_refusal`](../errors/journey.button_refusal.md)
- [`journey.button_stage`](../errors/journey.button_stage.md)
- [`journey.button_unusable`](../errors/journey.button_unusable.md)
- [`journey.form_choices_required`](../errors/journey.form_choices_required.md)
- [`journey.form_field_missing`](../errors/journey.form_field_missing.md)
- [`journey.form_invalid`](../errors/journey.form_invalid.md)
- [`journey.form_refusal`](../errors/journey.form_refusal.md)
- [`journey.item_invalid`](../errors/journey.item_invalid.md)
- [`journey.leave_address_invalid`](../errors/journey.leave_address_invalid.md)
- [`journey.leave_site_required`](../errors/journey.leave_site_required.md)
- [`journey.only_invalid`](../errors/journey.only_invalid.md)
- [`journey.path_invalid`](../errors/journey.path_invalid.md)
- [`journey.path_taken`](../errors/journey.path_taken.md)
- [`journey.person_invalid`](../errors/journey.person_invalid.md)
- [`journey.route_invalid`](../errors/journey.route_invalid.md)
- [`journey.stage_missing`](../errors/journey.stage_missing.md)
- [`journey.stage_next_required`](../errors/journey.stage_next_required.md)
- [`journey.stages_invalid`](../errors/journey.stages_invalid.md)
- [`theme.css_invalid`](../errors/theme.css_invalid.md)
- [`theme.settings_invalid`](../errors/theme.settings_invalid.md)
- [`theme.value_raw`](../errors/theme.value_raw.md)
