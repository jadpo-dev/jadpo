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

Some parts aren't built yet ([What is built](#what-is-built)).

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
| `name: MechanicView.name` | What each choice is called: text, a number, money, a date, or an enum with words. `price:` and `left:` name the fields that say what one costs and how many are left, and `photo:` one that holds [a picture](#photos). `component:` draws them [your own way](#drawing-a-question-yourself). |
| `if_refused: {` | What to do when the route refuses the answers. |
| `back_to: mechanic_id` | Goes back to this answer, with the rest still filled in. |

A step with a choice in it writes `fields:` as a block, where a field with
nothing more to say is `bicycle: {}`. An enum needs no `from:`, since its
values are the choices, by the words the language files give them
([Enums with wording](10-configuration-and-time.md#enums-with-wording)).

Choices whose names are all 12 characters or fewer, such as sizes, are small
buttons side by side, with `left:` underneath and any photo above. With a longer
name or a `price:`, they are a list, one under another.

An answer can be several things:

| The field's type | What the page shows |
|---|---|
| `List` or `Set` of an enum | A box to tick for each value. |
| `List` or `Set` of a record's id | A box to tick for each choice `from:` lists. |
| `List` of a type with a record's id and one `Int` | A basket: what `from:` lists, each with a button that adds it, how many of each, and with `price:`, what they come to. |

A basket's rows look like this:

```jadpo fragment
type LineInput = Input {
    product_id: Product.id
    count: Int {
        min: 1
        max: 12
    }
}
```

At least one thing has to be added, unless the field is optional. With `left:`,
nobody goes on with more than there are.

A button's `fields:` can have a basket too. Adding to it, or taking something
out, only draws the page again. The route is called once the button itself is
pressed.

### Choices that depend on an earlier answer

What someone can choose may depend on what they chose before, as the sizes of
a coat depend on its colour. Put the earlier answer in the address of `from:`,
by its field's name:

```jadpo fragment
journey GetCoat {
    ...
    form: {
        on_submit: POST /api/coats/purchases
        steps: {
            colour: {
                fields: {
                    dye_id: {
                        from: GET /api/coats/dyes
                        name: DyeView.name
                    }
                }
            }
            size: {
                fields: {
                    cut_id: {
                        from: GET /api/coats/dyes/{dye_id}/cuts
                        name: CutView.name
                        left: CutView.in_stock
                    }
                }
            }
        }
        ...
    }
    ...
}
```

| Line | What it does |
|---|---|
| `dye_id: {` | Asks which colour, in the first step. |
| `from: GET /api/coats/dyes/{dye_id}/cuts` | Lists the sizes of the colour they chose. |

The earlier answer has to be from an earlier step, since a step is drawn whole
before anyone answers it. A button has no steps, and [asks a bit at a
time](#choosing-before-a-press) instead.

### A price that may change before they pay

`agrees_to:` shows someone what they agree to as they look over their answers,
such as a price, and sends it with them. The route can then refuse it when it
is out of date, so nobody pays a price they were never shown:

```jadpo fragment
journey GetCoat {
    ...
    form: {
        on_submit: POST /api/coats/purchases
        steps: {
            ...
        }
        agrees_to: {
            cost: {
                from: GET /api/coats/cuts/{cut_id}/cost
                name: CostView.cost
            }
        }
        if_refused: {
            CostChanged: {
                back_to: check
            }
        }
    }
    ...
}
```

| Line | What it does |
|---|---|
| `agrees_to: {` | What they are shown and agree to by sending the form. |
| `cost: {` | The field of the route's input it is sent as. No step asks for it. |
| `from: GET /api/coats/cuts/{cut_id}/cost` | The route that gives it, which can use any of their answers. |
| `name: CostView.cost` | The field of that route's output to show. |
| `back_to: check` | Goes back to their answers, which show the new price to agree to. |

An answer fills the placeholder of its name in the route's path, or the field
of its name in the route's `input:`. An enum can't be in a path, so a route
whose price depends on one takes it in its `input:`.

Jadpo sends what was shown and never decides whether it still holds. That is
the action's to do, by comparing it with the price now:

```jadpo fragment
var agreed_cost: Money = input.cost
var current_cost: Money = show_cost(input.cut_id).cost
if (agreed_cost != current_cost) {
    reject CostChanged
}
```

What someone sends can be changed on its way, so an action never charges
`input.cost` without this comparison.

### Showing what they are about to send

`check:` lists what goes with their answers as they look them over, such as
what is in their basket:

```jadpo fragment
journey BuyClothes {
    ...
    form: {
        on_submit: POST /api/baskets/{basket_id}/buy
        steps: {
            ...
        }
        check: {
            load: GET /api/baskets/{basket_id}
            rows: BasketView.lines
            each: {
                photo: LineView.photo
                show: [how_many, price]
            }
        }
    }
    ...
}
```

`load:` is a route that returns the list, or a record that holds it, which
`rows:` then names. Its path can use their answers and what the browser
[keeps](#kept-between-visits). `each:` takes the `photo:` and `show:` of [a
list's rows](#general-pages). It takes no `goes_to:` and no `actions:`, since
going to another page would lose what they typed.

The words go beside `send:`:

```jadpo fragment
translations {
    buy_clothes: {
        form: {
            check: "Is this right?" {
                each: "{name}, {size}" {
                    show: {
                        how_many: "How many"
                        price: "Price"
                    }
                }
                none: "Your basket is empty"
                send: "Buy now"
            }
        }
    }
}
```

What is listed is read again each time the page is shown, and isn't sent. When
someone must be told that it changed, use `agrees_to:` too.

### What the compiler checks in a form

- **Every answer the route needs is asked for once, and nothing else is.** A
  field that is optional or has a `default:` can be left out.
- **Nobody types another record's id.** A field that holds one says which
  route lists the choices.
- **Every refusal a person can put right goes back to an answer.** Those are
  the route's failures whose kind is `conflict`, `invalid_value`, `not_found`
  or `rejected`
  ([Failure kinds](04-failures.md#failure-kinds)).
- **A choice depends only on an answer that is there.** The placeholder in its
  `from:` is a field of the same type that an earlier step asks for and that
  can't be left out, or something the browser
  [keeps](#kept-between-visits). When both have the name, the answer is used.
- **An answer suits what `shown_as:` says,** and `up_to:` names the next answer,
  of the same type
  ([Sliders, stars and codes](#sliders-stars-and-codes)).
- **What someone agrees to can be read and sent.** It is text, a number, money
  or a date that is never empty, and the route takes the same type.
- **`back_to: check` shows something new,** so the form has `agrees_to:` or
  `check:`.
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

An answer can start as what the record has already, so someone changes it rather
than typing it again:

```jadpo fragment
fields: {
    how_many: {
        starts_as: BasketLineView.how_many
    }
}
```

`starts_as:` names a field of what the page's route returns or, for a button on
a row, of the row. A field with choices has it beside its `from:`, and can
[start with the first of them](#starting-with-the-first) instead.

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
- **Its choices can be listed.** Each placeholder in a `from:` is one of the
  page's address, an answer the button asks for earlier and that can't be left
  out, or something [kept between visits](#kept-between-visits).

The compiler can't tell which failure `needs:` prevents, so it takes your word
for one.

## Asking first
<!-- topic: asking-first -->

A button can ask before it does anything. `dialog:` opens a panel over the page
with what the button is about to do, whatever it has to ask, and a way out:

```jadpo fragment
page ShowOrder {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}
    actions: {
        cancel: {
            on_press: POST /api/orders/{order_id}/cancel
            button: Button.destructive
            dialog: Dialog.center
        }
        change: {
            on_press: POST /api/orders/{order_id}/change
            button: Button.secondary
            dialog: Dialog.side
            fields: [deliver_to, note]
        }
    }
}
```

| Line | What it does |
|---|---|
| `button: Button.destructive` | Draws the button in red, for one that deletes or cancels. |
| `dialog: Dialog.center` | Asks in the middle of the page, for a short question such as "Cancel this order?" |
| `dialog: Dialog.side` | Asks in a panel at the side, for a longer form that leaves the page in sight. |

On a phone both come up from the bottom. Their words are the button's:

```jadpo fragment
actions: {
    cancel: "Cancel the order" {
        dialog: "Cancel your order for {total}?" {
            say: "We'll send your money back today."
        }
    }
    change: "Change it" {
        dialog: "Change your order"
        fields: {
            deliver_to: "Deliver to"
            note: "Anything we should know"
        }
    }
}
```

- **The button inside says what the first one did,** beside "Go back", which
  changes nothing. So do Escape and a press outside the dialog. What someone had
  typed is there if they open it again.
- **It stays open until the server has answered.** When a press is refused, it
  says why in the dialog, with what was typed.
- **A row's button can have one,** and its title can name the row: "Remove
  {name}?"
- **It keeps the keyboard and a screen reader inside it** while it is open, and
  puts them back on the button they left.
- **It opens without JavaScript** in browsers from 2026 on. In an older one,
  [Jadpo's script](#pages-with-a-script) opens it. The script is also what lets a
  press outside close it in Safari.

`dialog:` can't be with `keep_offline: true`, whose press may wait minutes for
its answer. A link never has `Button.destructive`, since it only opens a page.

Ask first when someone could lose something. When a press is easily undone, let
it happen: people stop reading a question they are always asked.

## Saying that it worked
<!-- topic: saying-it-worked -->

After a press, whoever pressed the button wants to know that it worked. A button
says so with `done:`, among its words:

```jadpo fragment
translations {
    show_mug: "{name}" {
        actions: {
            add: "Add to basket" {
                done: "Added to your basket"
            }
        }
    }
}
```

- **It is said on the page that comes next,** whether that is the same page or
  the one the button `goes_to:`. It is at the bottom of the screen for eight
  seconds, stays while a pointer is over it, and is read out by a screen reader.
- **It is said once,** with or without a script. A page loaded again doesn't
  repeat it.
- **It is optional.** With no `done:`, the page that comes next is the answer. A
  button that is refused says [why](#buttons) instead.
- **It writes no fields,** so it is the same for every press of the button.
- **A button that `leaves_for:` another site has none,** nor do the buttons in a
  [header](#a-header-and-footer).

### While it is being done

Nothing here needs a word of yours:

- **A button being pressed** shows the browser's own sign that a page is on its
  way. On a page that [updates by itself](#pages-that-update-by-themselves) or
  [keeps presses](#pressing-with-no-connection), which stays where it is, the
  button shows a small turning ring instead and can't be pressed again. After a
  second the page also says "Sending".
- **A form of several steps** has a bar under "Step 2 of 3" that fills up.
- **A page is never shown half loaded.** Jadpo sends it with everything in it, so
  there are no grey shapes to wait behind.

### Telling everyone something

A line above the site's name, on every page, is `notice:` among the
[site's words](#a-header-and-footer):

```jadpo fragment
translations {
    site: "Mug Shop" {
        notice: "Free delivery on orders over £40"
    }
}
```

Take the word out and the line goes.

To say several things, or to lead somewhere, list them in `site:` instead, each
with the page that says more:

```jadpo fragment
application {
    site: {
        notices: {
            delivery: /delivery
            sale: /mugs
        }
    }
}
```

Their words are under `notices:`, where `notice:` was. Two or more take turns, six
seconds each, and there are at most four.

- **They wait** while someone points at one or reaches it from a keyboard, and
  the button beside them stops them for good. `page_notices_stop` is what a
  screen reader calls it.
- **For someone whose device asks for less movement,** they are all there at
  once.
- **Say anything that matters elsewhere too.** Someone may leave before its turn.

### Asking about cookies

A page of Jadpo's asks nobody about cookies, because the ones it sets are only
those it can't work without: who is signed in, what a browser
[keeps between visits](#kept-between-visits), and which button was just pressed.
None follows anyone from one site to another. If a component of yours keeps
something else on someone's device, you may have to ask them first.

[Analytics](16-built-in-services.md#analytics) keeps nothing on anyone's device
either, and a browser that asks not to be tracked is only counted.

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
can open the page sees it. A row's button always needs its `on_press:`, since the
page's route says nothing of one row's address.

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
- **It works with no JavaScript,** as every button does. On a page with [Jadpo's
  script](#pages-with-a-script), the browser still sends this one itself.

### Coming back

Give the payment site the page's own address to send people back to. Whatever
happened there, the page shows the stage the order is at.

```jadpo fragment
var page: UrlPath = attempt UrlPath("/orders/" + text.from(order.id)) {
    invalid: AddressWrong
}
var way_back: Url = web.resolve(config.browser_origin, page)
```

`config.browser_origin` is the setting that `origin:` reads
([`browser_session`](08-identity.md#browser_session)), so the address is right
wherever the app runs. A path built from text could be refused, so `attempt`
needs a failure of kind `invalid_value` for it, and the button's `if_refused:`
names that failure. An order's `id` always fits, so nobody meets it.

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
| `photo:` | What a choice's picture shows. | yes, with `photo:` |
| `left: { some: none: short: }` | How many are left, that none are, and in a basket, that too few are. | yes, with `left:` |
| `agrees_to:` | What each thing they agree to is called, by its field: `agrees_to: { cost: "To pay" }`. | yes, with `agrees_to:` |
| `check:` and its `send:` | The title where the answers are checked, and the button that sends them. | yes |
| `each:` and `none:` in `check:` | What each row listed there is called, and what is said when there are none. | yes, with `check:` in the form |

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
  written), or an enum, which is written as the language files call its value:
  `Remove {name}, {colour}`. One that may be missing can't be written.
- **They are translations like any other.** A translation made from words
  that have since changed is found, and
  [a translation service](10-configuration-and-time.md#exchanging-translations-with-a-service)
  is sent each one, as `orders.place_order.stages.placed` and
  `orders.place_order.stages.placed.say`.

## General pages
<!-- topic: general-pages -->

A `page` shows something that has no stages: a list to search, one record, or
words alone. It is in its domain's `pages/` folder.

The smallest one shows only words. This is a bakery's opening hours, in
`domains/bakery/pages/when_we_open.jadpo`:

```jadpo check project=opening-hours file=domains/bakery/pages/when_we_open.jadpo
/// When the bakery is open.
page WhenWeOpen {
    path: /hours
    sections: [weekdays, weekends]
}
```

What it says is in the language file, `domains/bakery/translations/en_gb.jadpo`,
under the page's name in lower_snake_case:

```jadpo check project=opening-hours file=domains/bakery/translations/en_gb.jadpo
translations {
    when_we_open: "Opening hours" {
        sections: {
            weekdays: "Monday to Friday" {
                say: "7am to 4pm."
            }
            weekends: "Saturday and Sunday" {
                say: "8am to 2pm."
            }
        }
    }
}
```

`app.jadpo` lists the languages the app is read in:

```jadpo check project=opening-hours file=app.jadpo
application {}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

[Pages of words](#pages-of-words) has the rest of what such a page can do.

Most pages show records. Here a recipe box has a page that lists its recipes and
one for each of them. This is the list, in
`domains/cooking/pages/see_recipes.jadpo`:

```jadpo check project=recipe-box file=app.jadpo hidden
application {
    site: {
        header: {
            recipes: /recipes
        }
        footer: {
            about: /about
        }
    }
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

```jadpo check project=recipe-box file=domains/cooking/types/course.jadpo hidden
/// When in a meal it is eaten.
type Course = Enum {
    dinner
    pudding
}
```

```jadpo check project=recipe-box file=domains/cooking/entities/recipe.jadpo hidden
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

```jadpo check project=recipe-box file=domains/cooking/types/find_recipes.jadpo hidden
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

```jadpo check project=recipe-box file=domains/cooking/types/recipe_row.jadpo hidden
use cooking/entities { Recipe }

/// A recipe in the list.
type RecipeRow = Output {
    pick: [Recipe.id, Recipe.name, Recipe.minutes]
}
```

```jadpo check project=recipe-box file=domains/cooking/types/recipe_view.jadpo hidden
use cooking/entities { Recipe }

/// One recipe.
type RecipeView = Output {
    pick: [Recipe.name, Recipe.course, Recipe.minutes]
}
```

```jadpo check project=recipe-box file=domains/cooking/queries/recipe_by_id.jadpo hidden
use cooking/entities { Recipe, RecipeNotFound }
use cooking/types { RecipeView }

/// One recipe.
query recipe_by_id(recipe_id: Recipe.id) fails RecipeNotFound -> RecipeView {
    from: Recipe
    where: Recipe.id == recipe_id
    missing: RecipeNotFound
}
```

```jadpo check project=recipe-box file=domains/cooking/queries/find_recipes_by.jadpo hidden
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

```jadpo check project=recipe-box file=domains/cooking/routes/api_recipes.jadpo hidden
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

```jadpo check project=recipe-box file=domains/cooking/translations/en_gb.jadpo hidden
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
    about: "About us" {
        say: "Recipes cooks sent us, each tried twice."
        sections: {
            story: "How it began" {
                say: "With a tin of cards.\nNobody could read the writing."
            }
            sending: "Sending us yours" {
                say: "Write it as you would tell a friend."
            }
        }
        links: {
            browse: "Find a recipe"
        }
    }
    home: "Recipes that work the first time" {
        say: "Sent in by cooks, and each tried twice before you see it."
        picture: "A pot of soup on a stove, with bread beside it"
        sections: {
            newest: "Just added" {
                each: "{name}"
                none: "Nothing yet. Come back soon."
                links: {
                    all: "See them all"
                }
            }
            cooks: "Who sends them" {
                say: "People who cook every day, for families and for work."
                picture: "Two people chopping onions"
                links: {
                    about: "How it began"
                }
            }
        }
        links: {
            browse: "Find a recipe"
        }
    }
}
```

```jadpo check project=recipe-box file=domains/cooking/pictures/stove.webp hidden
RIFF----WEBPVP8L----/?A@@
```

```jadpo check project=recipe-box file=domains/cooking/pictures/stove_tall.webp hidden
RIFF----WEBPVP8L----/?A@@.
```

```jadpo check project=recipe-box file=domains/cooking/pictures/onions.webp hidden
RIFF----WEBPVP8L----/?A@@..
```

```jadpo check project=recipe-box file=domains/cooking/pages/see_recipes.jadpo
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

| Line | What it does |
|---|---|
| `path: /recipes` | The page's address. |
| `load: GET /api/recipes` | The route it shows, which returns a `List` or a `Page` of an `Output`. |
| `find_by: [course]` | What people can narrow it down by, from the route's `input:`. |
| `goes_to: /recipes/{recipe_id}` | The page each row opens. Its `{recipe_id}` comes from the row's field of that name or, when it has none, from the row's `id`. |

And this is one recipe:

```jadpo check project=recipe-box file=domains/cooking/pages/show_recipe.jadpo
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

| Line | What it does |
|---|---|
| `load: GET /api/recipes/{recipe_id}` | The route it shows, which returns one `Output`. Its `{recipe_id}` comes from the page's address. |
| `show: [course, minutes]` | The fields it shows, each beside its name. One with no value is left out. [A file or a place](#files-and-places) is a link. |
| `all: /recipes` | A link to another page of the app. |

Its words are nested as it is, under its name in lower_snake_case:

```jadpo fragment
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
```

| Words | What they are | Needed |
|---|---|---|
| the page's own, and its `say:` | Its title, and the text under it. | `say:` is optional |
| `description:` | What a search engine shows of the page, and wherever someone shares it. | no; without it, they show its `say:` |
| `fields:` | What each answer in `find_by:` is called, with an optional `hint:`. | yes, with `find_by:` |
| `any:` | What leaving a choice open is called. | yes, for an enum or a `Bool` |
| `find:` | The button that searches. | yes, with `find_by:` |
| `found:` | How many there are. | yes, with `found:` |
| `each:`, and its `say:` | What a row is called, and the text under it, which may be a price: `say: "{price}"`. | yes, for a list; `say:` is optional |
| `sort:`, and each order's name under it | What is said before the orders, and each of them. | yes, with `sort:` |
| `none:` | What an empty list says. | yes, for a list |
| `more:` | The link to the rows after these. | yes, when the route returns a `Page` |
| `timeline:`, and `chart:` with `across:` and `up:` | What [each of them](#showing-records) is called. | yes, with either |
| `show:`, and a field's `hint:` | What each field shown is called, and [what explains it](#explaining-what-is-shown). | yes, with `show:`; `hint:` is optional |
| `links:` | What each link says. | yes, with `links:` |

- **A search is in the page's address,** as in `/recipes?course=pudding`, so
  someone can share it, keep it and go back to it. A mistake is shown beside the
  answer it is about, and anything else in the address is ignored.
- **Three answers or more fold away on a phone,** behind a button that says
  "Filters" and how many are in use, so that what the page lists is in sight.
  They are open when one needs putting right, and always on a wider screen.
- **A field that is a list draws a box for each value,** when it is a list of
  an enum's values, or of ids with [choices](#forms) to pick from. Ticking none
  leaves it open, so it has no `any:`. The address holds each, as in
  `/recipes?courses=dinner&courses=pudding`, which is how the route takes them.
  Its query says what several mean, as in
  `where_present: Recipe.course in input.courses`.
- **A list that returns a `Page`** shows one page of rows and a link to the
  next. The route's input needs a field of type `PageCursor` for it.
- **People can choose the order,** when the route returns a `List`. Each entry
  of `sort: { quickest: [RecipeRow.minutes asc] }` is one, by one field, `asc` or
  `desc`, and the first is the one the list starts in. Which was picked is in
  the address. A `Page` holds only some of the rows, so its order is its
  query's.
- **A row can have buttons too,** in an `actions:` of `each:`. See
  [Buttons in a list](#buttons-in-a-list).
- **A page about one record can have [buttons](#buttons),** in an `actions:` of
  its own. Their words are under `actions:` in the page's.
- **A journey can `show:` fields too.** They are the same at every stage, and
  their words are under `show:` beside `stages:`.
- **A journey can list what its record holds,** such as what is in an order,
  with the `rows:` and `each:` of [a page](#buttons-in-a-list). The list is the
  same at every stage, above what `show:` lists, and its words are under `each:`
  and `none:` beside `stages:`. Its rows have no buttons, since what can be done
  depends on the stage.
- **A journey can have `links:`,** the same at every stage and worded under
  `links:` beside `stages:`.
- **A link can look like a button.** Write it as
  `check_out: { goes_to: /orders button: Button.primary }`, with
  `Button.secondary` for one that matters less. It comes before the page's other
  links. On a page with nothing to show, such as an empty basket, it is an
  ordinary link.
- **A link is checked.** An address no page of the app has is
  [`page.link_invalid`](../errors/page.link_invalid.md).
- **Who may open it follows from its route,** so a page and a board take no
  `only:`. Someone the route refuses gets its status, and the words for that
  failure.

### From one record to another

A page about one record, or a journey, can link to others it names. A recipe says who wrote it,
so its page can lead to theirs:

```jadpo fragment
page ShowRecipe {
    path: /recipes/{recipe_id}
    load: GET /api/recipes/{recipe_id}
    links: {
        cook: /cooks/{cook_id}
        all: /recipes
    }
}
```

- **The record fills in the address,** by its field of that name or its `id`, as
  a row does for `goes_to:`. It has to name the record the other page shows.
- **Its words can use the record's fields,** as in `cook: "More from
  {cook_name}"`.
- **It is left out when there is nothing to lead to,** because the field is
  `none`.
- **It can open the page [with a choice made](#opening-a-page-with-a-choice-made),**
  written `{ goes_to: /cooks/{cook_id} chosen: [course_id] }`.

### Explaining what is shown

A name such as "Total before delivery" may need explaining, and only to some
people. Give the field a `hint:`, in the language file:

```jadpo fragment
show: {
    goods: "Total before delivery" {
        hint: "Delivery is worked out from your address when you check out."
    }
}
```

The page draws a small "?" beside the name, which opens the explanation when
pressed. It works with no JavaScript, by touch and by keyboard, which one that
opens under a mouse doesn't.

It is for a page about one record, a journey's page and a board's own fields. In
a row of a list it would be repeated in every one, so a row has none.
**Say what everyone needs to know on the page itself.** Few people open a hint.

### A picture over a list

`picture:` gives a list a large top, with the page's title and `say:` beside a
picture of the app's own:

```jadpo fragment
page SeeRecipes {
    path: /recipes
    load: GET /api/recipes
    picture: "onions.webp"
}
```

It is written, and said for people who can't see it, as [a front
page's](#a-front-page) is. What people filter and sort by, and the rows, come under
it. It is the same whatever the list holds. A page about one record shows [a photo
of it](#photos) instead, and `picture:` there, or on a board, is
[`page.part_invalid`](../errors/page.part_invalid.md).

### How many there are

`found:` names a route that counts what the list has, and the page says it above
the rows:

```jadpo fragment
page SeeRecipes {
    path: /recipes
    load: GET /api/recipes
    find_by: [course]
    found: GET /api/recipes/count
}
```

The route returns an `Output` with the number in it, from [a query that
counts](06-reads-and-writes.md#counts-sums-and-groups). The words may write any
field of that `Output`:

```jadpo fragment
see_recipes: "What to cook" {
    found: "Recipes: {how_many}"
}
```

- **It is searched as the page is.** Its `input:` has every field of `find_by:`,
  so the number is always of what the filters let through.
- **It is one more query each time the page opens,** which reads every record
  that fits. Leave it out of a list so long that counting is slow.
- **The list doesn't wait on it being right.** When the count fails, the page
  is shown without it.

### What a page is about

Search engines, and the card a message shows when someone shares a link, are
given a page's title and what it is about. That is its `say:`, unless
`description:` says something else:

```jadpo fragment
show_recipe: "{name}" {
    say: "Tried twice."
    description: "How to make {name}, step by step."
}
```

- **It can use the record's fields,** as the title does.
- **A journey isn't described,** nor is a form, since they are about one person's
  order or request.
- **The card has the page's picture:** its [`photo:`](#photos), or the
  [`picture:`](#a-front-page) of a page of words or a list. There is nothing to
  write.
- **An SVG isn't on a card,** since nothing that shows one draws it. The page is the
  same, and its card has the title and the words alone.

A card needs the picture's whole address, so your app has to say where it is.
An app that signs people in has said so already, in the `origin:` of its
[`browser_session:`](08-identity.md#browser_session). Any other app says it in
`site:`:

```jadpo fragment
application {
    site: {
        origin: config.site_address
    }
}
```

`site_address` is a `Url` setting, declared in `config.jadpo`, and each place
the app runs gives it its own value, such as
`SITE_ADDRESS=https://recipes.example`. As with a
[header](#a-header-and-footer), the site then needs a name in
`shared/translations/`, which is at the top of every page.

- **Say it in one place.** With an `origin:` in `browser_session:`, another in
  `site:` is [`page.origin_invalid`](../errors/page.origin_invalid.md), so the
  two can't differ.
- **With neither, a card has the title and the words alone.** Jadpo never takes
  the address from the request, whose sender could name another site.

A link to a photo ends after a few minutes, and a card is often drawn later.
So the card is given an address on your app that lasts,
`/_jadpo/photo/recipes/<id>` for the page at `/recipes/<id>`. Each time it is
opened, it leads to a link made then:

- **The page's route is asked first,** as someone who isn't signed in. When it
  gives no record, or one with no photo, the answer is 404.
- **A page whose route needs someone signed in** puts no picture on its card,
  and neither does a journey.
- **It counts as a request** to the page's route, by its `rate_limit:` or the
  default one.

## Photos and prices
<!-- topic: photos-and-prices -->

A page can show a record's picture and what it costs, on its own page and in
every row of a list.

### Photos

`photo:` shows a picture of a record, from a `File` field of what the page's
route returns. Here is a gallery's wall. A connection in `app.jadpo` says where
the pictures are kept ([Files](16-built-in-services.md#files)):

```jadpo check project=print-gallery file=app.jadpo
application {
    connections: {
        pictures: {
            driver: Driver.disk
            path: "/var/lib/gallery/pictures"
        }
    }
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

A print has one, and takes only the types a browser shows:

```jadpo check project=print-gallery file=domains/gallery/entities/print.jadpo migrate=initial
/// A print on the wall.
entity Print {
    id: Uuid
    title: Text
    artist: Text
    picture: File? {
        store: pictures
        max_size: 5mb
        types: [FileType.png, FileType.jpeg, FileType.webp]
    }

    policy: {
        read: [Access.public]
    }
}
```

What the route returns holds it, as it would for a client app:

```jadpo check project=print-gallery file=domains/gallery/types/print_view.jadpo
use gallery/entities { Print }

/// A print, as its pages show it.
type PrintView = Output {
    pick: [Print.id, Print.title, Print.artist, Print.picture]
}
```

```jadpo check project=print-gallery file=domains/gallery/queries/all_prints.jadpo
use gallery/entities { Print }
use gallery/types { PrintView }

/// Every print.
query all_prints() -> List<PrintView> {
    from: Print
    order: [Print.title asc]
    limit: 100
}
```

```jadpo check project=print-gallery file=domains/gallery/routes/api_prints.jadpo
use gallery/types { PrintView }
use gallery/queries { all_prints }

/// Prints.
routes ApiPrints {
    prefix: /api/prints

    /// All of them.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PrintView>
        run: all_prints()
    }
}
```

The page names that field, and shows a picture beside each row:

```jadpo check project=print-gallery file=domains/gallery/pages/see_prints.jadpo
use gallery/types { PrintView }

/// Every print on the wall.
page SeePrints {
    path: /prints
    load: GET /api/prints
    each: {
        photo: PrintView.picture
    }
}
```

Its words say what the picture shows, for someone who can't see it. They are
required, and can use the record's fields:

```jadpo check project=print-gallery file=domains/gallery/translations/en_gb.jadpo migrate=initial
translations {
    see_prints: "On the wall" {
        each: "{title}" {
            say: "By {artist}"
            photo: "{title}, a print by {artist}"
        }
        none: "The wall is bare"
    }
}
```

`photo:` can be written in five places:

| Where | What it shows | Its words |
|---|---|---|
| a `page` about one record | The picture under the title. | `photo:` in the page's |
| a `journey` | The same, at every stage. | `photo:`, beside `stages:` |
| `each:` | A small one beside each row. | `photo:` in `each:` |
| a `board` | One on each card. | `photo:` in the board's |
| a field's choices, beside `name:` | A small one beside each choice. Choices with pictures are always laid out in full, never in a closed list. | `photo:` in the field's |

- **A record with no picture** leaves an empty place in a list, so its rows stay
  lined up, and nothing on its own page.
- **Only PNG, JPEG and WebP pictures are shown.** A file of any other type is
  treated as no picture.
- **Whoever may read the field sees it.** The page uses the signed link its
  route returned, so the route's checks decide, and the link stops working after
  five minutes ([Downloading](16-built-in-services.md#downloading)). A picture is
  loaded with the page rather than when someone scrolls to it, as its link may
  have ended by then.
- **From a store with its own address,** such as an S3 bucket, the browser loads
  the picture straight from there. The page's security policy lets in the app's
  own stores and no other site.
- **The whole file is sent.** Jadpo doesn't make a smaller copy yet, so keep
  `max_size:` small.
- **A `photo:` that isn't a `File`** its route returns is
  [`page.part_invalid`](../errors/page.part_invalid.md).

### Several photos

A page about one record can have more photos after its first. `more:` names a
list its route returns, and the field of each that holds the file:

```jadpo fragment
page ShowCoat {
    path: /coats/{coat_id}
    load: GET /api/coats/{coat_id}
    photo: CoatView.photo {
        more: CoatView.angles {
            photo: AngleView.photo
        }
    }
}
```

```jadpo fragment
translations {
    show_coat: "{name}" {
        photo: "{name}, from the front" {
            more: "{name}, {seen_from}"
        }
    }
}
```

The words in `more:` say what each one shows, with the fields of what the list
holds: here, `AngleView`.

- **People swipe through them,** or press the small ones underneath. Neither
  needs JavaScript.
- **The first can still change** with what someone chooses:
  [`follows:`](#choosing-before-a-press) goes beside `more:`.
- **One with no picture is left out.**

On a wide screen, a page with a photo and buttons has the photos on the left,
and its title, price and buttons on the right.

### Prices

`price:` names the `Money` a record costs, and `was:` what it cost before:

```jadpo fragment
page ShowCoat {
    path: /coats/{coat_id}
    load: GET /api/coats/{coat_id}
    price: CoatView.price {
        was: CoatView.was_price
    }
}
```

```jadpo fragment
translations {
    show_coat: "{name}" {
        price: {
            was: "Was {was_price, number, currency}"
        }
    }
}
```

The price is under the title, with no label, and the old one is crossed out
beside it. In `each:`, it is under each row's name.

- **The old price is shown only when it was more.** With no `was_price`, or one
  that is less or in another currency, the price is on its own.
- **`was:` needs words,** since someone who can't see the page isn't told that a
  price is crossed out.
- **A `price:` that isn't `Money`** its route returns is
  [`page.part_invalid`](../errors/page.part_invalid.md).

## Pages of words
<!-- topic: pages-of-words -->

A page with no `load:` shows words alone, such as who you are or how to send
something back. `sections:` names its parts:

```jadpo check project=recipe-box file=domains/cooking/pages/about.jadpo
/// Who collects the recipes.
page About {
    path: /about
    sections: [story, sending]
    links: {
        browse: {
            goes_to: /recipes
            button: Button.primary
        }
    }
}
```

Its words are with the others. Each section has a heading, and the text under it:

```jadpo fragment
about: "About us" {
    say: "Recipes cooks sent us, each tried twice."
    sections: {
        story: "How it began" {
            say: "With a tin of cards.\nNobody could read the writing."
        }
        sending: "Sending us yours" {
            say: "Write it as you would tell a friend."
        }
    }
    links: {
        browse: "Find a recipe"
    }
}
```

- **Anyone may open it,** since it shows nothing of anyone's.
- **A new line in a text** (`\n`) starts a new paragraph.
- **Links that look like buttons** come before the sections, and the rest after
  them.
- **Its address names no record.** `/help/{topic}` with nothing loaded would show
  the same page for every topic, so it is an error.
- **Its sections can be [folded or put in tabs](#folding-and-tabs).**

### A front page

The first page of a site has to say what it is for, show it, and lead somewhere.
A page of words does that with a picture beside its title, and with sections that
have pictures, links and a few records of their own:

```jadpo check project=recipe-box file=domains/cooking/pages/home.jadpo
/// The way in.
page Home {
    path: /
    picture: {
        file: "stove.webp"
        phone: "stove_tall.webp"
    }
    links: {
        browse: {
            goes_to: /recipes
            button: Button.primary
        }
    }
    sections: {
        newest: {
            load: GET /api/recipes
            each: {
                goes_to: /recipes/{recipe_id}
            }
            links: {
                all: /recipes
            }
        }
        cooks: {
            picture: "onions.webp"
            links: {
                about: /about
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `picture: {` | Makes the top of the page large, with the title, its text and its button on one side and a picture on the other. |
| `file: "stove.webp"` | The picture, a file in the same domain's `pictures/` folder: `domains/cooking/pictures/stove.webp`. |
| `phone: "stove_tall.webp"` | Another shown in its place on a narrow screen, such as a taller one. Without it, write `picture: "stove.webp"`. |
| `sections: {` | Its parts, in order. A block says what else each has besides words. |
| `load: GET /api/recipes` | Shows the records this route lists, as many as it returns. |
| `each: {` | What each one opens, and its `photo:`, `price:`, `map:` and `show:`, as on [a page that lists records](#general-pages). |
| `picture: "onions.webp"` | Puts a picture beside the section's words. |

What a picture shows is said with the other words, for people who can't see it:

```jadpo fragment
home: "Recipes that work the first time" {
    say: "Sent in by cooks, and each tried twice before you see it."
    picture: "A pot of soup on a stove, with bread beside it"
    sections: {
        newest: "Just added" {
            each: "{name}"
            none: "Nothing yet. Come back soon."
            links: {
                all: "See them all"
            }
        }
        cooks: "Who sends them" {
            say: "People who cook every day, for families and for work."
            picture: "Two people chopping onions"
            links: {
                about: "How it began"
            }
        }
    }
    links: {
        browse: "Find a recipe"
    }
}
```

**Pictures**

- **A picture is a PNG, JPEG, WebP or SVG file** of at most 1,000 KB. It is sent as it
  is, to everyone who opens the page, so make it small first. 2,000 pixels wide is
  enough.
- **What is inside the file goes with it.** A photo from a phone can hold where it
  was taken, so save a copy without that.
- **Its address changes when the picture does,** so a browser keeps each one for
  good and never shows an old one.
- **They are part of what you deploy.** Cloudflare Workers limits how large that
  is, so keep them few there.
- **A picture no page shows** is
  [`layout.asset_unreferenced`](../errors/layout.asset_unreferenced.md).
- **These are the app's own.** A picture someone uploaded is a
  [`photo:`](#photos).

**Records in a section**

- **The route decides how many.** For the newest six, give a route that returns
  six. One that returns a `Page` shows its first.
- **It needs nothing to be called,** so it has no placeholder and no input that
  must be given.
- **When the route refuses or fails, the section is left out** and the rest of the
  page is shown. A fault is recorded as any other is.
- **Each `load:` is a read of its own,** counted against the visitor's limit.
- **Its rows have no buttons.** The page a row opens has them.
- **A section has records or a picture,** not both.

**How it looks.** On a phone everything is in one column, words before pictures.
On a wider screen a section's picture is beside its words, on the other side each
time, and records are three or four across. No size is written in the page:
[your own CSS](#your-own-css) can change any of it.

### Folding and tabs

`layout:` says how a page lays out what it says at length:

```jadpo fragment
page Help {
    path: /help
    sections: [sending, returning, paying]
    layout: Layout.accordion
}
```

| Line | What it does |
|---|---|
| `layout: Layout.accordion` | Closes each section under its heading until someone opens it. Any number can be open. |
| `layout: Layout.tabs` | Puts the headings side by side, with one section open, the first to begin with. On a phone they are one above the other. |

On a page about one record, it is for the texts under `show:`, such as a
garment's details and how to wash it. They come after the page's buttons, and
anything else it shows, such as a number or a date, stays beside its name. Their
words need nothing more.

- **They open with no JavaScript,** by keyboard as well, and a screen reader says
  which are open.
- **Searching the page with the browser** finds words in a closed one, and opens
  it.
- **What a section has goes with it:** its picture, its links and its records.
- **Tabs need two sections or texts,** and a page of a list or a board has
  nothing for `layout:` to do.

Use them when people come for one part of several. Leave short pages open: a
heading that has to be pressed hides what is under it.

## Side by side
<!-- topic: side-by-side -->

A page puts one thing under another unless `layout:` says otherwise. These three
use the width there is, and are one under the other on a phone when they don't
fit. For parts that open and close, see [folding and
tabs](#folding-and-tabs).

| Line | What it lays out | On which page |
|---|---|---|
| `layout: Layout.columns` | Its sections, or the texts it shows of a record, side by side | A page of words, or one about a record |
| `layout: Layout.grid` | A list's rows, as cards under their pictures | One whose route returns a list, or about a record that has `rows:` |
| `layout: Layout.row` | Those cards in one row, which slides sideways | The same, or a section that lists records |
| `layout: Layout.messages` | A list's rows, as what people wrote to each other | The same |

### Columns

```jadpo fragment
page Prices {
    path: /prices
    sections: [free, team, company]
    layout: Layout.columns
}
```

Each section keeps its words, its picture, which goes on top, and its links.
Columns need two sections or texts, and three or four read best.

### A grid

```jadpo fragment
page SeeLamps {
    path: /lamps
    load: GET /api/lamps
    layout: Layout.grid
    each: {
        goes_to: /lamps/{lamp_id}
        photo: LampRow.photo
        price: LampRow.price
    }
}
```

A phone has two cards in a row, and a wide screen as many as fit. A grid is for
rows people choose by their picture. When they compare facts, leave `layout:`
out and the list is [a table](#a-list-as-a-table).

### A row that slides

A front page often has a row of things to look along, more than fit. `layout:
Layout.row` in the section makes one:

```jadpo fragment
page Home {
    path: /
    sections: {
        newest: {
            load: GET /api/recipes
            layout: Layout.row
        }
    }
}
```

People swipe along it, or press the arrows under it. The arrows are there only
while there is more to see, and need [Jadpo's script](#pages-with-a-script); with
no JavaScript the row still slides. `page_row_back` and `page_row_on` are what a
screen reader calls them.

### Messages

```jadpo fragment
page ReadTalk {
    path: /talks/{talk_id}
    load: GET /api/talks/{talk_id}
    refresh_on: WEBSOCKET /api/talks/{talk_id}/live
    rows: TalkView.messages
    layout: Layout.messages
    each: {
        photo: MessageView.photo
        show: [sent_at, attachments]
    }
    actions: {
        reply: {
            on_press: POST /api/talks/{talk_id}/messages
            fields: [body]
        }
    }
}
```

What each says is in the page's words, `each: "{author_name}" { say: "{body}" }`.

- **Someone's own messages are on the other side.** Jadpo tells by the one field
  of each row that is the `id` of whoever signs in, such as `written_by:
  Person.id`. With none, or two, [`page.part_invalid`](../errors/page.part_invalid.md)
  says so. To someone who isn't signed in, every message is somebody else's.
- **They are in the order the route returns them.** Return the oldest first, so
  the newest is beside the button that replies.
- **With [`refresh_on:`](#pages-that-update-by-themselves)** a new one arrives by
  itself.

### Files and places

`show:` can name a field people don't read as it is. The page has a link in its
place:

| Field | What the page has |
|---|---|
| A `File`, or a `List` of them | A link to each, with its name and how big it is: "Lease.pdf 1.2 MB" |
| A `Point` | A link, "Open a map", that opens OpenStreetMap there |

- **Whoever may read the page may open the file,** by the short-lived link its
  route returned.
- **A link tells the map's site only when someone presses it,** and not which
  page they came from. To draw the map itself, use [`map:`](#a-map-on-a-page).
- **To show a picture and not a link to it,** use
  [`photo:`](#photos-and-prices).

## A map on a page
<!-- topic: a-map-on-a-page -->

`map:` draws a map where a record is, from a `Point` field of what the page's
route returns:

```jadpo fragment
/// One shop.
page SeeShop {
    path: /shops/{shop_id}
    load: GET /api/shops/{shop_id}
    map: ShopView.place
}
```

In a list it goes in `each:`, and one map above the rows has a pin for every
row:

```jadpo fragment
/// Every shop, on a map and in a list.
page FindShops {
    path: /shops
    load: GET /api/shops
    each: {
        goes_to: /shops/{shop_id}
        map: ShopView.place
    }
}
```

- **A pin has the row's name,** and opens the page its row opens. On a page
  about one record it opens OpenStreetMap there.
- **A record whose field is `none` has no pin.** A page with no pins has no map.
- **A list that comes a page at a time** has pins for the rows it shows.
- **Each pin is a link,** so it is reached and pressed by keyboard, and read out
  by a screen reader. Buttons on the map zoom in and out.
- **Scrolling past the map scrolls the page.** It moves when someone drags it,
  with two fingers on a phone.
- **It is light or dark** as the reader's device asks.
- **The places are links until the map is drawn,** and stay links when there is
  no JavaScript, the browser can't draw a map, or the map service doesn't answer.

### On a journey, a board or a front page

A [journey](#journeys) has a map of where its record is, at every stage or at the
stages that need one. Here the customer sees the bakery until the van sets off,
then the van:

```jadpo fragment
/// A customer watches their bread come.
journey FollowBread {
    path: /rounds/{round_id}
    load: GET /api/rounds/{round_id}
    map: RoundView.van

    stages: Round.stage {
        baking: {
            waits_for: {
                bakery: 2h
            }
            map: RoundView.bakery
        }
        on_its_way: {
            waits_for: {
                driver: 1h
            }
        }
        delivered: {
            ends: Ending.goal
        }
    }
}
```

| Where | What it maps |
|---|---|
| `map:` in a `journey` | Where its record is, at every stage |
| `map:` in one of its stages | The same, at that stage, in place of the journey's |
| `map:` in a `board` | A pin for each card, on one map above them |
| `map:` in `each:` of a section of [a front page](#a-front-page) | A pin for each record the section lists |
| `map:` in `each:` beside `rows:`, on a journey or a page about one record | A pin for each of those rows |

- **To show no map at a stage,** put `map:` in the other stages and not in the
  journey, or have the route return `none` for the field then.
- **A board's map goes beside `show:`,** not in `each:`, which is about the rows
  inside a card. It has pins for the cards being shown, so picking a stage in
  `count:` changes the map too.

Anything else in `map:` is
[`page.part_invalid`](../errors/page.part_invalid.md).

### A pin that moves

On a [page that updates by itself](#pages-that-update-by-themselves), the map
stays as it is and only its pins change:

- **A pin slides to where its record is now.** It is known by the page it opens,
  so the rows may change order. For someone whose device asks for less movement,
  it goes there at once.
- **A new row gains a pin,** and a row that has gone loses its own.
- **The map stays where the reader has moved it.** Until they move it, it changes
  to keep every pin in view.
- **The keyboard stays on the pin it was on,** or goes to the map when that pin has
  gone.
- **A map appears** when there is first a place to show.

A screen reader isn't told of each move. Say what matters in words too, such as
when the van is due.

### Your own map service

Maps come from OpenFreeMap unless `app.jadpo` names another service:

```jadpo fragment
application {
    maps: {
        light: "https://maps.example.com/styles/light"
        dark: "https://maps.example.com/styles/dark"
        sites: ["https://tiles.example.com"]
        credit: {
            maker: "https://maps.example.com/about"
        }
    }
}
```

| Line | What it does |
|---|---|
| `light:` | The address of a map style, which the service gives you. It has to be one [MapLibre](https://maplibre.org) can draw. |
| `dark:` | The style for a reader whose device asks for dark. Without it, they see the light one. |
| `sites:` | Every other site the style loads from, such as one for its pictures and one for its letters. Each is `https://` and a host alone. Leave it out when everything is on the styles' own site. |
| `credit:` | A link to each of those who made the map, shown on it. The service says whom to name. |

What each link of `credit:` says goes in `shared/translations/`:

```jadpo fragment
translations {
    maps: {
        credit: {
            maker: "© Example Maps"
        }
    }
}
```

- **Pages with a map then ask only these sites,** and OpenFreeMap is never asked
  for anything. A place shown as a link, with no map drawn, still opens
  OpenStreetMap.
- **Every visitor can read the addresses,** and a key in one with them. Use a key
  made for web pages, and tell the service to take it only from your site's
  address. Never put a secret one here.
- **A site the style needs that isn't in `sites:` is refused by the browser,** and
  its part of the map stays empty. The browser's console names it.
- **You can serve the map yourself.** Put the style and its tiles on a site of
  yours, let your app's address read them (`Access-Control-Allow-Origin`), and
  name that site.

An address that isn't a plain `https://` one, or a service with no `credit:`, is
[`page.maps_invalid`](../errors/page.maps_invalid.md).

### Tell people about the map service

The pictures of the map come from
[OpenFreeMap](https://openfreemap.org), which is free, and needs no account or
key, or from [the service you name](#your-own-map-service). **Each visitor's own browser asks it for them,** so it is told the visitor's
IP address, your site's address and which part of the world they are looking at.
It isn't told which page they are on, or anything else your app holds.

You have to tell your visitors that, wherever your site says what happens to
their data:

- **In your privacy notice:** name the service, and say it receives a visitor's
  IP address when they look at a map on your site. OpenFreeMap's own
  [privacy policy](https://openfreemap.org/privacy/) says what it keeps.
- **In your terms,** if you have some: say where the maps come from, and link the
  service's terms. These are [OpenFreeMap's](https://openfreemap.org/tos/).

If you name a service of your own, its `sites:` may belong to several companies.
Name each one. If you serve the map yourself, nobody else is told anything.

You could start from this, with your own service's name in place of OpenFreeMap:

> Some pages show a map. The map comes from OpenFreeMap, and your browser asks
> for it directly, so OpenFreeMap receives your IP address and the area you look
> at.

A place can be personal data itself, such as somebody's home. Whoever sees the
map sees where that is, and the service is asked for the area around it.

- **Nothing is asked for until the map is nearly in view.** Someone who opens the
  page and never scrolls to it isn't known to the service.
- **The map names who made it,** which its licence asks. `app.css` mustn't hide
  that line.
- **OpenFreeMap promises nothing about being there.** The links are what a
  visitor has when it isn't. A service you pay may promise more.

### What a page with a map is sent

| What | Why |
|---|---|
| `/_jadpo/map-<hash>.js`, about 3 KB compressed | Puts the page's places on the map, and moves them. |
| `/_jadpo/maplibre-<hash>.js` and `/_jadpo/maplibre-worker-<hash>.js`, about 420 KB compressed together | [MapLibre](https://maplibre.org), which draws it. Your app serves it, only once a map is nearly in view, and a browser keeps it. |
| `connect-src` in the page's policy, with OpenFreeMap's address or the sites `maps:` names | Only a page with a map may ask them for anything. |

A program with no `map:` holds none of this. One with a map is about 1.5 MB
bigger.

## Showing records
<!-- topic: showing-records -->

A list, a stage and a set of numbers each have a look that suits them. Most of
it follows from what a page already says, and a timeline and a chart are asked
for. Here a ferry company has a page of its voyages:

```jadpo check project=ferry file=app.jadpo hidden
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

```jadpo check project=ferry file=policy.jadpo hidden
use sailings

policy {
    actions: {
        sailings.list_voyages: [Access.public]
        sailings.show_voyage: [Access.public]
    }
}
```

```jadpo check project=ferry file=domains/sailings/types/voyage_stage.jadpo hidden
/// Where a voyage is.
type VoyageStage = Enum {
    boarding
    docked
    cancelled
}
```

```jadpo check project=ferry file=domains/sailings/entities/voyage.jadpo hidden
use sailings/types { VoyageStage }

/// One voyage.
entity Voyage {
    id: Uuid
    stage: VoyageStage

    lifecycle: {
        initial: {
            stage: VoyageStage.boarding
        }
        transitions: {
            arrive: {
                when: stage == VoyageStage.boarding
                set: {
                    stage: VoyageStage.docked
                }
            }
            cancel: {
                when: stage == VoyageStage.boarding
                set: {
                    stage: VoyageStage.cancelled
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=ferry file=domains/sailings/types/voyage_row.jadpo hidden
use sailings/entities { Voyage }
use sailings/types { VoyageStage }

/// A voyage in the list.
type VoyageRow = Output {
    id: Voyage.id
    port_name: Text
    stage: VoyageStage
    leaves_on: CalendarDate
    cars: Int
}
```

```jadpo check project=ferry file=domains/sailings/types/stage_came.jadpo hidden
use sailings/types { VoyageStage }

/// When a voyage reached a stage.
type StageCame = Output {
    stage: VoyageStage
    came_at: Instant
}
```

```jadpo check project=ferry file=domains/sailings/types/voyage_view.jadpo hidden
use sailings/types { StageCame, VoyageStage }

/// One voyage.
type VoyageView = Output {
    port_name: Text
    stage: VoyageStage
    stages_so_far: List<StageCame>
}
```

```jadpo check project=ferry file=domains/sailings/actions/list_voyages.jadpo hidden
use sailings/types { VoyageRow }

/// Every voyage.
action list_voyages() -> List<VoyageRow> {
    return []
}
```

```jadpo check project=ferry file=domains/sailings/actions/show_voyage.jadpo hidden
use sailings/entities { Voyage }
use sailings/types { StageCame, VoyageStage, VoyageView }

/// One voyage.
action show_voyage(voyage_id: Voyage.id) -> VoyageView {
    return VoyageView {
        port_name: "Oban"
        stage: VoyageStage.boarding
        stages_so_far: [
            StageCame {
                stage: VoyageStage.boarding
                came_at: Instant("2026-05-12T10:05:00Z")
            }
        ]
    }
}
```

```jadpo check project=ferry file=domains/sailings/routes/api_voyages.jadpo hidden
use sailings/entities { Voyage }
use sailings/types { VoyageRow, VoyageView }
use sailings/actions { list_voyages, show_voyage }

/// Voyages.
routes ApiVoyages {
    prefix: /api/voyages

    /// Every one.
    GET / {
        authentication: RouteAuthentication.none
        output: List<VoyageRow>
        run: list_voyages()
    }

    /// One.
    GET /{voyage_id: Voyage.id} {
        authentication: RouteAuthentication.none
        output: VoyageView
        run: show_voyage(voyage_id)
    }
}
```

```jadpo check project=ferry file=domains/sailings/translations/en_gb.jadpo hidden
translations {
    voyage_stage: {
        boarding: "Boarding"
        docked: "Docked"
        cancelled: "Cancelled"
    }
    see_voyages: "Voyages" {
        sort: "Sort by" {
            soonest: "Soonest"
            latest: "Latest"
            fullest: "Fullest"
        }
        chart: "Cars carried each day" {
            across: "Day"
            up: "Cars"
        }
        each: "{port_name}" {
            show: {
                stage: "Stage"
                leaves_on: "Leaves on"
                cars: "Cars"
            }
        }
        none: "No voyages yet."
    }
    sail_across: {
        timeline: "What has happened"
        stages: {
            boarding: "Boarding for {port_name}"
            docked: "Docked in {port_name}"
            cancelled: "This voyage is cancelled"
        }
    }
}
```

```jadpo check project=ferry file=domains/sailings/pages/see_voyages.jadpo
use sailings/types { VoyageRow }

/// Every voyage.
page SeeVoyages {
    path: /voyages
    load: GET /api/voyages
    sort: {
        soonest: [VoyageRow.leaves_on asc]
        latest: [VoyageRow.leaves_on desc]
        fullest: [VoyageRow.cars desc]
    }
    chart: {
        across: VoyageRow.leaves_on
        up: VoyageRow.cars
    }
    each: {
        goes_to: /voyages/{voyage_id}
        show: [stage, leaves_on, cars]
    }
}
```

| Line | What it does |
|---|---|
| `show: [stage, leaves_on, cars]` | Shows three facts of each row, so the list is [a table](#a-list-as-a-table) where there is room. |
| `stage` in it | Is an enum, so it is [a tag](#tags). |
| `soonest:` and `latest:` | Let the heading "Leaves on" sort the table, one way and then the other. |
| `chart:` | Draws [a chart](#charts) of the same rows, above them. |

### A list as a table

A list whose `show:` names two fields or more is a table on a wide screen, and
rows on a phone. There is nothing to write for it.

- **Its columns are what `show:` lists,** in that order, after what each row is
  called. Numbers and money line up on the right.
- **A heading sorts the table** when one of the page's `sort:` orders is by its
  field. Pressing it again turns the order round, when the page has both ways.
  An order by a field with no column stays above the table, and on a phone they
  all do.
- **It follows the room it has, not the screen,** so a list in a narrow part of
  a page stays as rows.
- **The lists on a [front page](#pages-of-words), on a [board's](#boards) cards
  and in a form's check** stay as they are.

### Tags

An enum that `show:` names is drawn as a tag. The tag always says the value's
name, so its colour is never the only sign.

A stage of a [journey](#journeys) takes its colour from what the journey says of
it: `ends: Ending.goal` is green, `ends: Ending.stopped` is red, and
`waits_for:` is amber. An enum that is no journey's stage is grey, since Jadpo
can't tell what its values mean. So is a stage that two journeys say different
things of.

### A person's picture

When a row or a page is about someone who can sign in, its
[`photo:`](#photos-and-prices) is a circle. Someone with no picture has their
initials there instead. Jadpo tells by the `id` of what the route returns: it is
the id of the entity that `principal { user: }` names.

The initials come from the fields that the photo's own words write, so
`photo: "Picture of {name}"` gives "AL" for Ann Lee.

### A timeline

`timeline:` shows the stages a record has been through, each with when it was.
A journey can have one, and so can a page about one record:

```jadpo check project=ferry file=domains/sailings/journeys/sail_across.jadpo migrate=initial
use sailings/entities { Voyage }
use sailings/types { VoyageView }

/// Someone sails.
journey SailAcross {
    path: /voyages/{voyage_id}
    load: GET /api/voyages/{voyage_id}
    timeline: VoyageView.stages_so_far

    stages: Voyage.stage {
        boarding: {
            waits_for: {
                crew: 1h
            }
        }
        docked: {
            ends: Ending.goal
        }
        cancelled: {
            ends: Ending.stopped
        }
    }
}
```

It names a field that is a `List` of an `Output`. Each of those has one enum,
the stage, and one `Instant` or `CalendarDate`, when it was. Anything else is
[`page.part_invalid`](../errors/page.part_invalid.md).

- **The oldest is first,** in whatever order the route lists them. The last is
  marked as where the record is now.
- **The app keeps the list.** Jadpo doesn't record when a stage changed, so
  write it down in the action that changes it.
- **Its words are the heading over it,** `timeline: "What has happened"`, beside
  `stages:` or in the page's own. The stages have their enum's names.

### Charts

`chart:` draws a number from every row a page lists, `up:`, against what each is
of, `across:`.

- **A date or a time makes a line,** in the order of time and spaced by it. A
  `LocalTime` is a place in one day.
  Anything else makes a bar for each row, in the order of the list.
- **`up:` is a whole number, a `Decimal`, `Money` or a `Duration`.** Nought is
  always on the chart, so no difference looks larger than it is. A row with
  nothing in either field is left out.
- **It is of what the page shows,** so a [search](#general-pages) changes it.
- **It needs all the rows.** A route that returns a `Page` gives some at a time,
  so a page of one can't have a chart.
- **Amounts in different currencies aren't drawn,** since no one scale fits them.
  The list still has them.
- **A screen reader is given a table,** with the same numbers. The chart needs no
  JavaScript.

| Words | What they are |
|---|---|
| `chart:` | What the chart is of. |
| `across:` and `up:` under it | What each number is of, and what the numbers are. |

## Buttons in a list
<!-- topic: buttons-in-a-list -->

A row's buttons are in `each:`, written as [any button](#buttons) is:

```jadpo check project=outing-list file=app.jadpo hidden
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

```jadpo check project=outing-list file=domains/travel/entities/outing.jadpo hidden
/// Somewhere to go.
entity Outing {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=outing-list file=domains/travel/entities/belonging.jadpo hidden
/// Something to take.
entity Belonging {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=outing-list file=domains/travel/types/belonging_view.jadpo hidden
use travel/entities { Belonging }

/// Something to take.
type BelongingView = Output {
    id: Belonging.id
    name: Text
}
```

```jadpo check project=outing-list file=domains/travel/types/outing_view.jadpo hidden
use travel/entities { Outing }
use travel/types { BelongingView }

/// An outing, and what goes on it.
type OutingView = Output {
    id: Outing.id
    whereabouts: Text
    belongings: List<BelongingView>
}
```

```jadpo check project=outing-list file=domains/travel/actions/show_outing.jadpo hidden
use travel/entities { Belonging, Outing }
use travel/types { BelongingView, OutingView }

/// One outing.
action show_outing(outing_id: Outing.id) -> OutingView {
    return OutingView {
        id: outing_id
        whereabouts: "Skye"
        belongings: [
            BelongingView {
                id: Belonging.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
                name: "Tent"
            }
        ]
    }
}
```

```jadpo check project=outing-list file=domains/travel/actions/stow.jadpo hidden
use travel/entities { Belonging, Outing }

/// Puts something in the bag.
action stow(outing_id: Outing.id, belonging_id: Belonging.id) -> Unit {}
```

```jadpo check project=outing-list file=policy.jadpo hidden
use travel

policy {
    actions: {
        travel.show_outing: [Access.public]
        travel.stow: [Access.public]
    }
}
```

```jadpo check project=outing-list file=domains/travel/routes/api_outings.jadpo hidden migrate=initial
use travel/entities { Belonging, Outing }
use travel/types { OutingView }
use travel/actions { show_outing, stow }

/// Outings.
routes ApiOutings {
    prefix: /api/outings

    /// One outing.
    GET /{outing_id: Outing.id} {
        authentication: RouteAuthentication.none
        output: OutingView
        run: show_outing(outing_id)
    }

    /// Packs something.
    POST /{outing_id: Outing.id}/belongings/{belonging_id: Belonging.id}/stow {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: stow(outing_id, belonging_id)
    }
}
```

```jadpo check project=outing-list file=domains/travel/translations/en_gb.jadpo hidden
translations {
    pack_for_outing: "Packing for {whereabouts}" {
        each: "{name}" {
            actions: {
                stow: "Pack {name}"
            }
        }
        none: "Nothing to take."
    }
}
```

```jadpo check project=outing-list file=domains/travel/pages/pack_for_outing.jadpo
use travel/types { OutingView }

/// What to take on a outing.
page PackForOuting {
    path: /outings/{outing_id}
    load: GET /api/outings/{outing_id}
    rows: OutingView.belongings
    each: {
        actions: {
            stow: {
                on_press: POST /api/outings/{outing_id}/belongings/{belonging_id}/stow
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `rows: OutingView.belongings` | The list to show, when the route returns one record that holds it: a field that is a `List` of an `Output`. A page whose route returns the list leaves it out. |
| `each: { actions: { … } }` | What can be done with each row. |
| `{belonging_id}` | It comes from the row's field of that name or, when it has none, from the row's `id`. `{outing_id}` comes from the page's address. |

The words are under the row's, and a button can say which row it is for:

```jadpo fragment
pack_for_outing: "Packing for {whereabouts}" {
    each: "{name}" {
        actions: {
            stow: "Pack {name}"
        }
    }
    none: "Nothing to take."
}
```

- **`needs:` is asked of the row,** as in `needs: BelongingView.dry`.
- **After a press** the list is shown again as it was: searched the same way,
  on the same page of rows.
- **More than two buttons become one and a menu.** The first stays in the row, so
  put what people do most first. The others are in a menu, which a button that
  says "More" opens. One that has `fields:` to answer and no
  [`dialog:`](#asking-first) stays in the row too, and a card on a
  [board](#boards) does the same. The menu works with no JavaScript.
- **Say which row it is for.** Someone who hears a page read out goes from
  button to button, and "Pack" ten times tells them nothing.

## Choosing before a press
<!-- topic: choosing-before-a-press -->

A button may ask for things that depend on each other. Here a coat has a page
of its own, where someone chooses a colour, then one of the sizes that colour
comes in, and puts it in their basket:

```jadpo fragment
page ChooseCoat {
    path: /coats/{coat_id}
    load: GET /api/coats/{coat_id}
    actions: {
        add: {
            on_press: POST /api/totes/{tote_id}/lines
            fields: {
                dye_id: {
                    from: GET /api/coats/{coat_id}/dyes
                    name: DyeView.name
                }
                cut_id: {
                    from: GET /api/coats/{coat_id}/dyes/{dye_id}/cuts
                    name: CutView.name
                    left: CutView.in_stock
                }
            }
            goes_to: /tote
        }
    }
}
```

| Line | What it does |
|---|---|
| `on_press: POST /api/totes/{tote_id}/lines` | Puts the coat in the basket this browser [keeps](#kept-between-visits), making one if there is none. |
| `from: GET /api/coats/{coat_id}/dyes` | Lists the colours of this coat. `{coat_id}` comes from the page's address. |
| `from: GET /api/coats/{coat_id}/dyes/{dye_id}/cuts` | Lists the sizes in the colour they chose, once they have chosen one. |
| `left: CutView.in_stock` | Shows how many are left, and stops someone choosing one that has sold out. |
| `goes_to: /tote` | Opens the basket afterwards. |

- **It asks a bit at a time.** At first the page asks for the colour, and the
  button says "Continue". Pressing it asks for the size too, with the colour
  still chosen, and the button then has its own words. The route is called only
  once everything is answered.
- **An answer can be changed.** With another colour, a size it doesn't come in
  has to be chosen again. One it does come in stays chosen.
- **An answer comes before what depends on it** in `fields:`.

The coat's photo can change to the colour someone chooses. Give each colour a
`photo:`, and have the page's own follow that answer:

```jadpo fragment
page ChooseCoat {
    path: /coats/{coat_id}
    load: GET /api/coats/{coat_id}
    photo: CoatView.photo {
        follows: dye_id
    }
    actions: {
        add: {
            on_press: POST /api/totes/{tote_id}/lines
            fields: {
                dye_id: {
                    from: GET /api/coats/{coat_id}/dyes
                    name: DyeView.name
                    photo: DyeView.photo
                }
                ...
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `photo: CoatView.photo {` | The coat's own [photo](#photos), shown until a colour is chosen. |
| `follows: dye_id` | Shows the photo of the colour they chose in its place. |
| `photo: DyeView.photo` | The photo of each colour, also shown small beside its name. |

- **It changes as soon as they choose,** by [Jadpo's
  script](#pages-with-a-script). With no JavaScript, it changes when they press
  Continue.
- **A colour with no photo** shows the coat's own.
- **The colour's words describe it,** for someone who can't see it: those of
  `photo:` under `dye_id`.
- **The page's address stays the same,** so sharing it opens the page with
  nothing chosen, unless [the page starts with one](#starting-with-the-first).
- **Only a page about one record** has a photo that follows a choice. Naming an
  answer the page doesn't ask for, or one whose choices have no `photo:`, is
  [`page.part_invalid`](../errors/page.part_invalid.md).

### Starting with the first

A shop's page often opens with a colour chosen and its sizes in sight.
`starts_as: Choice.first` chooses the first the route lists:

```jadpo fragment
page ShowCoat {
    path: /coats/{coat_id}
    load: GET /api/coats/{coat_id}
    actions: {
        add: {
            on_press: POST /api/totes/{tote_id}/lines
            fields: {
                dye_id: {
                    from: GET /api/coats/{coat_id}/dyes
                    name: DyeView.name
                    photo: DyeView.photo
                    starts_as: Choice.first
                }
            }
        }
    }
}
```

- **What depends on it is asked for at once,** so the page shows that colour's
  sizes without a press of Continue.
- **Choosing another brings its own sizes,** by [Jadpo's
  script](#pages-with-a-script). A size already chosen stays if the new colour
  has one of the same name that hasn't sold out. With no JavaScript, pressing
  the button asks for a size in the new colour.
- **What they choose is in the page's address,** so a link they share, or the
  page loaded again, opens with it.
- **It is for one choice from a list** that waits for no other answer. On any
  other it is
  [`journey.form_invalid`](../errors/journey.form_invalid.md).

Leave it out where people should stop and choose, such as who a payment goes to.

### Opening a page with a choice made

A list may show each coat in each colour, so whoever presses the green one
expects a green coat. `chosen:` names the questions of the page a row opens that
the row has answered:

```jadpo fragment
page SeeColours {
    path: /colours
    load: GET /api/coats/colours
    each: {
        goes_to: /coats/{coat_id}
        chosen: [dye_id]
    }
}
```

| Line | What it does |
|---|---|
| `goes_to: /coats/{coat_id}` | Opens the coat's own page. |
| `chosen: [dye_id]` | With this row's colour chosen, its photo shown and its sizes listed. |

- **The answer is the row's field of the same name,** or its `id`. A row where
  that field is `none` opens the page with nothing chosen.
- **It is only a start.** The page says what is chosen, and it can be changed.
  Nothing is sent until someone presses the button.
- **A colour that has gone since** is chosen again, as after a press.
- **It works for a journey's form too,** with the form's address in `goes_to:`.
- **It names a question answered with one thing from a list,** one that has
  `from:`. Any other name, or a row's field of another kind, is
  [`page.link_invalid`](../errors/page.link_invalid.md). No address can fill in
  what a page asks someone to type.

## A header and footer
<!-- topic: header-and-footer -->

A site has the same links at the top and the foot of every page. `site:` in
`app.jadpo` lists them:

```jadpo fragment
application {
    site: {
        header: {
            recipes: /recipes
        }
        footer: {
            about: /about
        }
    }
}
```

What the site and its links are called is in `shared/translations/`, since no one
domain has every page:

```jadpo check project=recipe-box file=shared/translations/en_gb.jadpo migrate=initial
translations {
    site: "The Recipe Box" {
        header: {
            recipes: "Recipes"
        }
        footer: {
            about: "About us"
        }
    }
}
```

- **They are on every page Jadpo draws,** a form's steps and signing in among
  them. An app without `site:` has neither.
- **The site's name** is at the top of each page, and after the page's title in
  the browser's tab. It leads to the page at `/`, when the app has one.
- **The link to the page someone is on** is marked, for whoever sees the page and
  whoever hears it read out.
- **On a narrow screen** the header's links are behind a button, "Menu", when
  there are two or more. It opens with no script and from a keyboard. A link that
  [counts something](#how-many-a-link-leads-to) comes after it and stays in view.
  The word is [one of Jadpo's own](10-configuration-and-time.md#jadpos-and-packages-text),
  `page_menu`, which you can reword.
- **Both parts are optional.** `site: {}` gives every page the name alone. What
  else `site:` can hold is under [Getting around](#getting-around).

### Links under headings

A footer with more than a few links reads better in lists, each under a heading.
`links:` under a name makes one:

```jadpo fragment
application {
    site: {
        footer: {
            orders: {
                links: {
                    delivery: /delivery
                    returns: /returns
                }
            }
            follow: {
                links: {
                    pictures: "https://pictures.example/mug-shop"
                }
            }
            terms: /terms
        }
    }
}
```

The words nest the same way: `orders: "Orders" { links: { delivery: "Delivery" } }`.
The lists are side by side, two across on a phone, and a link with no heading
comes under them all.

A link on every page can lead to another site, such as the app's page on a social
network. Its address is written in full, and starts with `https://`. Only the
footer has headings.

### Links with icons

`icon:` puts a picture in front of a link's words, in the header, the sidebar or
the footer:

```jadpo fragment
application {
    site: {
        header: {
            basket: {
                goes_to: /basket
                icon: "shop/basket.svg"
            }
        }
    }
}
```

`"shop/basket.svg"` is `domains/shop/pictures/basket.svg`. `app.jadpo` is in no
domain, so it says which one the file is in.

- **It is drawn in the colour of its link,** light or dark, pointed at or not:
  only its shape counts. Use an SVG, or a PNG with nothing behind it.
- **The words stay.** An icon alone is a guess for many people, and nothing for
  someone who hears the page read out.

### Links for whoever is signed in

A link can be for people who are signed in, or only for those who aren't. A
button can be there too, which is how someone signs out:

```jadpo fragment
application {
    site: {
        header: {
            coats: /coats
            sign_in: {
                goes_to: /account
                shown_to: Viewer.signed_out
            }
            account: {
                goes_to: /account
                shown_to: Viewer.signed_in
            }
            sign_out: {
                on_press: POST /api/session/end
                goes_to: /
                shown_to: Viewer.signed_in
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `shown_to: Viewer.signed_out` | Only people who aren't signed in see the link. Without `shown_to:`, everyone does. |
| `goes_to: /account`, under `sign_in:` | A page only someone signed in may open. Opening it signed out [asks them to sign in](#signing-in-from-a-page), then brings them to it. |
| `shown_to: Viewer.signed_in` | Only people who are signed in see it. |
| `on_press: POST /api/session/end` | Makes it a button, which calls this route. The route is the app's own, and its action calls [`sessions.end()`](08-identity.md#starting-and-ending-a-session). |
| `goes_to: /` | On a button, the page whoever pressed it is taken to. It is needed, since the button is on every page. |

Its words are where the others are, such as `sign_out: "Sign out"`.

- **Hiding a link protects nothing.** Anyone can type an address. What a page
  shows is kept by its route's sign-in and policy, whoever sees a link to it.
- **Signed in means a browser session that still works.** One that has ended or
  run out is signed out, and so is an API token. An app with no
  `browser_session:` can't use `shown_to:`.
- **Nobody is shown someone else's.** No page is ever kept by a cache that people
  share. With `shown_to:` or a button there, no browser keeps one either, but for
  a form's steps, so that its Back button still works.
- **Each page checks the session once more** when a link asks who is signed in,
  which takes one read.
- **A button here needs nothing said.** Its route has no placeholders and no input
  that must be given, as the same button is on every page. Anything else is
  [`page.link_invalid`](../errors/page.link_invalid.md).
- **Pressing it is safe from other sites,** as
  [any button is](#pressing-a-button). If its route refuses, a page says why.

### How many a link leads to

A link can say how many there are of what it leads to, such as the things in
someone's basket. The number comes from one of the app's own `GET` routes:

```jadpo fragment
application {
    site: {
        header: {
            basket: {
                goes_to: /basket
                count: {
                    from: GET /api/baskets/{basket_id}
                    name: BasketView.thing_count
                }
            }
        }
    }
}
```

| Line | What it does |
|---|---|
| `goes_to: /basket` | The page the link opens, as `basket: /basket` alone would say. |
| `from: GET /api/baskets/{basket_id}` | The route that says how many. `{basket_id}` is what this browser [keeps](#kept-between-visits). |
| `name: BasketView.thing_count` | The field of what it returns that holds the number, an `Int`. |

The link then has words for both, with and without a number:

```jadpo fragment
translations {
    site: "The Coat Shop" {
        header: {
            basket: "Basket" {
                count: "Basket ({thing_count})"
            }
        }
    }
}
```

- **With none, it says its plain words,** "Basket". It does the same while the
  browser keeps no basket, and when the route refuses or fails, so no page is
  lost for want of a number.
- **Looking makes nothing.** A visitor who has added nothing still has no basket.
- **Every page asks the route once more,** a form's steps, signing in and a page
  of words among them. Each counts among the requests a visitor may make in a
  minute, so name a route that answers quickly.
- **It is as new as the page.** A page that [brings itself up to
  date](#pages-that-update-by-themselves) brings the number up to date with it.
- **Its route needs nothing from the page.** Its placeholders can only be what
  the browser keeps, as every page has the same link. Anything else is
  [`page.link_invalid`](../errors/page.link_invalid.md).

### The site's icon

Put a picture called `icon.png` beside `app.jadpo`, and every page has it. A
browser shows it on the page's tab and beside a bookmark, and a phone shows it
when someone adds the site to their home screen. There is nothing else to write.

- **It is a square PNG,** 512 by 512 pixels for preference. From 180 to 1,024 is
  taken, up to 200 KB. Anything else is
  [`page.part_invalid`](../errors/page.part_invalid.md).
- **Make it simple.** A tab shows it 16 pixels wide.
- **A new one is seen at once.** Its address changes when the picture does.

## Getting around
<!-- topic: getting-around -->

A site with many pages needs more than a header. `site:` in `app.jadpo` can also
hold these:

```jadpo fragment
application {
    site: {
        header: {
            advice: /advice
        }
        sidebar: {
            orders: /orders
            coats: /coats
        }
        breadcrumbs: true
        search: /coats
    }
}
```

| Line | What it does |
|---|---|
| `sidebar:` | Links down the side of every page, written as [the header's](#a-header-and-footer) are. |
| `breadcrumbs: true` | Each page leads to those above it, over its title: "Home / Coats /". |
| `search: /coats` | A search at the top of every page, which opens this page with what was typed. |

### A sidebar

The links are down the side on a wide screen, in a row under the header on a
tablet, and in the header's menu on a phone. Their words are under `sidebar:`,
beside `header:`. They can count things and be for whoever is signed in, as any
link there can.

### Breadcrumbs

Jadpo tells which pages are above another by their addresses. Above
`/coats/{coat_id}/sizes` are `/coats/{coat_id}`, `/coats` and `/`, each when the
app has a page there. A page with none above it has no breadcrumbs.

Each is called what a link on every page to the same address calls it. With no
such link it is the page's own title, and the front page, `/`, is "Home". A title
that writes a field, such as `"{name}"`, is left out, because the page above
hasn't been loaded.

### A search on every page

`search:` is the address of a page with [`find_by:`](#general-pages). That page
asks for one text, among whatever else it is searched by, and what someone types
is that answer. A page that asks for no text, or for several, is
[`page.link_invalid`](../errors/page.link_invalid.md).

What it is for, such as `search: "Search coats"`, is among the site's words. It is
in the box until someone types, and is read out by a screen reader.

It opens a page of results and needs no script. A list that changes with each
letter would be [a component](#an-apps-own-components) of your own.

### Choosing a language

When the app is finished in more than one language, the foot of every page lists
them, each in its own words: "English", "Français". There is nothing to write.

- **Until someone picks one,** a page is in the language the browser asks for.
- **What they pick is kept for a year** in that browser, and used by every page
  and by the email with a [sign-in link](#signing-in-from-a-page).
- **They stay where they are.** The same page opens again, in the other language.
- **One in `in_progress:`** isn't listed, as it isn't finished.
- **Two of the same language** say which is which: "Português (Brasil)".

### Going past what every page has

The first thing on every page is a link past the header and the sidebar, "Skip to
main content". It shows once someone reaches it from a keyboard, and a screen
reader reads it out. Every app with `site:` has it.

The words Jadpo says here are [its own](10-configuration-and-time.md#jadpos-and-packages-text),
which you can reword: `page_skip`, and what a screen reader calls the breadcrumbs
and the languages, `page_breadcrumbs` and `page_language`. The front page's name
in the breadcrumbs is `page_home`.

## Kept between visits
<!-- topic: kept-between-visits -->

A shop's visitor fills a basket long before they sign in, and expects it to
be there tomorrow. `keeps:` in `app.jadpo` has each browser hold the `id` of
a record of its own:

```jadpo fragment
application {
    ...
    keeps: {
        hamper_id: {
            made_by: POST /api/picnic/hampers
            lasts: 30d
            renewed_on: [HamperSent]
        }
    }
}
```

| Line | What it does |
|---|---|
| `hamper_id: {` | The placeholder it fills, as the app's routes name it: `/api/picnic/hampers/{hamper_id}`. |
| `made_by: POST /api/picnic/hampers` | The route that makes one. It takes nothing, needs nobody signed in, and returns the new record's `id`. |
| `lasts: 30d` | How long after it was last used the browser forgets it: an hour to 400 days. |
| `renewed_on: [HamperSent]` | The failures that mean this one is finished with. It can be left out. |

Any page's `load:`, `on_press:` or `on_submit:` may then name a route that
needs `{hamper_id}`. This page adds a pot to the visitor's hamper, then shows
it to them:

```jadpo check project=picnic-hampers file=app.jadpo hidden
use picnic/failures { HamperSent }

application {
    apis: {
        main: {
            prefix: /api
        }
    }
    keeps: {
        hamper_id: {
            made_by: POST /api/picnic/hampers
            lasts: 30d
            renewed_on: [HamperSent]
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/stage.jadpo hidden
/// Where a delivery is.
type Stage = Enum {
    packing
    delivered
}
```

```jadpo check project=picnic-hampers file=domains/picnic/entities/hamper.jadpo hidden
/// What someone is choosing.
entity Hamper {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/entities/pot.jadpo hidden
/// Something in a pot.
entity Pot {
    id: Uuid

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/entities/delivery.jadpo hidden
use picnic/types { Stage }

/// A hamper on its way.
entity Delivery {
    id: Uuid
    stage: Stage

    lifecycle: {
        initial: {
            stage: Stage.packing
        }
        transitions: {
            deliver: {
                when: stage == Stage.packing
                set: {
                    stage: Stage.delivered
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/failures/hamper_sent.jadpo hidden
/// It has gone already.
type HamperSent = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=picnic-hampers file=domains/picnic/failures/pot_gone.jadpo hidden
/// There are none left.
type PotGone = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/pot_view.jadpo hidden
use picnic/entities { Pot }

/// A pot.
type PotView = Output {
    id: Pot.id
    name: Text
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/hamper_made.jadpo hidden
use picnic/entities { Hamper }

/// A new hamper.
type HamperMade = Output {
    id: Hamper.id
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/hamper_view.jadpo hidden
use picnic/entities { Hamper }
use picnic/types { PotView }

/// A hamper.
type HamperView = Output {
    id: Hamper.id
    pots: List<PotView>
    pot_count: Int
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/delivery_view.jadpo hidden
use picnic/entities { Delivery }
use picnic/types { PotView, Stage }

/// A delivery.
type DeliveryView = Output {
    id: Delivery.id
    stage: Stage
    pots: List<PotView>
}
```

```jadpo check project=picnic-hampers file=domains/picnic/types/send_input.jadpo hidden
/// Where it goes.
type SendInput = Input {
    street: Text {
        min_length: 1
        max_length: 80
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/list_pots.jadpo hidden
use picnic/entities { Pot }
use picnic/types { PotView }

/// Every pot.
action list_pots() -> List<PotView> {
    return [
        PotView {
            id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
            name: "Chutney"
        },
        PotView {
            id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
            name: "Honey"
        }
    ]
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/start_hamper.jadpo hidden
use picnic/entities { Hamper }
use picnic/types { HamperMade }

/// Makes an empty hamper.
action start_hamper() -> HamperMade {
    return HamperMade {
        id: Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/show_hamper.jadpo hidden
use picnic/entities { Hamper, Pot }
use picnic/types { HamperView, PotView }
use picnic/failures { HamperSent }

/// One hamper.
action show_hamper(hamper_id: Hamper.id) fails HamperSent -> HamperView {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    return HamperView {
        id: hamper_id
        pots: [
            PotView {
                id: Pot.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
                name: "Chutney"
            }
        ]
        pot_count: 1
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/add_pot.jadpo hidden
use picnic/entities { Hamper, Pot }
use picnic/failures { HamperSent, PotGone }

/// Puts a pot in.
action add_pot(hamper_id: Hamper.id, pot_id: Pot.id) fails HamperSent, PotGone -> Unit {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    if (pot_id == Pot.id(Uuid("00000000-0000-4000-8000-0000000000a2"))) {
        reject PotGone
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/send_hamper.jadpo hidden
use picnic/entities { Delivery, Hamper }
use picnic/types { DeliveryView, SendInput, Stage }
use picnic/failures { HamperSent }

/// Sends a hamper somewhere.
action send_hamper(hamper_id: Hamper.id, input: SendInput) fails HamperSent -> DeliveryView {
    if (hamper_id == Hamper.id(Uuid("00000000-0000-4000-8000-0000000000b9"))) {
        reject HamperSent
    }
    return DeliveryView {
        id: Delivery.id(Uuid("00000000-0000-4000-8000-0000000000c1"))
        stage: Stage.packing
        pots: []
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/actions/show_delivery.jadpo hidden
use picnic/entities { Delivery }
use picnic/types { DeliveryView, Stage }

/// One delivery.
action show_delivery(delivery_id: Delivery.id) -> DeliveryView {
    return DeliveryView {
        id: delivery_id
        stage: Stage.packing
        pots: []
    }
}
```

```jadpo check project=picnic-hampers file=policy.jadpo hidden
use picnic

policy {
    actions: {
        picnic.add_pot: [Access.public]
        picnic.list_pots: [Access.public]
        picnic.send_hamper: [Access.public]
        picnic.show_delivery: [Access.public]
        picnic.show_hamper: [Access.public]
        picnic.start_hamper: [Access.public]
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/routes/api_picnic.jadpo hidden
use picnic/entities { Delivery, Hamper, Pot }
use picnic/types { DeliveryView, HamperMade, HamperView, PotView, SendInput }
use picnic/actions { add_pot, list_pots, send_hamper, show_delivery, show_hamper, start_hamper }

/// Hampers and what goes in them.
routes ApiPicnic {
    prefix: /api/picnic

    /// What there is.
    GET /pots {
        authentication: RouteAuthentication.none
        output: List<PotView>
        run: list_pots()
    }

    /// A new hamper.
    POST /hampers {
        authentication: RouteAuthentication.none
        output: HamperMade
        run: start_hamper()
    }

    /// One hamper.
    GET /hampers/{hamper_id: Hamper.id} {
        authentication: RouteAuthentication.none
        output: HamperView
        run: show_hamper(hamper_id)
    }

    /// Puts a pot in it.
    POST /hampers/{hamper_id: Hamper.id}/pots/{pot_id: Pot.id} {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: add_pot(hamper_id, pot_id)
    }

    /// Sends it.
    POST /hampers/{hamper_id: Hamper.id}/send {
        authentication: RouteAuthentication.none
        input: SendInput
        output: DeliveryView
        run: send_hamper(hamper_id, input)
    }

    /// One delivery.
    GET /deliveries/{delivery_id: Delivery.id} {
        authentication: RouteAuthentication.none
        output: DeliveryView
        run: show_delivery(delivery_id)
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/translations/en_gb.jadpo hidden
translations {
    see_pots: "Pots" {
        each: "{name}" {
            actions: {
                add: "Add {name}"
            }
        }
        none: "No pots today."
        links: {
            hamper: "Your hamper"
        }
    }
    see_hamper: "Your hamper has {pot_count} in it" {
        each: "{name}"
        none: "Your hamper is empty"
        links: {
            pots: "More pots"
            send: "Send it"
        }
    }
    have_hamper_delivered: {
        each: "{name}"
        none: "Nothing in it"
        form: {
            steps: {
                where_to: "Where to?" {
                    fields: {
                        street: "Street"
                    }
                }
            }
            check: "Is that right?" {
                send: "Send it"
            }
        }
        stages: {
            packing: "We're packing it"
            delivered: "It's there"
        }
    }
    hamper_sent: "That hamper has gone."
    pot_gone: "There are none of those left."
}
```

```jadpo check project=picnic-hampers file=domains/picnic/journeys/have_hamper_delivered.jadpo hidden
use picnic/entities { Delivery }
use picnic/types { DeliveryView }

/// Sends a hamper to someone.
journey HaveHamperDelivered {
    path: /deliveries/{delivery_id}
    load: GET /api/picnic/deliveries/{delivery_id}

    form: {
        on_submit: POST /api/picnic/hampers/{hamper_id}/send
        steps: {
            where_to: {
                fields: [street]
            }
        }
    }

    rows: DeliveryView.pots

    stages: Delivery.stage {
        packing: {
            waits_for: {
                shop: 1d
            }
        }
        delivered: {
            ends: Ending.goal
        }
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/pages/see_pots.jadpo
/// Every pot.
page SeePots {
    path: /
    load: GET /api/picnic/pots
    each: {
        actions: {
            add: {
                on_press: POST /api/picnic/hampers/{hamper_id}/pots/{pot_id}
                if_refused: {
                    PotGone: {}
                }
                goes_to: /hamper
            }
        }
    }
    links: {
        hamper: /hamper
    }
}
```

```jadpo check project=picnic-hampers file=domains/picnic/pages/see_hamper.jadpo migrate=initial
use picnic/types { HamperView }

/// What someone has chosen.
page SeeHamper {
    path: /hamper
    load: GET /api/picnic/hampers/{hamper_id}
    rows: HamperView.pots
    links: {
        pots: /
        send: {
            goes_to: /deliveries
            button: Button.primary
        }
    }
}
```

`send` is what most people do next, so it looks like a button.

While a browser keeps nothing, `/hamper` shows the page's `none:` words as its
title, with its links, so a page that loads something kept always has them.

- **Looking makes nothing.** The record is made by the first press that needs
  one, so a visitor who only looks, or a search engine, leaves no empty
  records behind.
- **When one is finished with,** a press makes a new one and is tried once more,
  and a page shows its `none:` words. That happens after a failure in
  `renewed_on:`, and after the record's own not-found failure whether it is
  listed or not. The new one is empty, so a route that buys or sends one
  refuses an empty one.
- **It is a cookie** that no script can read, sent only to this site. It holds
  the `id` and nothing else.
- **It isn't a sign-in.** Anyone who has the `id` can use it wherever the app's
  routes let anybody in. So its `id` has to be a `Uuid`, which nobody can guess.
  Keep names, addresses and payments on a record with an owner.
- **Signing out doesn't let go of it.** On a shared computer the next person sees
  the same hamper.

`goes_to: /hamper` on a button opens another page once the press has worked. Its
placeholders come from the page's own address. A journey's button can't have
one: its page shows the record's next stage.

## Boards
<!-- topic: boards -->

A `board` is a page people work from, such as the orders a kitchen has to
cook. It shows a card for each record its route returns, with what can be done
to it at the stage it is at. It goes in `pages/`, one to a file.

```jadpo check project=workshop-board file=app.jadpo hidden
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

```jadpo check project=workshop-board file=domains/cycles/types/overhaul_stage.jadpo hidden
/// Where an overhaul is.
type OverhaulStage = Enum {
    queued
    underway
    mended
}
```

```jadpo check project=workshop-board file=domains/cycles/entities/overhaul.jadpo hidden
use cycles/types { OverhaulStage }

/// A bicycle to put right.
entity Overhaul {
    id: Uuid
    cyclist: Text
    due: CalendarDate
    stage: OverhaulStage

    lifecycle: {
        initial: {
            stage: OverhaulStage.queued
        }
        transitions: {
            begin: {
                when: stage == OverhaulStage.queued
                set: {
                    stage: OverhaulStage.underway
                }
            }
            sign_off: {
                when: stage == OverhaulStage.underway
                set: {
                    stage: OverhaulStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/entities/bike_part.jadpo hidden migrate=initial
use cycles/entities { Overhaul }

/// A part an overhaul needs.
entity BikePart {
    id: Uuid
    overhaul_id: Overhaul.id {
        on_delete: OnDelete.cascade
    }
    label: Text
    fitted: Bool

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/types/bike_part_row.jadpo hidden
use cycles/entities { BikePart }

/// A part on a card.
type BikePartRow = Output {
    pick: [BikePart.id, BikePart.label, BikePart.fitted]
}
```

```jadpo check project=workshop-board file=domains/cycles/types/overhaul_row.jadpo hidden
use cycles/entities { Overhaul }
use cycles/types { BikePartRow }

/// An overhaul on the board.
type OverhaulRow = Output {
    pick: [Overhaul.id, Overhaul.cyclist, Overhaul.due, Overhaul.stage]
    bike_parts: List<BikePartRow>
}
```

```jadpo check project=workshop-board file=domains/cycles/queries/overhauls_to_do.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }

/// The overhauls the workshop has, soonest first.
query overhauls_to_do() -> List<OverhaulRow> {
    from: Overhaul
    order: [Overhaul.due asc]
    limit: 200
    include: {
        bike_parts: {
            via: BikePart.overhaul_id
            order: [BikePart.label asc]
            limit: 20
        }
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/failures/overhaul_moved.jadpo hidden
/// Someone else moved it on first.
type OverhaulMoved = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=workshop-board file=domains/cycles/actions/begin_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Starts an overhaul.
action begin_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.begin(overhaul_id) {
        conflict: {
            Overhaul.begin: OverhaulMoved
        }
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/actions/sign_off_overhaul.jadpo hidden
use cycles/entities { Overhaul, OverhaulNotFound }
use cycles/failures { OverhaulMoved }

/// Says an overhaul is done.
action sign_off_overhaul(overhaul_id: Overhaul.id) fails OverhaulMoved, OverhaulNotFound {
    attempt Overhaul.sign_off(overhaul_id) {
        conflict: {
            Overhaul.sign_off: OverhaulMoved
        }
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/actions/fit_bike_part.jadpo hidden migrate=initial
use cycles/entities { BikePart, BikePartNotFound }

/// Says a part is on the bicycle.
action fit_bike_part(bike_part_id: BikePart.id) fails BikePartNotFound {
    attempt BikePart.update(bike_part_id) {
        set: {
            fitted: true
        }
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/routes/api_overhauls.jadpo hidden
use cycles/entities { BikePart, Overhaul }
use cycles/types { OverhaulRow }
use cycles/actions { begin_overhaul, fit_bike_part, sign_off_overhaul }
use cycles/queries { overhauls_to_do }

/// Overhauls.
routes ApiOverhauls {
    prefix: /api/overhauls

    /// What the workshop has to do.
    GET / {
        authentication: RouteAuthentication.none
        output: List<OverhaulRow>
        run: overhauls_to_do()
    }

    /// Starts one.
    POST /{overhaul_id: Overhaul.id}/begin {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: begin_overhaul(overhaul_id)
    }

    /// Says one is done.
    POST /{overhaul_id: Overhaul.id}/sign-off {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: sign_off_overhaul(overhaul_id)
    }

    /// Says a part is on.
    POST /bike_parts/{bike_part_id: BikePart.id}/fit {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: fit_bike_part(bike_part_id)
    }
}
```

```jadpo check project=workshop-board file=domains/cycles/translations/en_gb.jadpo hidden
translations {
    workshop_board: "Workshop" {
        all: "All"
        sort: "Sort by" {
            due: "Due first"
            cyclist: "Name"
        }
        card: "{cyclist}'s bicycle"
        show: {
            stage: "Stage"
            due: "Due"
        }
        each: "{label}" {
            show: {
                fitted: "Fitted"
            }
            actions: {
                fit: "Fit the {label}"
            }
        }
        actions: {
            begin: "Begin"
            sign_off: "Sign off" {
                needs: "Fit every part first."
            }
        }
        none: "Nothing to put right."
    }
    overhaul_stage: {
        queued: "Waiting"
        underway: "On the stand"
        mended: "Ready to collect"
    }
    overhaul_moved: "Someone has already moved this one on."
    overhaul_not_found: "That overhaul is gone."
    bike_part_not_found: "That part is gone."
}
```

```jadpo check project=workshop-board file=domains/cycles/pages/workshop_board.jadpo
use cycles/types { BikePartRow, OverhaulRow, OverhaulStage }

/// What the workshop has to put right.
board WorkshopBoard {
    path: /workshop
    load: GET /api/overhauls
    count: OverhaulRow.stage
    sort: {
        due: [OverhaulRow.due asc]
        cyclist: [OverhaulRow.cyclist asc]
    }
    show: [stage, due]
    rows: OverhaulRow.bike_parts
    each: {
        show: [fitted]
        actions: {
            fit: {
                on_press: POST /api/overhauls/bike_parts/{bike_part_id}/fit
                at: OverhaulStage.underway
                button: Button.secondary
            }
        }
    }
    actions: {
        begin: {
            on_press: POST /api/overhauls/{overhaul_id}/begin
            at: OverhaulStage.queued
        }
        sign_off: {
            on_press: POST /api/overhauls/{overhaul_id}/sign-off
            at: OverhaulStage.underway
            needs: BikePartRow.fitted
        }
    }
}
```

| Line | What it does |
|---|---|
| `load: GET /api/overhauls` | The route the cards come from, which returns a list. `find_by:` narrows it down, as on [any list](#general-pages). |
| `count: OverhaulRow.stage` | Says how many cards there are at each value of an enum. Pressing one shows only those. |
| `sort: { … }` | The orders the cards can be put in, as on [any list](#general-pages). |
| `show: [stage, due]` | The fields each card shows beside their names. |
| `rows: OverhaulRow.bike_parts` | The list each card holds: a field that is a `List` of an `Output`. |
| `each: { … }` | What a row of that list shows, opens and can have done with it. |
| `actions: { … }` | What can be done with a card. |
| `at: OverhaulStage.queued` | The stage a button is offered at, or a list of them. Without it, the button is on every card. |
| `goes_to: /overhauls/{overhaul_id}` | The page a card opens, if it opens one. |

A board can also have a map above its cards, with a pin for each:
[`map:`](#on-a-journey-a-board-or-a-front-page).

A button takes everything [any button](#buttons) does. Its placeholders come
from the row it is in, then from the card. `needs: BikePartRow.fitted` waits until
that is yes for every row on the card.

The words are under the board's name:

```jadpo fragment
workshop_board: "Workshop" {
    all: "All"
    sort: "Sort by" {
        due: "Due first"
        cyclist: "Name"
    }
    card: "{cyclist}'s bicycle"
    show: {
        stage: "Stage"
        due: "Due"
    }
    each: "{label}" {
        show: {
            fitted: "Fitted"
        }
        actions: {
            fit: "Fit the {label}"
        }
    }
    actions: {
        begin: "Begin"
        sign_off: "Sign off" {
            needs: "Fit every part first."
        }
    }
    none: "Nothing to put right."
}
```

| Words | What they are | Needed |
|---|---|---|
| the board's own, and its `say:` | Its title, and the text under it. | `say:` is optional |
| `card:`, and its `say:` | What a card is called, and the text under it. | yes; `say:` is optional |
| `all:` | What every card is called, beside how many there are. | yes, with `count:` |
| `sort:`, and each order's name under it | What is said before the orders, and each of them. | yes, with `sort:` |
| `none:` | What a board with no cards says. | yes |

`show:`, `each:`, `actions:`, `find_by:`'s words and `links:` are worded as on
[any page](#general-pages). A card whose list is empty says nothing of it.

- **A button only goes where it can work.** When its action moves a record's
  [lifecycle](05-data.md#lifecycle) on, offering it at a stage that move doesn't
  start from is
  [`journey.button_stage`](../errors/journey.button_stage.md), which says what
  to write in `at:`.
- **What was picked is in the address,** as in
  `/workshop?_only=underway&_sort=due`. A press comes back to the same cards in
  the same order, and two people can each keep a view of their own.
- **Counts are of what the route returned,** so `count:` and `sort:` need a
  `List`, not a `Page`. Give its query a `limit:` that covers a busy day.
- **Two people may press at once.** The second is told what the failure's words
  say, and sees the card as it is now.
- **The board is as it was when it was opened,** until it has `refresh_on:`
  ([Pages that update by themselves](#pages-that-update-by-themselves)).

## Pages that update by themselves
<!-- topic: live-pages -->

With `refresh_on:`, a page someone has open changes by itself when something
happens. It names a [WebSocket route](07-http.md#websockets) that sends the
messages of a [channel](12-jobs-and-events.md#channels), and each message
brings the page up to date. A journey, a page and a board can each have it.

```jadpo check project=ferry-times file=app.jadpo hidden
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

```jadpo check project=ferry-times file=domains/harbour/types/minutes_late.jadpo hidden
/// How late a ferry will be.
type MinutesLate = Int {
    min: 0
    max: 720
}
```

```jadpo check project=ferry-times file=domains/harbour/entities/sailing.jadpo hidden
use harbour/types { MinutesLate }

/// A ferry leaving today.
entity Sailing {
    id: Uuid
    ferry: Text
    minutes_late: MinutesLate

    policy: {
        create: [Access.public]
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=ferry-times file=domains/harbour/types/sailing_row.jadpo hidden
use harbour/entities { Sailing }

/// A sailing on the quay's screen.
type SailingRow = Output {
    pick: [Sailing.id, Sailing.ferry, Sailing.minutes_late]
}
```

```jadpo check project=ferry-times file=domains/harbour/types/sailing_changed.jadpo hidden
use harbour/entities { Sailing }

/// Which sailing changed.
type SailingChanged = Output {
    id: Sailing.id
}
```

```jadpo check project=ferry-times file=domains/harbour/queries/todays_sailings.jadpo hidden
use harbour/entities { Sailing }
use harbour/types { SailingRow }

/// Every sailing, by ferry.
query todays_sailings() -> List<SailingRow> {
    from: Sailing
    order: [Sailing.ferry asc]
    limit: 100
}
```

```jadpo check project=ferry-times file=domains/harbour/translations/en_gb.jadpo hidden
translations {
    quay_screen: "Today's sailings" {
        each: "{ferry}" {
            show: {
                minutes_late: "Minutes late"
            }
        }
        none: "No sailings today."
    }
}
```

`domains/harbour/pages/quay_screen.jadpo`:

```jadpo check project=ferry-times file=domains/harbour/pages/quay_screen.jadpo
/// What the screen on the quay shows.
page QuayScreen {
    path: /quay
    load: GET /api/sailings
    refresh_on: WEBSOCKET /api/sailings/live
    each: {
        show: [minutes_late]
    }
}
```

`domains/harbour/routes/api_sailings.jadpo`:

```jadpo check project=ferry-times file=domains/harbour/routes/api_sailings.jadpo
use harbour/types { SailingRow }
use harbour/queries { todays_sailings }
use harbour/channels { SailingsChanged }

/// Sailings.
routes ApiSailings {
    prefix: /api/sailings

    /// Today's.
    GET / {
        authentication: RouteAuthentication.none
        output: List<SailingRow>
        run: todays_sailings()
    }

    /// Hears each change to them.
    WEBSOCKET /live {
        authentication: RouteAuthentication.none
        subscribe: SailingsChanged
    }
}
```

`domains/harbour/channels/sailings_changed.jadpo`:

```jadpo check project=ferry-times file=domains/harbour/channels/sailings_changed.jadpo
use harbour/types { SailingChanged }

/// A sailing has changed.
type SailingsChanged = Channel {
    message: SailingChanged
}
```

An action that changes a sailing sends to the channel, and every open screen
shows it once the change is saved:

`domains/harbour/actions/delay_sailing.jadpo`:

```jadpo check project=ferry-times file=domains/harbour/actions/delay_sailing.jadpo
use harbour/entities { Sailing, SailingNotFound }
use harbour/types { MinutesLate, SailingChanged }
use harbour/channels { SailingsChanged }

/// Says how late a ferry will be, and tells the quay.
action delay_sailing(sailing_id: Sailing.id, minutes: MinutesLate) fails SailingNotFound -> Unit {
    var sailing: Sailing = attempt Sailing.update(sailing_id) {
        set: {
            minutes_late: minutes
        }
    }
    SailingsChanged.send(
        SailingChanged {
            id: sailing.id
        }
    )
}
```

```jadpo check project=ferry-times file=policy.jadpo hidden migrate=initial
use harbour

policy {
    channels: {
        harbour.SailingsChanged: [Access.public]
    }
}
```

A placeholder in `refresh_on:` comes from the page's own address, so a page
about one order hears only that order:
`refresh_on: WEBSOCKET /api/orders/{order_id}/live`.

- **A message only says that something changed.** The page never shows what it
  holds. It is asked for again from its own route, as whoever is looking at it,
  so the page shows nobody more than the route gives them.
- **Whoever may subscribe can read the message itself,** with their browser's own
  tools. Give the channel's messages an `id`, or nothing private at all.
- **Only a change that sends a message is shown.** An action that doesn't send
  one leaves open pages as they are until the next message.
- **Each open page asks for itself again,** at most about once a second however
  many messages come. A channel whose messages reach 500 open pages is 500
  requests, so give the channel a `key:` where people look at different things.
- **What someone is doing is kept,** as [a page with a
  script](#pages-with-a-script) keeps it: their place, what they have typed,
  and what they have picked on a board. Its buttons are pressed without
  leaving it.
- **A page nobody is looking at waits,** and is brought up to date when someone
  comes back to it.
- **After a dropped connection** the page listens again by itself, waiting
  longer after each failed try, up to a minute. Then it shows whatever it
  missed.
- **Whoever can open the page should be able to open the socket.** Someone it
  refuses still has the page, which then changes only when they open it again.
- **Without JavaScript,** the page works, and changes when it is opened again.

A `refresh_on:` that names anything but one of the app's `WEBSOCKET` routes with
a `subscribe:`, or whose placeholder isn't in the page's `path:`, is
[`journey.route_invalid`](../errors/journey.route_invalid.md).

## An app's own components
<!-- topic: page-components -->

Some parts of an app no general tool can draw, such as a board whose errands are
dragged from pile to pile. You write that part yourself, as a component: HTML
that the server draws, and a script that brings it to life. The rest of the page
stays Jadpo's.

A component is files in its domain's `components/` folder, with one name. One
that only draws, such as [a chart](#sizes-and-movement), needs no script.
This one shows a board. `piles.jadpo` says what it is given and what it may do:

```jadpo check project=errand-board file=app.jadpo hidden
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

```jadpo check project=errand-board file=domains/errands/failures/pile_closed.jadpo hidden
/// The pile takes no more errands.
type PileClosed = Failure {
    kind: FailureKind.conflict
    message: "That pile is closed."
}
```

```jadpo check project=errand-board file=domains/errands/entities/pile.jadpo hidden
/// A pile of the board.
entity Pile {
    id: Uuid
    title: Text
    closed: Bool

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=errand-board file=domains/errands/entities/errand.jadpo hidden
use errands/entities { Pile }

/// Something to be done.
entity Errand {
    id: Uuid
    pile_id: Pile.id {
        on_delete: OnDelete.cascade
    }
    title: Text

    policy: {
        read: [Access.public]
        update: [Access.public]
    }
}
```

```jadpo check project=errand-board file=domains/errands/types/errand_view.jadpo hidden
use errands/entities { Errand }

/// An errand, as the board shows it.
type ErrandView = Output {
    pick: [Errand.id, Errand.title]
}
```

```jadpo check project=errand-board file=domains/errands/types/pile_view.jadpo hidden
use errands/entities { Pile }
use errands/types { ErrandView }

/// A pile, and the errands in it.
type PileView = Output {
    pick: [Pile.id, Pile.title]
    errands: List<ErrandView>
}
```

```jadpo check project=errand-board file=domains/errands/types/move_errand.jadpo hidden
use errands/entities { Pile }

/// Where an errand goes.
type MoveErrand = Input {
    pile_id: Pile.id
}
```

```jadpo check project=errand-board file=domains/errands/queries/see_piles.jadpo hidden
use errands/entities { Errand, Pile }
use errands/types { PileView }

/// The board's piles, and what is in each.
query see_piles() -> List<PileView> {
    from: Pile
    order: [Pile.title asc]
    limit: 20
    include: {
        errands: {
            via: Errand.pile_id
            order: [Errand.title asc]
            limit: 100
        }
    }
}
```

```jadpo check project=errand-board file=domains/errands/actions/move_errand_to.jadpo hidden
use errands/entities { Errand, ErrandNotFound, Pile, PileNotFound }
use errands/types { MoveErrand }
use errands/failures { PileClosed }

/// Moves an errand to a pile that is open.
action move_errand_to(
    errand_id: Errand.id,
    input: MoveErrand
) fails ErrandNotFound, PileNotFound, PileClosed -> Unit {
    var pile: Pile = attempt Pile.get(input.pile_id)
    if (pile.closed) {
        reject PileClosed
    }
    attempt Errand.update(errand_id) {
        set: {
            pile_id: input.pile_id
        }
    }
}
```

```jadpo check project=errand-board file=domains/errands/routes/api_piles.jadpo hidden
use errands/types { PileView }
use errands/queries { see_piles }

/// The board.
routes ApiPiles {
    prefix: /api/piles

    /// Its piles.
    GET / {
        authentication: RouteAuthentication.none
        output: List<PileView>
        run: see_piles()
    }
}
```

```jadpo check project=errand-board file=domains/errands/routes/api_errands.jadpo hidden
use errands/entities { Errand }
use errands/types { MoveErrand }
use errands/actions { move_errand_to }

/// Errands.
routes ApiErrands {
    prefix: /api/errands

    /// Puts one in a pile.
    POST /{errand_id: Errand.id}/move {
        authentication: RouteAuthentication.none
        input: MoveErrand
        status: SuccessStatus.no_content
        run: move_errand_to(errand_id, input)
    }
}
```

```jadpo check project=errand-board file=domains/errands/components/piles.jadpo
use errands/types { PileView }

/// Errands in piles, moved by mouse or keyboard.
component Piles {
    takes: [PileView]
    calls: {
        move: [errand_id, pile_id]
    }
    settings: {
        piles_on_screen: 3
    }
}
```

| Line | What it does |
|---|---|
| `takes: [PileView]` | What it shows: the `Output` its page's route returns, in `[ ]` for a list. |
| `move: [errand_id, pile_id]` | A call its script may make, and every name it sends, the ids in the route's path too. |
| `piles_on_screen: 3` | A setting, and what it is when a page doesn't say. It is a whole number, text, `true` or `false`. |

### Its HTML

`piles.html` is drawn on the server, so the board can be read before the script
runs, and without it:

```jadpo check project=errand-board file=domains/errands/components/piles.html
<div class="piles">
  {{ for pile in data }}
  <section>
    <h2 id="pile-{{ pile.id }}">{{ pile.title }}</h2>
    <ul data-pile="{{ pile.id }}" aria-labelledby="pile-{{ pile.id }}">
      {{ for errand in pile.errands }}
      <li data-errand="{{ errand.id }}" draggable="true" tabindex="0">{{ errand.title }}</li>
      {{ /for }}
    </ul>
  </section>
  {{ /for }}
</div>
<p role="status"></p>
```

It is written as [an email's template](16-built-in-services.md#templates) is: `data`
is what the page loaded, `{{ for }}` ends with `{{ /for }}` and `{{ if }}` with `{{ /if }}`, and
the compiler checks every name against `PileView`. `{{ words.<name> }}` writes
one of the component's words.

- **Every value is escaped,** and there is no way to write one that isn't.
- **A value goes in text or in a quoted attribute,** never in a tag's name, a
  comment, `style` or `onclick`. An address starts with written text, as in
  `href="/errands/{{ errand.id }}"`, so a value never chooses the site. Only a
  [`File`'s own link](#a-photo-in-a-component) starts one.
- **In an attribute a value is written plainly,** an id included, so
  `data-position` is `1000` and never `1,000`. One that is read aloud, such as
  `title` or `aria-label`, is written as text is.
- **An enum's value is its words in text, and its own name in an attribute.**
  `data-state="{{ errand.state }}"` is `data-state="late"` in every language, so
  `app.css` can style `[data-state="late"]`. To draw something only for one, compare
  it: `{{ if (errand.state == ErrandState.late) }}`.
- **Every element is closed where it was opened,** in each `if` and `for`.
- **No `script`, `style` or `form`,** nor a `main` or an `h1`, which are the
  page's own. The page draws its title and its `say:` above the component.
- **Everything has words.** A picture, a question or a button with nothing for a
  screen reader to say is [refused](#what-you-draw-yourself).

### A photo in a component

A `File` in what the page loaded is the [link its route
sent](16-built-in-services.md#downloading), so a component can draw it:

```text
{{ if (garment.photo != none) }}
<img src="{{ garment.photo.url }}" alt="{{ garment.name }}">
{{ /if }}
```

| Line | What it does |
|---|---|
| `{{ if (garment.photo != none) }}` | Draws the photo only when there is one. A `File` that is always there needs no `if`. |
| `src="{{ garment.photo.url }}"` | The photo's link, which works for five minutes. It can be an `<a>`'s `href` too. |
| `alt="{{ garment.name }}"` | What someone who can't see it is told. |

`name`, `size` and `type` can be read the same way; `name` may be `none`. Each
link is a new one, so when the page brings itself up to date, a component with a
photo is drawn again.

### A component's pictures

A picture of the app's own is a file in the `pictures/` folder of the component's
domain, and `src` is its name:

```text
<img src="workbench.webp" alt="{{ words.workbench }}">
```

- **The compiler checks that it is there,** and that a browser can show it: a PNG,
  JPEG, WebP or SVG of at most 1,000 KB.
- **Jadpo writes its width and height,** so nothing moves as it arrives. Say your
  own `width` or `height` and it writes neither.
- **Browsers keep it.** Its address changes when the picture does.

### Sizes and movement

A page's policy lets no element have a `style`, so a bar can't be given its width
there. `data-share` says how much of something there is, and `data-of` how much
there could be:

```text
<span class="bar" data-share="{{ pile.done }}" data-of="{{ pile.total }}"></span>
```

`app.css` is then given the share as `--share`, from 0 to 1, for that element and
what is in it:

```css
.bar::before {
    content: "";
    display: block;
    width: calc(var(--share) * 100%);
    height: var(--size-8);
    background: var(--brand);
}
```

- **It needs no script,** so a chart is right for everyone.
- **Each is a number,** an `Int` or a `Decimal`. Without `data-of`, it is of 100.
- **It is exact to a tenth of a percent,** never under 0 or over 1. Write
  the number itself too, for whoever can't see the bar.

`data-motion` makes an element move as its page opens:

| `data-motion` | What the element does |
|---|---|
| `"fade"` | Appears. |
| `"rise"` | Appears as it comes up into place. |
| `"slip"` | Appears as it comes in from the side. |
| `"grow"` | Has its `--share` go up from 0, whatever `app.css` sizes with it. |
| `"count"` | Rolls each digit of the number it holds, and holds nothing else. |

- **Several beside each other come one after another,** the first eight of them,
  and the rest with the last.
- **None of it moves twice.** A page that brings itself up to date shows what is
  new at once.
- **Someone who asks their device for less motion** sees everything in place.
- **A number that rolls is read out and copied as it is.**

Any other movement is a [`@keyframes`](#your-own-css) of your own. For how lists
and whole pages move, see [Movement](#movement).

### Its script

A script is what makes a component do something. Leave it out when there is
nothing to do; `calls:` and `settings:` are for it alone.

`piles.js` has one function, `start`. It is called with the element that holds
the HTML, once the page is there:

```jadpo check project=errand-board file=domains/errands/components/piles.js
function start(el, { words, settings, call }) {
  const status = el.querySelector('[role=status]');
  const piles = [...el.querySelectorAll('[data-pile]')];
  let dragged = null;

  // The errand moves at once, and goes back if the app says no.
  async function move(errand, pile) {
    const from = errand.parentElement;
    const next = errand.nextElementSibling;
    if (!pile || pile === from) return;
    pile.append(errand);
    errand.focus();
    try {
      await call.move({ errand_id: errand.dataset.errand, pile_id: pile.dataset.pile });
      const title = pile.previousElementSibling.textContent;
      status.textContent = words.moved({ errand: errand.textContent, pile: title });
    } catch (error) {
      from.insertBefore(errand, next);
      errand.focus();
      status.textContent = error.message;
    }
  }

  el.addEventListener('dragstart', (event) => { dragged = event.target; });
  el.addEventListener('dragover', (event) => event.preventDefault());
  el.addEventListener('drop', (event) => {
    event.preventDefault();
    const pile = event.target.closest('section')?.querySelector('[data-pile]');
    if (dragged) move(dragged, pile);
    dragged = null;
  });
  el.addEventListener('keydown', (event) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    const errand = event.target.closest('[data-errand]');
    if (!step || !errand) return;
    event.preventDefault();
    move(errand, piles[piles.indexOf(errand.parentElement) + step]);
  });

  const columns = Math.min(settings.piles_on_screen, piles.length || 1);
  el.querySelector('.piles').style.gridTemplateColumns = `repeat(${columns}, 1fr)`;
  status.textContent = words.help;
}
```

`start` names what it needs, and is sent nothing it doesn't name:

| Name | What it is |
|---|---|
| `data` | What the page loaded, as its route answered. |
| `words` | The component's words, in the reader's language. |
| `settings` | Its settings, as this page has them. |
| `call` | Its calls. |

If `start` returns a function, Jadpo calls it when the element is taken away.

**All of `data` is in the page's source** when a script asks for it, drawn or
not, and it makes the page that much larger. So leave out of the `Output` what
the component doesn't need. The piles above need none of it: the script finds
what it wants in the HTML.

**A component leaves some things to Jadpo.** Its script can't use `fetch`,
`import`, `eval`, `innerHTML`, `localStorage`, `location` and others like them,
and `jadpo check` says what to use instead
([`component.script_invalid`](../errors/component.script_invalid.md)). This is a
check and not a sandbox. It finds what is written plainly, and a script written
to get round it can. The script runs as part of your app, for the person who is
signed in, so review one as you would any other code.

### Its page

A page in the same domain uses it with `component:`, in place of `each:`:

```jadpo check project=errand-board file=domains/errands/pages/see_board.jadpo
use errands/components { Piles }

/// Everything to be done.
page SeeBoard {
    path: /board
    load: GET /api/piles
    component: Piles {
        calls: {
            move: POST /api/errands/{errand_id}/move
        }
        settings: {
            piles_on_screen: 4
        }
    }
}
```

| Line | What it does |
|---|---|
| `load: GET /api/piles` | The route it shows, which returns `List<PileView>`, as `takes:` says. |
| `move: POST /api/errands/{errand_id}/move` | The route `call.move` is. The script never learns it. |
| `piles_on_screen: 4` | This page's own setting. |

The compiler holds the two to each other: every call has a route, the route takes
every name sent, and nothing the route needs is left out. A placeholder that is
in the page's own address needn't be sent.

A page about one record can have a component too, beside its `show:` and
`actions:`.

A route may return a `Page` of what a component takes in `[ ]`. The component is
given the items of one page, and Jadpo draws the link to the rest under it, which
the language files call `more:`, as it does [under a list](#general-pages).

When the list has nothing in it, the page says its `none:` words in the
component's place. A component that has something to draw even then takes one
record that holds the list. A page with a component can have `find_by:` and
`sort:` too, and gives the component the list in the order that was picked.

### On a journey's page

A [journey](#journeys) has a component the same way. This one draws a map of
where a parcel has been:

```jadpo fragment
journey FollowParcel {
    path: /parcels/{parcel_id}
    load: GET /api/parcels/{parcel_id}
    component: ParcelMap {
        calls: {
            leave_at: POST /api/parcels/{parcel_id}/safe_place
        }
    }

    stages: Parcel.stage {
        on_its_way: {
            waits_for: {
                courier: 2d
            }
        }
        delivered: {
            ends: Ending.goal
        }
    }
}
```

It is drawn at every stage, under the stage's title and `say:` and above what
`show:` lists and the stage's buttons. To draw something at some stages only,
give the component a `Bool` that says so in what the route returns.

A journey's form doesn't draw it, since there is nothing to show yet.

### Its words

A component holds no words. They are in the domain's language files, under its
name in lower_snake_case:

```jadpo check project=errand-board file=domains/errands/translations/en_gb.jadpo migrate=initial
translations {
    see_board: "The board" {
        none: "Nothing to be done."
    }
    piles: {
        help: "Drag an errand, or move it with the arrow keys."
        moved: "{errand} is in {pile}."
    }
    errand_not_found: "That errand isn't there any more."
    pile_not_found: "That pile isn't there any more."
    pile_closed: "That pile is closed, so the errand went back."
}
```

One with a `{placeholder}` is a function in the script, which fills it in:
`words.moved({ errand: 'Bench', pile: 'Done' })`. Any other is text.

### What a call does

`await call.move({ errand_id, pile_id })` sends the names to the page's own
address, and the server calls the route as it does for a pressed button. So
[where it came from](#pressing-a-button), who is signed in, the route's checks
and its limits all apply. Only the names the page lists can be called.

| What happened | What the script gets |
|---|---|
| It was done | What the route answered, or `undefined` for a route with no output. |
| It was refused | An `Error`, with `code`, `details` and a `message` in your language files' words, ready to show. |
| Nothing came back within 20 seconds | An `Error` with `lost: true`. It may have been done. Calling again with the same names does it once. |
| They are signed out | An `Error`, and the page asks them to sign in. |

- **Calls go one at a time,** in the order they were made.
- **A refusal the script doesn't catch is shown on the page,** so one is never
  silent.
- **Nothing is loaded again after a call.** When the page brings itself up to
  date, a component whose HTML and data are the same as before is left as it is.
  Otherwise it is drawn again and `start` is called again.

### Drawing a question yourself

A form asks each question with a control of Jadpo's own. When a question needs
something else, such as a week with its free mornings, a component can draw it.
`component:` goes beside the question's `from:`:

```jadpo fragment
journey BookVisit {
    ...
    form: {
        on_submit: POST /api/visits
        steps: {
            when: {
                fields: {
                    slot_id: {
                        from: GET /api/slots
                        name: SlotView.starts_at
                        component: WeekOfSlots
                    }
                }
            }
        }
    }
}
```

The component is given everything `from:` lists, so it says `takes: [SlotView]`.
Its script is also given `answer`, which chooses one:

```js
function start(el, { answer }) {
  const mark = () => {
    for (const slot of el.querySelectorAll('button')) {
      slot.setAttribute('aria-pressed', String(slot.value === answer()));
    }
  };
  el.addEventListener('click', (event) => {
    const slot = event.target.closest('button');
    if (slot && answer(slot.value)) mark();
  });
  mark();
}
```

| Call | What it does |
|---|---|
| `answer(id)` | Chooses the one with that `id`, and returns `true`. For one that is gone or was never listed it returns `false` and changes nothing. |
| `answer()` | Returns the `id` that is chosen now, or an empty text. |

- **Jadpo's own choices are still on the page,** hidden once the script has
  begun. Without a script, or when it fails to start, they are shown, so the
  question can always be answered.
- **The question, its hint and what is wrong with an answer** stay Jadpo's, above
  the component.
- **The form works as before.** Its steps, what the route refuses and going back
  don't change, and the server checks the answer as it checks any other.
- **It makes no calls,** since nothing is sent until the whole form is.
- **It draws a question with one answer from a list,** in a journey's form. A
  basket, several answers, something typed and a button's own questions stay
  Jadpo's.

### Its looks

`app.css` can style `.component-piles`, which the component is drawn in, and any
class its HTML or its script writes:

```jadpo check project=errand-board file=app.css
.piles {
    display: grid;
    gap: var(--size-16);
}
```

## Changing how a part is drawn
<!-- topic: changing-parts -->

A component can draw one part of what Jadpo draws and leave the rest alone.
`replaces:` says which part, everywhere it would be drawn:

| `replaces:` | What it draws | `takes:` |
|---|---|---|
| `Part.card` | A record in a list, a grid, a row that slides or a board. | The records' `Output`. |
| `Part.row` | A record in [a table](#a-list-as-a-table). | The records' `Output`. |
| `Part.tag` | A value of an enum, where a page's `show:` names a field that holds one. | The enum. |
| `Part.price` | What something [costs](#prices), and what it did. | Nothing. |
| `Part.header` | The top of every page. | Nothing. |
| `Part.footer` | The foot of every page. | Nothing. |

It has a template and no script. The template says where Jadpo's own pieces go,
each as `{{ jadpo.<piece> }}`, and the page never names the component.

A card is drawn like this:

```jadpo fragment
component MugCard {
    replaces: Part.card
    takes: MugRow
}
```

Its template is `mug_card.html`, which writes anything that isn't one of Jadpo's
pieces from `data`:

```text
<div class="top">{{ jadpo.photo }}</div>
<h2>{{ jadpo.name }}</h2>
{{ if (data.left < 5) }}
<p class="few">{{ words.nearly_gone }}</p>
{{ /if }}
{{ jadpo.price }}
{{ jadpo.buttons }}
```

| Piece | What Jadpo draws there |
|---|---|
| `{{ jadpo.name }}` | What the record is called, which opens its page. Every card has it, in a heading if you write one. |
| `{{ jadpo.say }}` | The text under that, its `say:`. |
| `{{ jadpo.photo }}` | Its [picture](#photos-and-prices). |
| `{{ jadpo.price }}` | Its price, and what it was. |
| `{{ jadpo.facts }}` | The fields in the page's `show:`. |
| `{{ jadpo.buttons }}` | The page's [buttons](#buttons-in-a-list) for the record. A card has it when a page that lists the record has some. |
| `{{ jadpo.rows }}` | The list in a [board](#boards)'s card, needed when it has one. |

- **It is used wherever the type is listed as cards:** a list, a grid, a row that
  slides, a front page's section and a board. The page doesn't name it. A type
  has one at most, so a list that should look different returns an `Output` of
  its own.
- **Pressing anywhere on the card opens the record,** as on Jadpo's own. A link
  the template writes itself is pressed on its own.
- **A piece keeps what Jadpo gives it,** such as links, dialogs and what a screen
  reader is told. A piece the page doesn't have is empty.
- **Each piece is written once, between tags.** It can't go in an attribute, or in
  an element such as a `<p>` or an `<a>` that can't hold it.
- **[A list as a table](#a-list-as-a-table) has rows and no cards,** and they
  are replaced with `Part.row`.
- **`app.css` styles `.component-mug-card`,** which is each card.
- **If the template fails, Jadpo draws the cards itself,** so people can still use
  the page, and the fault is reported.

When the pieces aren't enough, draw the whole list with a component of your own,
named in the page's [`component:`](#its-page).

### A row of a table

Jadpo draws the table and its headings, and the template is one row of it: a
`<td>` for each column and nothing outside them. The first is what the record is
called, then come the fields in the page's `show:`, in order, and last the
buttons when the page has some:

```text
<td>{{ jadpo.name }}{{ jadpo.price }}</td>
<td class="left">{{ jadpo.left }} {{ words.left }}</td>
<td>{{ jadpo.stage }}</td>
<td>{{ jadpo.buttons }}</td>
```

- **Its pieces are `name`, `say`, `photo`, `price` and `buttons`,** as a card's
  are, and each field in the page's `show:` by its own name, such as
  `{{ jadpo.left }}`. A field that has one of those five names is written
  `{{ data.price }}`.
- **Its cells are counted against every table that lists the type.** Two tables
  with different columns need an `Output` each.
- **Jadpo writes each cell's column on it,** so a narrow screen still shows the
  column's name beside the value, and a screen reader still says it.

### A tag

The component is given the value, and its one piece is `name`, what the
language files call it:

```jadpo fragment
component StageTag {
    replaces: Part.tag
    takes: OrderStage
}
```

```text
<i class="dot" data-stage="{{ data }}"></i>{{ jadpo.name }}
```

`app.css` then styles `.dot[data-stage="late"]`. An enum has one such component
at most, and every page that shows it uses that.

### A price

There is one for the whole app. Its pieces are `now`, what something costs, and
`was`, the crossed-out old price, which is empty when there is none:

```text
{{ jadpo.was }} <b>{{ jadpo.now }}</b>
```

It is used on a record's page, in lists and tables, and in what a form lists
before it is sent.

### The header and the footer

There is one of each for the whole app, which needs [`site:`](#a-header-and-footer).
A header's pieces are `name`, the site's name, `links`, and `search`. A footer's
are `links` and `languages`:

```text
<div class="top">
  {{ jadpo.links }}
  <strong>{{ jadpo.name }}</strong>
  {{ jadpo.search }}
</div>
```

- **Everything the site has is put somewhere,** so nobody loses the search box or
  a link because of how a header looks. The compiler says what is missing.
- **The links still fold behind a menu on a narrow screen,** mark the page that is
  open, and count what they count.
- **Jadpo still draws what is around them:** the link past them for keyboards, a
  notice, a sidebar and the links back up.
- **They are the same on every page,** so they have words of their own and no
  `data`.

## Drawing pages
<!-- topic: drawing-pages -->

A page is served at its `path:` by whatever serves the app's routes:
`jadpo dev`, a native deployable or a Worker. A deployable that serves the
API holding the page's `load:` route serves the page too.

Here is a whole app with one page, which says how long the queue is. The page is
in `domains/bakery/pages/queue_now.jadpo`:

```jadpo check project=queue-now file=domains/bakery/pages/queue_now.jadpo
/// How long the queue is.
page QueueNow {
    path: /queue
    load: GET /api/queue
    show: [waiting]
}
```

Its route is in `domains/bakery/routes/api_queue.jadpo`:

```jadpo check project=queue-now file=domains/bakery/routes/api_queue.jadpo
use bakery/types { QueueLength }
use bakery/actions { count_queue }

/// The queue.
routes ApiQueue {
    prefix: /api/queue

    /// How long it is now.
    GET / {
        authentication: RouteAuthentication.none
        output: QueueLength
        run: count_queue()
    }
}
```

What the route returns is in `domains/bakery/types/queue_length.jadpo`:

```jadpo check project=queue-now file=domains/bakery/types/queue_length.jadpo
/// How many people are waiting.
type QueueLength = Output {
    waiting: Int
}
```

To keep the example small, the number is always 3. This is
`domains/bakery/actions/count_queue.jadpo`:

```jadpo check project=queue-now file=domains/bakery/actions/count_queue.jadpo
use bakery/types { QueueLength }

/// Counts the queue.
action count_queue() -> QueueLength {
    return QueueLength {
        waiting: 3
    }
}
```

`policy.jadpo` says who may do that, here anyone:

```jadpo check project=queue-now file=policy.jadpo
use bakery

policy {
    actions: {
        bakery.count_queue: [Access.public]
    }
}
```

The page's words are in `domains/bakery/translations/en_gb.jadpo`:

```jadpo check project=queue-now file=domains/bakery/translations/en_gb.jadpo
translations {
    queue_now: "The queue now" {
        show: {
            waiting: "People waiting"
        }
    }
}
```

And `app.jadpo` puts the API under `/api` and lists the languages:

```jadpo check project=queue-now file=app.jadpo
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

**A time is shown where its reader is.** No browser tells a server its time zone,
so an `Instant` a page or journey shows in `show:` is sent in UTC, as
"4 December 2026 at 23:05 UTC", and [the page's script](#pages-with-a-script)
writes it again in the reader's own, as "5 December 2026 at 08:05 GMT+9". Either
way it names the zone. These stay as they were sent:

- **A `CalendarDate`,** which is the same day everywhere.
- **A `LocalTime` or a `LocalDateTime`,** which is what a clock there reads,
  such as when a shop opens: "09:30", or "4 December 2026 at 09:30", with no
  zone. Its seconds are shown only when it has some.
- **A time inside a sentence or a choice,** such as "Come back at {ready_at}",
  which says UTC. Show the time in `show:` when its reader's own matters.

**What every page is sent with:**

| Header | What it does |
|---|---|
| `Cache-Control: no-store` | No cache keeps a page, which may show one person's record. |
| `Content-Security-Policy` | No script runs but [Jadpo's own](#pages-with-a-script), on a page that has it, no style but Jadpo's is used, nothing loads from another site, a button leads only to this site or the one its [`only:`](#leaving-for-another-site) names, and no other site can put the page in a frame. |
| `X-Content-Type-Options: nosniff` | A browser reads the page only as what it says it is. |
| `Referrer-Policy: same-origin` | Another site isn't told the page's address. |

Text from a record is always shown as text, never read as HTML.

**Pages and scripts are sent compressed,** as gzip, to a browser that reads it,
which every current one does. A page is then about a fifth of the size. On a
Worker, Cloudflare compresses them instead. Someone signed in gets a page as it
is when its address has a `?`, or it answers what they sent: how long such a page
is once compressed could tell somebody watching the network what is on it.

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
- **What depends on an answer** is asked for [once that is
  given](#choosing-before-a-press).

## Showing the result at once
<!-- topic: showing-the-result-at-once -->

A press usually shows its result once the server has answered. For something
small that nearly always works, such as ticking an item off, say what it
changes, and the page shows that as the button is pressed:

```jadpo fragment
page PackForOuting {
    path: /outings/{outing_id}
    load: GET /api/outings/{outing_id}
    rows: OutingView.belongings
    each: {
        actions: {
            pack: {
                on_press: POST /api/outings/{outing_id}/belongings/{belonging_id}/pack
                show_at_once: {
                    packed: true
                }
            }
            leave_behind: {
                on_press: DELETE /api/outings/{outing_id}/belongings/{belonging_id}
                show_at_once: Row.gone
            }
        }
    }
}
```

| Written | What is shown |
|---|---|
| `packed: true` | The row with that field changed. It takes a `Bool`, a value of an enum, or `none` for a field that may be `none`. |
| `show_at_once: Row.gone` | The list without that row, or the board without that card. |

- **The server still decides.** Its answer replaces what was shown, whatever it
  says.
- **If it refuses,** the row goes back to how it was. The page says which
  button it was and why, in the failure's own words. Several refused in a row
  each say so.
- **If nothing answers,** the row goes back and the page says so. With
  [`keep_offline: true`](#pressing-with-no-connection) it stays, with a dashed
  outline, until it can be sent.
- **What is shown early can't be pressed** until the server has answered. Other
  rows can be.
- **It is right with no JavaScript,** when a press loads the page again.

A button on a row, on a card or on a page of one record can have it. A
[journey's](#journeys) can't, since its page says only what has happened. Nor
can a button with `dialog:`, `fields:`, `goes_to:` or `leaves_for:`. The
compiler checks each field and its value, and that the button's action can move
the record to the stage shown.

The server draws each row a second time for every such button, so a long list
with several is a larger page. Leave it off for a payment, or for anything the
server often refuses.

## Pressing with no connection
<!-- topic: pressing-offline -->

A press needs an answer from the server. With no connection, the page says so
and nothing is sent, and the person presses again when they are back. For
something that can wait, such as ticking off a job in a basement, let the page
keep the press and send it later:

```jadpo fragment
journey SeeOverhaul {
    path: /overhauls/{overhaul_id}
    load: GET /api/overhauls/{overhaul_id}
    stages: Overhaul.stage {
        queued: {
            actions: {
                begin: {
                    on_press: POST /api/overhauls/{overhaul_id}/begin
                    keep_offline: true
                }
            }
        }
    }
}
```

- **The page sends it once it can.** Until then the button can't be pressed
  again, and the page says that it is waiting. Other buttons still can be, and
  what is kept is sent in the order it was pressed.
- **It is done once,** however many times it had to be sent.
- **The page doesn't say it is done before it is,** unless the button also has
  [`show_at_once:`](#showing-the-result-at-once). If the server refuses it, the
  page shows why, as for any press.
- **It is kept in that tab,** with whatever the button asked for, through
  loading the page again. The browser asks before the tab is closed, though a
  phone's may not.
- **It is kept for 7 days** for someone signed in, and for 20 hours when nobody
  is. After that the page says it may not have been sent.
- **It belongs to whoever pressed it.** Signing out lets go of what is kept, and
  so does a session that ends or someone else signing in. The next person at
  the same device never sees it or sends it.
- **Leave it off** where a late press would be wrong or surprising: paying,
  or anything with a deadline.

A button with `goes_to:` or `leaves_for:` can't have it, since the page it opens
would appear long after the press. Without JavaScript nothing is kept, and neither is
[a component's call](#what-a-call-does), which fails for its script to handle.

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

When what someone can choose depends on an earlier answer:

- **Changing the earlier answer** keeps the later one if it is still offered.
  Otherwise they are asked for it again.
- **If the route refuses the earlier answer**, as when a colour is no longer
  made, the form goes back to that answer with the failure's words.

What someone agrees to is read from its route each time their answers are
shown. What was on the page is what is sent, so after `back_to: check` they see
what it is now, and sending again agrees to that.

[What each answer is asked with](#what-each-answer-is-asked-with) comes from its
type.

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

## What each answer is asked with
<!-- topic: what-answers-are-asked-with -->

Jadpo picks what suits an answer from its type and its rules. There is nothing
to write:

| Type | What someone sees |
|---|---|
| `Text` | A line. When its `max_length:` is over 200, a box of several lines that counts the characters left. |
| `Int` | A line, with a phone's number keys. When it has a `min:` and a `max:` no more than 100 apart, buttons to add one or take one away. |
| `Decimal` | A line, with a phone's number keys |
| `Email`, `Url` | A line, with a phone's keys for one |
| `CalendarDate`, `LocalTime`, `LocalDateTime` | The browser's own way to pick a date, a time or both |
| `DateRange` | Two dates, "From" and "To" |
| `Bool` | Yes or no. With a `default:`, a switch that starts as that. |
| an enum | Its values to choose from |
| `FileUpload` | A file to choose, or a photo to take on a phone ([Sending a file](#sending-a-file)) |
| another record's id | What `from:` lists, with its price and how many are left. One with none left can't be chosen. |

Seven choices or fewer are all shown, and more are a list that opens. Over 15,
someone can type to search it. When `from:` returns a page of results, only its
first page can be chosen from.

A switch, a slider and a number with buttons start as the field's `default:`,
which is what the route would take if they were left out.

### Sliders, stars and codes

Where the type can't say, `shown_as:` does. `up_to:` makes two answers the ends
of one range, and names the second:

```jadpo check project=hall-hire file=app.jadpo hidden
application {
    display_name: "Halls"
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

```jadpo check project=hall-hire file=domains/halls/types/booking_stage.jadpo hidden
/// Where a booking is.
type BookingStage = Enum {
    asked
    hall_booked
}
```

```jadpo check project=hall-hire file=domains/halls/entities/booking.jadpo hidden migrate=initial
use halls/types { BookingStage }

/// A hall someone asked for.
entity Booking {
    id: Uuid
    stage: BookingStage

    lifecycle: {
        initial: {
            stage: BookingStage.asked
        }
        transitions: {
            finish: {
                when: stage == BookingStage.asked
                set: {
                    stage: BookingStage.hall_booked
                }
            }
        }
    }

    policy: {
        read: [Access.public]
    }
}
```

```jadpo check project=hall-hire file=domains/halls/types/booking_view.jadpo hidden
use halls/entities { Booking }
use halls/types { BookingStage }

/// A booking as who asked for it sees it.
type BookingView = Output {
    id: Booking.id
    hall_name: Text
    stage: BookingStage
}
```

```jadpo check project=hall-hire file=domains/halls/actions/show_booking.jadpo hidden
use halls/entities { Booking }
use halls/types { BookingStage, BookingView }

/// One booking.
action show_booking(booking_id: Booking.id) -> BookingView {
    return BookingView {
        id: booking_id
        hall_name: "a hall"
        stage: BookingStage.asked
    }
}
```

```jadpo check project=hall-hire file=domains/halls/actions/ask_for_hall.jadpo hidden
use halls/entities { Booking }
use halls/types { AskInput, BookingStage, BookingView }

/// Asks for a hall.
action ask_for_hall(input: AskInput) -> BookingView {
    return BookingView {
        id: Booking.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
        hall_name: "a hall"
        stage: BookingStage.asked
    }
}
```

```jadpo check project=hall-hire file=domains/halls/routes/api_halls.jadpo hidden
use halls/entities { Booking }
use halls/types { AskInput, BookingView }
use halls/actions { ask_for_hall, show_booking }

/// Halls.
routes ApiHalls {
    prefix: /api/halls

    /// Asks for one.
    POST / {
        authentication: RouteAuthentication.none
        input: AskInput
        output: BookingView
        run: ask_for_hall(input)
    }

    /// One booking.
    GET /{booking_id: Booking.id} {
        authentication: RouteAuthentication.none
        output: BookingView
        run: show_booking(booking_id)
    }
}
```

```jadpo check project=hall-hire file=domains/halls/translations/en_gb.jadpo hidden
translations {
    hire_hall: {
        form: {
            steps: {
                when: "Where and when" {
                    fields: {
                        hire_days: "Which days?" {
                            hint: "One day is the same day twice."
                        }
                        doors_open: "Doors open"
                        doors_shut: "Doors close"
                    }
                }
                hall: "The hall" {
                    fields: {
                        lowest_price: "Lowest price"
                        highest_price: "Highest price"
                    }
                }
                last: "Nearly there" {
                    fields: {
                        ease_rating: "How easy was this? (optional)"
                        letter_code: "The code in our letter" {
                            hint: "Six digits."
                        }
                    }
                }
            }
            check: "Check your request" {
                send: "Ask for it"
            }
        }
        stages: {
            asked: "We've asked for {hall_name}"
            hall_booked: "It's yours"
        }
    }
}
```

```jadpo check project=hall-hire file=policy.jadpo hidden
use halls

policy {
    actions: {
        halls.ask_for_hall: [Access.public]
        halls.show_booking: [Access.public]
    }
}
```

```jadpo check project=hall-hire file=domains/halls/types/ask_input.jadpo
/// The code in the hall's letter.
type LetterCode = Text {
    min_length: 6
    max_length: 6
    pattern: "[0-9]{6}"
}

/// What someone sends to ask for a hall.
type AskInput = Input {
    hire_days: DateRange
    doors_open: LocalTime
    doors_shut: LocalTime
    lowest_price: Int {
        min: 0
        max: 500
        optional: true
    }
    highest_price: Int {
        min: 0
        max: 500
        optional: true
    }
    ease_rating: Int {
        min: 1
        max: 5
        optional: true
    }
    letter_code: LetterCode
}
```

```jadpo check project=hall-hire file=domains/halls/journeys/hire_hall.jadpo
use halls/entities { Booking }

/// Someone asks for a hall.
journey HireHall {
    path: /halls/{booking_id}
    load: GET /api/halls/{booking_id}

    form: {
        on_submit: POST /api/halls
        steps: {
            when: {
                fields: {
                    hire_days: {}
                    doors_open: {
                        up_to: doors_shut
                    }
                    doors_shut: {}
                }
            }
            hall: {
                fields: {
                    lowest_price: {
                        shown_as: Control.slider
                        up_to: highest_price
                    }
                    highest_price: {
                        shown_as: Control.slider
                    }
                }
            }
            last: {
                fields: {
                    ease_rating: {
                        shown_as: Control.stars
                    }
                    letter_code: {
                        shown_as: Control.code
                    }
                }
            }
        }
    }

    stages: Booking.stage {
        asked: {
            waits_for: {
                hall: 3d
            }
        }
        hall_booked: {
            ends: Ending.goal
        }
    }
}
```

| Write | What someone sees | The field |
|---|---|---|
| `shown_as: Control.slider` | A slider from the least to the most, which says where it is | An `Int` with a `min:` and a `max:` |
| `shown_as: Control.stars` | A star for each number | An `Int` with `min: 1` and a `max:` of 10 or less |
| `shown_as: Control.code` | A box for each character. A phone offers the code from a text message, and spaces are taken out. | `Text` with the same `min_length:` and `max_length:`, from 3 to 12 |
| `up_to: doors_shut` | Both side by side, or one slider with two ends. Nobody gets past it with the end before the start. | The next field in the list, of the same type: `Int`, `Decimal`, `CalendarDate`, `LocalTime` or `LocalDateTime` |

- **A slider is always somewhere,** so one that can be left out needs a
  `default:`. The two ends of a range don't: left at the least and the most,
  they are no answer.
- **`up_to:` lets both ends be the same.** `doors_shut` can't be 17:00 when
  `doors_open` is 18:00. Closing after midnight needs a `LocalDateTime`.
- **They work the same** in a form, in what a button asks for, and in what a
  page is [searched by](#general-pages). A search doesn't check which end is
  first.
- **Every one works without JavaScript,** by keyboard and with a screen reader.
  The buttons, the search, the count and the slider's number come with [a small
  script](#pages-with-a-script).

A form that asks for anything else isn't drawn yet, nor is a button that does:
the page is drawn without it. An `Instant` is one, as someone picks a time in a
time zone, so ask for a `LocalDateTime`. A `FileUpload` is another.

## Sending a file
<!-- topic: sending-a-file -->

A form or a button can ask for a file, such as a photo from a phone's camera. It
works with no JavaScript.

```jadpo check project=pothole-photos file=app.jadpo hidden
application {
    connections: {
        photos: {
            driver: Driver.disk
            path: "/var/lib/council/photos"
        }
    }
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

```jadpo check project=pothole-photos file=domains/streets/types/report_stage.jadpo hidden
/// Where a report is.
type ReportStage = Enum {
    sent
    mended
}
```

Someone reports a pothole with a photo. The photo's store, size and types are
its field's, in `domains/streets/entities/pothole.jadpo`:

```jadpo check project=pothole-photos file=domains/streets/entities/pothole.jadpo
use streets/types { ReportStage }

/// A hole in the road that someone pothole.
entity Pothole {
    id: Uuid
    street: Text
    photo: File {
        store: photos
        max_size: 10mb
        types: [FileType.jpeg, FileType.png]
    }
    stage: ReportStage

    lifecycle: {
        initial: {
            stage: ReportStage.sent
        }
        transitions: {
            mend: {
                when: stage == ReportStage.sent
                set: {
                    stage: ReportStage.mended
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

The report holds a `FileUpload`, in `domains/streets/types/new_pothole.jadpo`:

```jadpo check project=pothole-photos file=domains/streets/types/new_pothole.jadpo
/// What someone sends to report a pothole.
type NewPothole = Input {
    street: Text
    photo: FileUpload
}
```

```jadpo check project=pothole-photos file=domains/streets/types/pothole_view.jadpo hidden
use streets/entities { Pothole }

/// A reported pothole.
type PotholeView = Output {
    pick: [Pothole.id, Pothole.street, Pothole.photo, Pothole.stage]
}
```

```jadpo check project=pothole-photos file=domains/streets/queries/find_pothole.jadpo hidden
use streets/entities { Pothole, PotholeNotFound }
use streets/types { PotholeView }

/// One pothole.
query find_pothole(pothole_id: Pothole.id) fails PotholeNotFound -> PotholeView {
    from: Pothole
    where: Pothole.id == pothole_id
    missing: PotholeNotFound
}
```

An action gives the photo somewhere to go, and a route runs it, as for [any
upload](16-built-in-services.md#uploading). They are
`domains/streets/actions/photo_slot.jadpo` and
`domains/streets/routes/api_potholes.jadpo`:

```jadpo check project=pothole-photos file=domains/streets/actions/photo_slot.jadpo
use streets/entities { Pothole }

/// Where a photo of a pothole goes.
action photo_slot() -> UploadSlot {
    return Pothole.photo_upload()
}
```

```jadpo check project=pothole-photos file=domains/streets/actions/report_pothole.jadpo hidden migrate=initial
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }

/// Keeps what someone reports.
action report_pothole(input: NewPothole) -> PotholeView {
    var pothole: Pothole = Pothole.create {
        set: {
            street: input.street
            photo: input.photo
        }
    }
    return PotholeView {
        id: pothole.id
        street: pothole.street
        photo: pothole.photo
        stage: pothole.stage
    }
}
```

```jadpo check project=pothole-photos file=domains/streets/routes/api_potholes.jadpo
use streets/entities { Pothole }
use streets/types { NewPothole, PotholeView }
use streets/actions { photo_slot, report_pothole }
use streets/queries { find_pothole }

/// Potholes.
routes ApiPotholes {
    prefix: /api/potholes

    /// Where a photo goes: ten a minute from one address.
    POST /slots {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 10
            within: 1m
            by: RateLimitKey.ip
        }
        output: UploadSlot
        run: photo_slot()
    }

    /// Reports one.
    POST / {
        authentication: RouteAuthentication.none
        input: NewPothole
        output: PotholeView
        run: report_pothole(input)
    }

    /// One of them.
    GET /{pothole_id: Pothole.id} {
        authentication: RouteAuthentication.none
        output: PotholeView
        run: find_pothole(pothole_id)
    }
}
```

```jadpo check project=pothole-photos file=domains/streets/translations/en_gb.jadpo hidden
translations {
    mend_road: {
        form: {
            steps: {
                pothole: "Where is it?" {
                    fields: {
                        street: "Street"
                        photo: "A photo of it"
                    }
                }
            }
            check: "Check your report" {
                send: "Send it"
            }
        }
        stages: {
            sent: "We'll mend it"
            mended: "It's mended"
        }
    }
    pothole_not_found: "We can't find that report."
}
```

The form names that route in `from:`, in `domains/streets/journeys/mend_road.jadpo`:

```jadpo check project=pothole-photos file=domains/streets/journeys/mend_road.jadpo
use streets/entities { Pothole }

/// Someone reports a pothole and hears when it is mended.
journey MendRoad {
    path: /potholes/{pothole_id}
    load: GET /api/potholes/{pothole_id}

    form: {
        on_submit: POST /api/potholes
        steps: {
            pothole: {
                fields: {
                    street: {}
                    photo: {
                        from: POST /api/potholes/slots
                    }
                }
            }
        }
    }

    stages: Pothole.stage {
        sent: {
            waits_for: {
                council: 14d
            }
        }
        mended: {
            ends: Ending.goal
        }
    }
}
```

| Line | What it does |
|---|---|
| `photo: FileUpload` | The answer is a file. |
| `output: UploadSlot` | The route gives a file somewhere to go, and keeps nothing itself. |
| `rate_limit: {` | How many files one address may send. |
| `from: POST /api/potholes/slots` | Where the page gets a place for the photo. For a choice, `from:` lists what there is to choose. For a file, it is where the file goes. |

The page says what it takes, from the field: "JPEG, PNG. Up to 10 MB."

| When | What happens |
|---|---|
| a file is too large, or isn't one of the `types:` | The page says so beside the question, and keeps the other answers. Nothing is stored. The type is told from the file's first bytes, never its name. |
| another answer is wrong | The file is kept and named, so nobody chooses it again. They can remove it, or choose another in its place. |
| the form has more steps | The file waits until the last one is sent. |
| the form is never finished | The file is deleted after a day. |

**Files from strangers.** The file goes to your app, which passes it to the
store. Before it reads any of the file, it checks:

1. How many requests the sender has made.
2. That the form was sent from your site.
3. That the page asks for this file, at this step or button.
4. That the route in `from:` lets this person have a slot, by its own sign-in,
   policy and `rate_limit:`.

If any of these fails, nothing is stored. A route with no `rate_limit:` allows 20
files a minute from each person signed in, or each address when nobody is. On
Workers each isolate counts those 20 for itself, so write a `rate_limit:` there.

A file that waits can be used only from the browser that sent it. The page holds
a sealed note of it, never the upload's `token`, and a cookie,
`__Host-jadpo_files`, says which browser it is. The cookie holds a random
number and goes when the browser closes.

**What the compiler checks.** `from:` names a `POST` route that returns an
`UploadSlot`, takes no `input:`, and needs nothing in its path but what the
page's address has or the browser [keeps](#kept-between-visits). Its action gives
a slot for one field, whose `max_size:` is 100 MB or less. Otherwise it is
[`journey.form_file`](../errors/journey.form_file.md).

**How long a file may take.** Jadpo sets these limits, and there is nothing to
write:

| Limit | What it is |
|---|---|
| The slowest a file may come | 300 kB in every 30 seconds. That suits a poor phone connection, where a 10 MB photo takes about 17 minutes. |
| The longest a file may take | An hour. |
| The rest of the form | 30 seconds in all, as for any form. |
| Files arriving at once | Eight from each person signed in, or each address when nobody is. |

A file that comes too slowly is given up, and nothing of it is kept. A ninth
file is not taken, and the page asks the sender to try again in a minute.

With the S3 driver, each file is held in memory on its way. A server has room for
200 MB at once, and an isolate on Workers for 20 MB, so keep a page's
`max_size:` to 10 MB or less there. Someone sending several files at once has at
most half the room. A file held there may take 20 minutes, and has 5 minutes
more once 10 MB of it has come. When there is no room, the page asks the sender to try again
in a minute. With the disk driver a file goes to the disk as it arrives.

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
- **Someone who comes from another site,** such as a payment site, stays signed
  in. The browser doesn't say who they are on that first visit, so Jadpo opens
  the page again by itself. A browser that doesn't do that shows a "Continue"
  link.
- **It only goes back to this site.** An address on another site is ignored,
  and they go to `/`.
- **It never says whether an address has an account.** The page says the same
  for every address.
- **Every limit is the sign-in routes' own,** since the page calls them as your
  own frontend would.
- **If a session ends** while a page is open, pressing a button asks them to
  sign in and doesn't press it. Sending a form shows that they need to sign in,
  and the browser's back button returns to their answers.
- **An app of your own** is asked the same as data, and keeps a token in place of
  a cookie ([Signing in from an app](#signing-in-from-an-app)).
- **Your own sign-in page is used instead** if one of the app's routes or
  journeys is at `/sign-in`, or at the path in `magic_link:`'s `link:`. It gets
  the address to go back to as `?return_to=`.

The words come in `en_gb` and `en_us`, and you change them as you do [a form's
own](#filling-in-a-form).

## When a page goes wrong
<!-- topic: when-a-page-goes-wrong -->

When opening a page, pressing a button or sending a form ends in a fault, Jadpo
saves a report of it, with nothing to turn on. It is one line in the
deployment's log, and holds what an agent who wasn't there needs to make the
fault happen again:

- which page it was, and what someone did on it
- each of the app's routes the page called, and what each answered
- what the one that went wrong read, so `jadpo replay` can run it again

Text is never in it as it was, whether typed or in a record: a stand-in of the
same shape is. So is one for each number and date typed for that request, and for
each in a field with the name of one your pages ask for. Two kinds of number and
date can still be there, and `personal:` hides them: [what is
hidden](17-debugging-and-review.md#a-pages-report) says which. The same fault is
reported once, not once a visitor. A refusal the app meant, such as "that time
is taken", isn't reported.

[A page with a script](#pages-with-a-script) also reports what goes wrong in the
browser: that script or a component's stopping with an error, and an answer
arriving that is older than the one on the page. The report has two halves. The
browser says what was pressed, which answers arrived and in what order, and its
time zone, language and size. The server adds [what it had sent the
page](17-debugging-and-review.md#what-the-browser-saw). An error of a browser
extension's isn't reported.

It also reports a page that is wrong though every answer succeeded: a component
that still shows what it did before, a box that lost what was saved, or an answer
that was out of date ([how it
tells](17-debugging-and-review.md#a-page-that-is-wrong-though-nothing-failed)).
`jadpo replay` opens the page in Chrome on your machine and does it again, and
`jadpo test new --from-event` [keeps it as a
test](17-debugging-and-review.md#keeping-a-browsers-report-as-a-test).

Set `JADPO_RECORD_FAILING_REQUESTS=false` to turn reports off, or `true` to
record refusals too. [A page's report](17-debugging-and-review.md#a-pages-report)
says what is in one and how to replay it.

## Pages with a script
<!-- topic: pages-with-a-script -->

Most pages are sent no JavaScript at all. A page is sent Jadpo's script only
when something on it can stay up to date, or be sent, without loading the page
again: a page with [a component](#an-apps-own-components),
with [`refresh_on:`](#pages-that-update-by-themselves), with a
button that has [`keep_offline: true`](#pressing-with-no-connection) or
[`show_at_once:`](#showing-the-result-at-once), with a
[photo that follows a choice](#choosing-before-a-press), with a button that [asks
in a dialog](#asking-first), with [a map](#a-map-on-a-page), or with a [time to write in its reader's
zone](#drawing-pages).

A page with [an answer that a script makes easier to
give](#what-each-answer-is-asked-with), such as a slider or a long list, is sent
another, `/_jadpo/fields-<hash>.js`, of about 3 KB compressed. It asks your app
for nothing.

Every page works without it. If JavaScript is off or the file doesn't arrive,
each button is still an ordinary form and each link an ordinary link. The one
exception is a dialog in a browser from before 2026, which only the script can
open.

A page with the script is sent, besides [what every page
is](#drawing-pages):

| What | Why |
|---|---|
| One file, `/_jadpo/page-<hash>.js`, about 13 KB compressed | Your app serves it, and a browser keeps it until a release changes it. |
| The component's script, `/_jadpo/<domain>-<name>-<hash>.js` | Kept the same way. Its comments are sent too. |
| `script-src` in its policy, with each file's hash | Those files run and nothing else does, whatever else your app serves. |
| `connect-src 'self'` in its policy | The script can ask your app for a page, and no other site. |
| `jadpo-page`, a header with the release's hash | The script takes in only a page Jadpo drew, and loads one from a newer release whole. |
| `jadpo-sent`, a header with an id, a time, a digest of the data and how often the page checks itself, also on the script's element | If something goes wrong in the browser, [its report](#when-a-page-goes-wrong) says which answers the page had. The page sends the first id back as `jadpo-seen`. |
| `jadpo-check`, a header the script sends | It marks a request for another copy, made only to compare with the page. |
| `jadpo-unsettled`, a header on some refusals | What was pressed may still be done, so pressing again sends the same key. |

**When the page brings itself up to date,** the person keeps their place, the
text they have marked, and whatever they have typed. Everything else is
the server's. If there is no longer anywhere to put what they typed, the page
says there is a newer version and leaves it to them to load it.

**When a button is pressed,** the page sends what the browser would have sent,
and shows what the server answers, a refusal included. It can't be pressed
twice while that runs. If the connection drops, the page says so and keeps what
was typed, and pressing again does it once.

What changes is read out by a screen reader when it next pauses, and the focus
stays where it is unless the person pressed something. What the script says is
[Jadpo's own words](10-configuration-and-time.md#jadpos-and-packages-text), which
you can reword.

A form of several steps is always sent by the browser, so its Back button goes
from step to step.

## How pages look
<!-- topic: how-pages-look -->

Every page comes styled, with nothing to set up: one column that fits a phone
or a desktop, a green main button, and light or dark as the reader's device
asks.

- **It is sent inside the page,** about 5 KB compressed, so a first visit
  waits for nothing else before it is drawn. The page's policy lets in that
  style and no other.
- **Its typeface, Hanken Grotesk, is served by your app,** never a font
  service: 62 KB, which a browser fetches once and keeps. The device's own is
  shown until it arrives, and for an alphabet it doesn't have.
- **Colour is never the only sign.** A mistake has an icon and words, and is
  beside the answer it is about.
- **Text can be made larger** in the browser, and everything grows with it.
- **Someone who asks their device for less motion** sees none.

### Keeping a look

Jadpo's look will change over time, and yours shouldn't change because you
upgraded. So each look has a number, and an app keeps the one it names:

```jadpo check project=kept-look file=app.jadpo
application {
    theme: {
        look: 1
    }
}
```

- **There is one so far.** When there is a newer one, your pages stay as they
  are until you write its number.
- **With no `look:` an app has the first,** for good.
- **A new part of a page comes in every look,** and so does a fix for something
  that couldn't be read or used.
- **Your brand colour, `app.css` and your own components** go on top of whichever
  look you have. Look at your pages again when you change it.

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

### Movement

Nothing on a page moves by itself until you ask. `motion:` says what does:

```jadpo check project=motion file=app.jadpo
application {
    theme: {
        motion: {
            pages: Motion.fade
            lists: Motion.rise
            sections: Motion.rise
        }
    }
}
```

| Line | What moves |
|---|---|
| `pages: Motion.fade` | One page fades into the next. A browser that can't do it shows the next page at once. |
| `lists: Motion.rise` | The rows, cards or table rows of a list come one after another as the page opens. |
| `sections: Motion.rise` | Each section of [a page of words](#a-front-page) comes as someone scrolls to it. A browser that can't do it shows them in place. |

- **`Motion.rise` comes up into place, and `Motion.fade` only appears.** Pages have
  `Motion.fade` alone.
- **It is short:** under half a second for each, and a long list is never waited
  for.
- **It needs no script,** and someone who asks their device for less motion sees
  none of it.
- **A component's own parts** move with [`data-motion`](#sizes-and-movement).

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

The header and footer stay one width, `72rem`, whatever page they are on. When
your own pages have another width, give them the same one:
`.site > div, .foot > ul { max-width: var(--shop) }`.

Your CSS always wins over Jadpo's, whatever the selectors. It is sent inside
the page with its comments left out.

**What you can style:** any element, such as `h1` and `main`, and these
classes, which stay the same from release to release:

| Class | What it is |
|---|---|
| `.page-<name>` | Every page of one journey, or a general page: `PlaceOrder` is `.page-place-order`. Jadpo's sign-in page is `.page-sign-in`. |
| `.buttons` | The row of a page's buttons |
| `.primary`, `.secondary`, `.destructive`, `.quiet` | A main button, one beside it, one that deletes or cancels, and one that goes back |
| `.accordion`, `.tabs`, `.columns` | Parts of a page closed under their headings, parts with one of them open, and parts side by side |
| `.others` | What else can be done with a row |
| `.explain` | The "?" that opens what explains a field |
| `.dialog`, `.side` | A panel a button opens over the page, and one at its side |
| `.link` | A button that looks like a link |
| `.needs` | Why a button can't be pressed yet |
| `.step` | "Step 1 of 3" |
| `.field`, `.label`, `.hint` | One question, its label and its hint |
| `.choices`, `.choice`, `.price`, `.left`, `.none` | What there is to choose from, one of them, its price, how many are left, and that there are none |
| `.combo`, `.at` | A list that can be searched, and the choice the arrow keys are on |
| `.switch`, `.stepper`, `.minus`, `.plus` | A yes or no that starts as one, a number with buttons, and the two buttons |
| `.slide`, `.ends`, `.over` | A slider, the least and the most under it, and the low end of a range when it is on top |
| `.range` | The two ends of a range |
| `.stars`, `.code` | Stars to choose, and a code in boxes |
| `.wrong`, `.refused` | A mistake beside its answer, and a refusal above the page |
| `.basket`, `.line`, `.name`, `.count`, `.total` | What is in a basket or can be added to it, one of them, its name, how many, and what they come to |
| `.first` | A button nobody sees, so that pressing return goes on |
| `.answers` | Every answer, before it is sent |
| `.facts` | The fields a page shows, each beside its name |
| `.find`, `.rows`, `.more` | What a list is searched by, its rows, and the link to the next ones |
| `.done`, `.notice`, `.turns` | What a press did, what every page says above the site's name, and several of those that take turns |
| `.filters` | What folds a list's search away on a phone |
| `.breadcrumbs`, `.sidebar`, `.search`, `.languages`, `.skip` | [What gets people around](#getting-around): the links above a page's title and down its side, the search, the languages, and the link past them |
| `.site`, `.home`, `.nav`, `.icon`, `.foot`, `.groups` | The top of every page, the site's name in it, its links, a link's icon, the foot of every page, and the lists under headings there |
| `.photo` | A record's picture, or the space left where one is missing from a list |
| `.map` | A map, or the links there are in its place |
| `.photos` | Several pictures of a record, and the small ones under them |
| `.cost` | What a record costs, with its old price in an `s` |
| `.brief` | Choices with short names, side by side |
| `.links` | A page's links to other pages |
| `.front`, `.beside`, `.picked` | The large top of a front page, a section with a picture beside its words, and one that lists records |
| `.picture` | One of the app's own pictures |
| `.component-<name>`, and the classes it writes | [A component](#an-apps-own-components) of the app's own: `ErrandPiles` is `.component-errand-piles`. |
| `.found` | How many a list has |
| `.across`, `.arrows` | A row that slides, and the arrows under it |
| `.records` | A list drawn as a table |
| `.grid`, `.messages`, `.own` | A list's `.rows` as cards, or as messages, and one of the reader's own |
| `.attached` | A link to a file |
| `.tag` | An enum's value |
| `.person` | A `.photo` of someone, or their initials |
| `.timeline`, `.chart` | The stages a record has been through, and a chart |
| `.board`, `.counts`, `.sorts` | A board's cards, how many there are at each stage, and the orders they can be put in |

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

For a part of a page Jadpo can't draw, write
[a component](#an-apps-own-components).

## On phones and the web
<!-- topic: page-platforms -->

A page is described once for the web, iOS and Android. Jadpo draws it on the web,
and in [an app for Android](#an-app-for-android). **It makes no app for iPhones
yet**: what you write about `ios` is checked, and an app you make yourself is told
it when it asks for [a page as data](#a-page-as-data).

A page is on every platform until it says otherwise. `supported_platforms:` lists
those it is on, and is always a list:

```jadpo check project=platforms file=app.jadpo hidden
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

```jadpo check project=platforms file=domains/shop/pages/hours.jadpo hidden
/// When the shop is open.
page Hours {
    path: /hours
}
```

`domains/shop/pages/press_office.jadpo`:

```jadpo check project=platforms file=domains/shop/pages/press_office.jadpo
/// For journalists, who come from a search.
page PressOffice {
    path: /press
    supported_platforms: [Platform.web]
}
```

On a platform a page isn't on, there is no such page: its address answers 404.

`platform_overrides:` says what differs on one platform. `none` takes a part away,
and anything else replaces the whole part or adds it. Here the phones have no link
to the page they don't have:

`domains/shop/pages/welcome.jadpo`:

```jadpo check project=platforms file=domains/shop/pages/welcome.jadpo
/// Where everyone starts.
page Welcome {
    path: /
    links: {
        hours: /hours
        press: /press
    }
    platform_overrides: {
        ios: {
            links: {
                press: none
            }
        }
        android: {
            links: {
                press: none
            }
        }
    }
}
```

Each part is named as the page nests it, so a button at a stage of a journey is
`stages: { placed: { actions: { cancel: none } } }`.

| In | What may differ |
|---|---|
| A page, a board or a journey | A part it shows, such as `show:`, `photo:`, `map:` or `layout:`, a button, a link, a `component:`, and what `each:` holds |
| A journey's form | One of its `steps:`, or a refusal in `if_refused:` |
| `site:` | A link in `header:`, `sidebar:`, `footer:` or `notices:` |
| A `component` | What one of its `settings:` is |

The rest is the same everywhere: the address, what the page loads, who may open it
and the stages a record goes through. For more than that, write two pages, each
with its own `supported_platforms:`. They may have the same `path:` when they are
never on the same platform.

### Words that differ on a platform

A page's words may differ too, such as "Tap" on a phone for "Click" on the web. Say
so in the language file, under the same name, `platform_overrides:`. Here it is for
the page above, in `domains/shop/translations/en_gb.jadpo`:

```jadpo check project=platforms file=domains/shop/translations/en_gb.jadpo
translations {
    welcome: "Welcome" {
        links: {
            hours: "Click for when we're open"
            press: "For journalists"
        }
        platform_overrides: {
            android: {
                links: {
                    hours: "Tap for when we're open"
                }
            }
        }
    }
    hours: "When we're open"
    press_office: "For journalists"
}
```

| Line | What it does |
|---|---|
| `platform_overrides: {` | Holds what this page says differently, at the end of the page's own words. |
| `android: {` | The platform: `web`, `ios` or `android`. |
| `links: {` | What is inside nests as the page's words do, with the same names. |
| `hours: "Tap for when we're open"` | What the link says on Android, in place of the page's own words. |

For a title, write it after the platform: `android: "Welcome in" { ... }`.

- **Everything else stays as it is.** Only the words you write there change.
- **Each language decides for itself.** One that says nothing else for Android says
  there what it says everywhere. So a language whose word suits both needs nothing.
- **It is for pages, boards, journeys, components and `site:`.** Emails, failures and
  [Jadpo's own text](10-configuration-and-time.md#jadpos-and-packages-text) are the
  same everywhere.
- **It may write what the page's own words may,** such as `{name}`.
- **A translation service is sent each one,** as
  `shop.welcome.platform_overrides.android.links.hours`. A translation is stale once
  the words it was made from change, as any other is.

Words for a platform that doesn't show them are
[`translation.member_unknown`](../errors/translation.member_unknown.md).

### What the compiler checks on each platform

Every check of a page runs on what each platform ends up with. A form there still
asks for all its route needs, and nothing leads to a page that isn't there. A
problem that isn't on every platform the page is on says where it is, such as "On
Android, `Hours` isn't there to open".

One language file has the words for every platform, so a button only one of them
has needs its words too, among the page's own. A mistake in the two items themselves is
[`page.platform_invalid`](../errors/page.platform_invalid.md).

## An app for Android
<!-- topic: android-app -->

`jadpo pages android` makes an app of your pages, for Android phones. It draws each
page with the phone's own buttons, lists, questions and menus, so there is nothing
to design and no second copy of a page to keep up to date. Change a page on your
server and the app shows the change the next time it is opened.

Say what a phone knows the app by, in `app.jadpo`:

```jadpo check project=android-app file=app.jadpo
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=android-app file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome"
}
```

```jadpo check project=android-app file=domains/shop/pages/welcome.jadpo hidden
/// Where everyone starts.
page Welcome {
    path: /
}
```

`application_id:` tells your app from every other on a phone and in the Play Store.
It is usually your web address backwards, and **it can never change once the app is
published**. Everything else comes from what you have already said:

| In the app | Comes from |
|---|---|
| Its name | `display_name:` |
| Its icon | [`icon.png`](#the-sites-icon), or a plain one in your brand colour |
| Its colours, light and dark | [`theme: { brand: }`](#your-brand-colour) |
| The page it opens on | The page at `/`, or else the first link in `header:` |
| Its menu, search and languages | [`site:`](#a-header-and-footer) |
| What it says itself, such as "Try again" | [Jadpo's own words](10-configuration-and-time.md#jadpos-and-packages-text), or yours in their place. In a language Jadpo has no words for, `jadpo check` lists the ones to write. |

If your pages ask people to sign in, the app does it with the code in an email, or
with a provider such as Google. That needs `api_token: {}` in `authentication { }`,
and `magic_link:` or `providers:` in its `sign_in:`
([Signing in from an app](#signing-in-from-an-app)). `jadpo check` tells you if
either is missing.

Someone who has a passkey for your site can use it in the app, on Android 14 and
later. Say what the app is [signed with](#opening-links-in-the-app), and have
`passkey:` in `sign_in:`. A phone asks your site about that over `https://`, so a
passkey can't be tried with `jadpo dev`.

A provider's page opens in the phone's browser, which then goes back to the app.
There is nothing to add at the provider: the address it returns to is
[the one your site uses](08-identity.md#providers).

### Trying it

With `jadpo dev` running, make the app, then build it onto a phone that is plugged
in or an emulator:

```sh
jadpo pages android
cd build/android
adb reverse tcp:3000 tcp:3000
./gradlew installDebug
```

`jadpo` writes a whole Android project to `build/android`, which Android Studio opens
too. Building it needs Android's own tools, which Android Studio installs, and not
`jadpo`. `adb reverse` lets the phone reach `jadpo dev` on your machine.

**Don't edit what is in `build/android`.** It is written again each time.

### Making it for customers

Say where your pages are served:

```sh
jadpo pages android --site https://shop.example.com
```

The app then reads its pages from there and nowhere else, and only over `https://`.
Build it with `./gradlew bundleRelease`, and sign it with a key of your own, as
[Android describes](https://developer.android.com/studio/publish/app-signing). Each
commit you build from is a later version than the one before, which the Play Store
asks for.

### Opening links in the app

A link to one of your pages, in an email or a message, can open in the app. So can
the page a payment site sends people back to. Say what the app is signed with:

```jadpo check project=android-links file=app.jadpo
application {
    display_name: "Leaf"
    phone_apps: {
        android: {
            application_id: "com.leaf.shop"
            certificates: [
                "14:6D:E9:83:C5:73:06:50:D8:EE:B9:95:2F:34:FC:64:16:A0:83:42:E6:1D:BE:A8:8A:04:96:B2:3F:CF:44:E5"
            ]
        }
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=android-links file=domains/shop/translations/en_gb.jadpo hidden
translations {
    welcome: "Welcome"
}
```

```jadpo check project=android-links file=domains/shop/pages/welcome.jadpo hidden
/// Where everyone starts.
page Welcome {
    path: /
}
```

`certificates:` is the SHA-256 of each certificate the app is signed with. It is no
secret. Anyone can sign an app that says it is yours, and this is how a phone knows
which one is. List each that applies:

| The app comes from | Its SHA-256 is |
|---|---|
| The Play Store | In the Play Console, under app signing. Google signs what it hands out, so this isn't the key you upload with. |
| `./gradlew installDebug`, on your own phone | Printed by `./gradlew signingReport` in `build/android` |

Then run `jadpo pages android` again, and deploy. Your server tells phones about the
app at `/.well-known/assetlinks.json`, which needs no route of yours. A phone reads
it when the app is installed, so deploy first.

- Only the pages the app has open in it. One that is
  [only on the web](#on-phones-and-the-web) opens in the browser, and so does
  the link that signs someone in, which is for the browser that asked for it.
- A browser sometimes keeps a page it was sent to, and that browser may not be signed
  in. On an Android phone, its sign-in page then starts with **Open in the app**,
  which goes straight to the page they came for. With no app on the phone, it opens
  the Play Store.
- `http://localhost` can't be checked by a phone, so there it asks each time which app
  to use.

### What is different on a phone

| On the web | In the app |
|---|---|
| A dialog | Comes up from the bottom of the screen |
| A table | A card for each row, with what its columns are called |
| A map | The places, each opened in the phone's own map app |
| A link to another site, or a button that [leaves for one](#leaving-for-another-site) | Opens in the phone's browser, over the app. The page is read again when they close it. |
| A page that [updates by itself](#pages-that-update-by-themselves) | Is read again every 10 seconds while it is open |
| A [component of your own](#an-apps-own-components) | The same component, in its place on the page |
| A press [with no connection](#pressing-with-no-connection), for a button with `keep_offline: true` | Is kept, and sent once the phone has a connection again, with the app closed too |
| Your `app.css` and the parts you draw yourself | Drawn the phone's way, in your brand colour |

To leave a page out of the app, or change part of one,
[say so on the page](#on-phones-and-the-web).

Someone stays signed in for 30 days. What signs them in is locked by a key the phone
never lets out, goes to your site alone, and is in no backup. If the phone loses its
connection, the app says so and keeps what they have typed.

A component of your own is shown as the web has it, with your `app.css`, and its
calls are sent by the app. It is never given what signs someone in, so a picture in it
that only someone signed in may see isn't shown. A question of a form that
[a component draws](#drawing-a-question-yourself) is asked the phone's way.

What is kept for later belongs to whoever pressed it, for as long as
[on the web](#pressing-with-no-connection). The app says that it is waiting, and what
came of it. If it was let go of, it says that it may not have been sent.

### What the app can't do yet

- Show a notification.
- Add a passkey. Someone adds theirs on your site, and can then use it in the app.

## A page as data
<!-- topic: page-as-data -->

The address of a page answers an app with what the page says, as JSON, in place of
HTML. The app draws it with its phone's own buttons and lists. Nothing is written
in your project for it.

[The Android app](#an-app-for-android) Jadpo makes reads exactly this. Version 1 may
still change until that app has been in a release.

### Asking for one

An app sends a `GET` to the page's own address, with this `Accept`:

```text
Accept: application/vnd.jadpo.page+json; version=1; platform=ios
```

`platform` is `ios` or `android`. The page is then as that platform has it, with
its [`platform_overrides:`](#on-phones-and-the-web) applied. The welcome page
above answers an iPhone with this:

```json
{
  "version": 1,
  "page": "Welcome",
  "language": "en-GB",
  "title": "Welcome",
  "parts": [
    {
      "kind": "links",
      "links": [{ "to": "/hours", "words": "When we're open" }]
    }
  ]
}
```

It is the same request in every other way. The page's route is called as the same
person, with the same policy, limits and refusals, and the words are in the
language [the reader's phone asks for](10-configuration-and-time.md).

| Answer | When |
|---|---|
| The page's own status, as JSON | The page, or why its route refused, in its own words |
| 401 with `sign_in` | Someone has to sign in first. `sign_in` is the address of the page that does it, [which the app asks for in the same way](#signing-in-from-an-app). It isn't there when an app can't sign anyone in. |
| 404 | There is no such page on that platform |
| 406 `invalid_request` | The `Accept` names a version there isn't, or no platform |

The version is there so that a newer server can go on answering an older app.

### What is in it

What says nothing is left out, so a name that isn't there means no, none or empty.

| Name | What it holds |
|---|---|
| `title`, `parts` | The page itself. Each part has a `kind`, such as `say`, `facts`, `rows`, `buttons` or `form`, in the order the web shows them. |
| `sends` | On a button, a choice or a form: the names and values that go when it is pressed |
| `asks` | What a button, a form or a search asks. Each has a `name` to answer by, a `label`, and what kind of answer it is. |
| `after` | What a button that [shows its result at once](#showing-the-result-at-once) makes of the page |
| `site` | [What every page has around it](#a-header-and-footer): its links, search and languages |
| `done`, `about` | What the last press said, and what the page is about |
| `at` | Beside a time: the moment itself, for the app to write in the reader's own time zone |

**A component of your own isn't words or buttons,** so an app can't draw it. It is
marked `"web_view": true`, with its name and the data it is `given`. Its `document` is
the component by itself as HTML, for the app to show in a web view at the page's own
address. A script in it can send nothing by itself. It hands each call to
`window.jadpoApp` on Android, or to the message handler `jadpoApp` on an iPhone, as
JSON with `call`, `sent`, `key` and `number`. The app sends the first three to the
page's address as `_call`, `_sent` and `_key`, and then runs `jadpo.answer(number, got)`
in the web view. `got` holds the `status`, the answer's `json`, and `unsettled: true` if
the answer had the header `jadpo-unsettled`. It is `null` when none came back.

A card, a row or a price you draw yourself is sent as its
values, with `drawn_by` and the component's name, and an app may draw those as it
draws any other.

### Signing in from an app

A browser keeps a cookie. An app keeps an [API token](08-identity.md#api-tokens)
instead, and sends it with each request as `Authorization: Bearer <token>`. Keep it
where the phone keeps secrets: the Keychain on an iPhone, or a file locked by a key
from Android's Keystore.

An app signs someone in by the code in an email, or with a provider. That needs
`api_token: {}` in `authentication.jadpo`, and `magic_link:` or `providers:` in its
`sign_in:`. If an API your pages call lists its
`authentication:`, it has to list `api_token` too.

The sign-in page is a page like any other, so an app that can draw a form can
already draw it:

1. `GET` the address in `sign_in`. It asks for an `address`.
2. Send that form. The page that answers asks for the `code` in the email.
3. Send that one. A right code answers with the token, and where they were going:

```json
{ "version": 1, "token": "jadpo_token_…", "goes_to": "/orders" }
```

A wrong address or code answers with the page again and why, as it does in a
browser. The limits on codes and emails are the same too.

**With a provider,** such as Google, the sign-in page has a button in `buttons`.
Only an app for Android is offered one, and only when `application_id:` says what the
app is called, because that is how the browser finds it:

1. Press the button. The answer has where to go, and what will end the sign-in:

```json
{
  "version": 1,
  "leaves_for": "https://accounts.google.com/…",
  "comes_back": { "to": "/sign-in", "sends": [{ "name": "binding", "value": "…" }] }
}
```

2. Keep `comes_back` where the token is kept, and open `leaves_for` in the phone's
   browser, never in a web view of the app's own. Google refuses those.
3. The browser opens the app at `com.leaf.shop://signed-in?state=…&code=…`, by its
   `application_id:`. It has `error` in place of `code` if they were turned away.
4. Send everything in `sends`, with that `state` and `code` or `error`, to `to`. The
   answer is the token, as above, or the sign-in page and why.

What is in `sends` is known to the app alone, so another app that learns the `code`
can't sign in with it. A sign-in lasts ten minutes and ends once.

**With a passkey,** the sign-in page has a button that says `"needs": "passkey"`.
Leave it out if the phone can't ask for one. It is there for an app for Android
when `sign_in:` has `passkey:` and the app has its
[`certificates:`](#opening-links-in-the-app):

1. Press the button. The answer has `asks_passkey`, which is what the site asks for,
   and a `comes_back` as above.
2. Give `asks_passkey` to the phone's Credential Manager, as JSON. It shows the
   passkeys the person has for your site.
3. Send everything in `sends`, and what the phone answered as `credential`, to `to`.
   If it had none to give, send `error` in its place, and the page says so.

Your server accepts the answer only from an app signed with one of your
`certificates:`, as it accepts a browser's only from your own site.

The token lasts 30 days. After that, or once it is ended, a page answers 401 with
`sign_in` again, and the app should forget the token.

### Sending from an app

Everything an app needs to send is in the page. To press a button or send a form,
`POST` to the page's own address with the same `Accept`, and a body of
`application/x-www-form-urlencoded` that holds:

- each name and value in `sends`, on the form and on the button pressed
- an answer for each question in `asks`, by its `name`

A button on every page, such as one to sign out, has the address to send to in `to`.

| Answer | What the app does |
|---|---|
| 200 with `goes_to` | It worked. Open the page at that address. |
| 200 with `leaves_for` | Open that address in a browser, such as a payment site's. Never send the token there. |
| A page | Draw it. It is the form's next step, or the same page with why it was refused. |
| 401 with `sign_in` | Nothing was done. Sign them in, then open the page again. |

A browser is redirected where an app is told `goes_to`. Following a redirect, an app
could lose its token on the way, or open another site unseen. Beside either address
there can be:

- `done`: the words the button has for [once it has
  worked](#saying-that-it-worked)
- `signed_out`: the session has ended, so forget the token

Sending the same page's button or form twice does it once, as in a browser.

**Something [kept between visits](#kept-between-visits),** such as a
basket, is still a cookie. The app keeps it and sends it back, as most phones'
own HTTP libraries do.

**An app sends no `Origin`.** Every browser does when it posts, so a request with
an `Origin` or a `Sec-Fetch-Site` of another site is refused, whatever it asks for.

### What an app can't do yet

- **Add a passkey.** That needs a browser's session, since a passkey outlives the
  token that would have added it.
- **Sign in with a provider or a passkey from an iPhone.** Where a provider is the
  only way in, `sign_in` isn't there.
- **Open the email's link.** It opens in the phone's browser, and signs that in.
- **Be signed in by an action of yours** that calls `sessions.start`. An app is
  sent no session's cookie.

## Made for everyone
<!-- topic: made-for-everyone -->

A page has to work for someone who can't see it, who uses a keyboard, or who is
on a phone with a poor signal. Jadpo sees to that for what it draws, and the
compiler checks part of what you draw yourself.

### What Jadpo draws

Every kind of page Jadpo draws is opened in Chrome whenever Jadpo changes, at a
phone's width in light colours and a desktop's in dark. A change is refused when
one of them:

- has a fault that [axe](https://github.com/dequelabs/axe-core) finds, such as
  text too pale to read, or an answer with no label. Its menus, dialogs and
  folded parts are opened too.
- scrolls sideways, down to 320 pixels wide
- is over 60 KB compressed, with no pictures or scripts counted
- waits for a script or a style sheet before it is drawn, or loads anything from
  another site
- has a picture with no room kept for it, so the page would move as it arrives

### What you draw yourself

In a component's template the compiler refuses these, as
[`component.name_missing`](../errors/component.name_missing.md):

| What | What gives it words |
|---|---|
| An `img` | `alt`. Write `alt=""` for one that only decorates. |
| An `input`, `select` or `textarea` | A `label` with words, or `aria-label`. A `placeholder` isn't enough, since it goes as someone types. |
| A `button`, a link or a `summary` | The words in it, a picture in it with an `alt`, or `aria-label`. |

Anything with `hidden` or `aria-hidden="true"` is left alone, since nobody meets
it until your script shows it.

Two more are refused as
[`component.template_invalid`](../errors/component.template_invalid.md):

- **A `tabindex` above 0,** which a keyboard would come to before everything else
  on the page
- **More than 1,000 KB of the app's own pictures loaded at once.** Add
  `loading="lazy"` to those lower down the page, and a browser fetches each as
  someone nears it.

### Checking your own pages

Your `app.css`, your components and your scripts change what Jadpo draws, and only
a browser can tell what they did. This opens your pages in one, and holds them to
[the same list](#what-jadpo-draws) as Jadpo's own:

```sh
jadpo pages check
```

It needs Chrome or Chromium on your machine, and the database `jadpo dev` runs
with. Here an app's CSS has made the names in a list too pale:

```text
Checked
  About                    /about
  SeeHuts                  /huts
  ShowHutPage              /huts/corrie  /huts/glen  /huts/loch

✗ failed  Text is too close in colour to what is behind it
  page      SeeHuts at /huts
  element   <a href="/huts/corrie">corrie</a>, and 3 more like it
  colours   #cccccc on #ffffff, 1.6 to 1, and 4.5 to 1 is needed
  screen    a phone in light
  next      Change one of the two colours, in `app.css` or in `theme:` in
            `app.jadpo`
  check     color-contrast

Not checked
  ShowPlan  /plans/{slug}  no page that was checked links to one

✗ pages check failed  1 fault · 3 pages at 5 addresses · 1 not checked · 3.3 s

→ jadpo pages check /plans/{slug}  checks it, with a real value for each blank
```

- **It names the page, the element and the screen.** For two colours, it gives
  both, and how far apart they have to be. What one change would put right is told
  once, with the first three pages it is on.
- **It finds your pages itself.** It starts at every page whose address has no
  blank in it, and follows their links to the rest. At most three addresses of one
  page are checked, and 100 in all. It asks for 300 at most, those with nothing to
  check among them, and says when it stopped.
- **Name a page it can't find.** One that nothing links to, or whose list is empty,
  is under "Not checked". Give it an address: `jadpo pages check /orders/ORD-1042`.
  Only the addresses you give are checked then.
- **`--as <user id>` opens them as that user,** for pages that need someone signed
  in. No session is made, so none is left behind.
- **The pages are in the app's default language,** so the words of any other aren't
  checked.
- **It changes nothing.** No button is pressed and no form is sent. What a script
  sends is refused, so a component may show its own message for that. Nothing the
  app writes as a page opens is kept, and no email is, not even in the inbox of
  `jadpo dev`.
- **It sends nothing from your machine.** A provider's answer and a model's are made
  up, also for the calls `development: { sandbox: }` lets through in `jadpo dev`. What
  the app keeps in Redis starts empty. Files come from your machine's disk, as in
  `jadpo dev`.
- **The database is one on your machine,** as it is now. So fill it first, for
  example with [`jadpo seed`](14-tooling.md#jadpo-seed): an empty list has no rows
  to check. One anywhere else is refused, and so is an app that keeps records in
  D1.
- **Only the browser it opened is answered,** and that browser can reach nothing but
  your pages. So a map's own pictures are missing from it.
- **No other command opens a browser.** Nothing runs this for you, and `jadpo ci`
  leaves it out.

The accessibility rules are axe-core's. Jadpo fetches it from npm the first time and
keeps it in its cache folder. `AXE` names a copy to use instead, for a machine with
no network, and `CHROME` names a browser.

### What isn't checked

- **What `app.css` and your scripts do,** by `jadpo check`. Only
  [your brand colour](#your-brand-colour) is adjusted to stay readable, and
  [`jadpo pages check`](#checking-your-own-pages) looks at the rest.
- **What comes after a press or a form is sent,** such as a later step of a form.
- **Whether words make sense.** `alt="picture"` passes.
- **How long a page takes,** which depends on your data and where the app runs.

So try each page you change with a keyboard alone, and with a screen reader.

## What is built
<!-- topic: pages-built -->

A feature not built yet is `toolchain.not_built_yet` where it is written.

| Feature | Status |
|---|---|
| `journey`, its address, its route and its stages | Built, and drawn. |
| A journey's words, in each language | Built, and drawn. |
| A journey's form, with choices and baskets | Built, and drawn. |
| What is about to be sent, listed as the answers are checked, `check:` | Built, and drawn. |
| A journey's buttons | Built, and drawn. |
| A button that leaves for another site, `leaves_for:` | Built. |
| `sidebar:`, `breadcrumbs:` and `search:` on every page, choosing a language, and the link past them | Built, and drawn. |
| What a button says once it has worked, `done:`, and a line for everyone, `notice:` | Built, and drawn. |
| A button that asks in a dialog, `dialog:`, and one that deletes, `Button.destructive` | Built, and drawn. |
| Who may open a page, and who sees what | Built, and drawn. |
| Drawing a page's words, buttons and form | Built, in `jadpo dev`, native deployables and Workers. |
| Asking someone to sign in, then bringing them back | Built, by an email or a provider. With passkeys alone, a page answers 401. |
| General pages: a list to search, or one record | Built, and drawn. |
| A search that folds away on a phone | Built, and drawn. |
| A menu for a row with more than two buttons | Built, and drawn. |
| What explains a field a page shows, `hint:` | Built, and drawn. |
| How many a list has, `found:` | Built, and drawn. |
| A list with several facts as a table, sorted by its headings | Built, and drawn. |
| Stages and other enums as tags | Built, and drawn. |
| A person's picture in a circle, or their initials | Built, and drawn. |
| The stages a record has been through, `timeline:` | Built, and drawn. |
| A chart of a list's numbers, `chart:` | Built, and drawn. |
| A picture of a record, `photo:` | Built, and drawn. |
| A photo that changes with what someone chooses, `follows:` | Built, and drawn. |
| A page opened with a choice already made, `chosen:` | Built, and drawn. |
| Links from the page of one record to another it names | Built, and drawn. |
| Several photos of a record, `more:` | Built, and drawn. |
| A record's price and its old one, `price:` | Built, and drawn. |
| What a page is about, for search engines and sharing, `description:` | Built. |
| A picture for sharing | Built. |
| A page of words that loads nothing, `sections:` | Built, and drawn. |
| Sections or texts folded, in tabs or in columns, `layout:` | Built, and drawn. |
| A list as a grid or as messages | Built, and drawn. |
| Links to a record's files, and to where a place is | Built, and drawn. |
| A map of where a record or a list's rows are, `map:` | Built, and drawn. |
| A map on a journey, a board or a front page, and pins that move | Built, and drawn. |
| Choosing the map service, `maps:` | Built. |
| Sliders, stars and codes, `shown_as:`, and the two ends of a range, `up_to:` | Built, and drawn. |
| Dates, times and date ranges in a form | Built, and drawn. |
| Sending a file from a page, `from:` | Built, and drawn. |
| A front page: `picture:`, and sections with pictures, links and records | Built, and drawn. |
| The same header and footer on every page, `site:` | Built, and drawn. |
| The site's icon, `icon.png` | Built. |
| How many a link in them leads to, `count:` | Built, and drawn. |
| Links there for whoever is signed in, `shown_to:`, and a button to sign out | Built, and drawn. |
| A menu for them on a narrow screen | Built, and drawn. |
| A time in its reader's own time zone | Built, for what `show:` shows. |
| Something kept between visits, `keeps:` | Built, and drawn. |
| `goes_to:` on a general page's button | Built, and drawn. |
| Boards: cards, counts, orders and what can be done at each stage | Built, and drawn. |
| Pages that update by themselves, `refresh_on:` | Built, in `jadpo dev`, native deployables and Workers. |
| A button's result shown at once, `show_at_once:` | Built, in `jadpo dev`, native deployables and Workers. |
| A press made offline, `keep_offline:` | Built, in `jadpo dev`, native deployables and Workers. |
| An offline press that outlives its tab | Not built yet. |
| A report of what went wrong on a page | Built, in native deployables and Workers. `jadpo dev` keeps every request, and shows a fault as it happens. |
| Choices that depend on an earlier answer, in a form or a button, and a price that changes before paying | Built, and drawn. |
| Jadpo's own look | Built. |
| An app's own brand colour, `theme: { brand: }` | Built. |
| An app's own colours and sizes, and `app.css` | Built. |
| Jadpo's script, on a page that needs it | Built. |
| A form's question drawn by an app's own component | Built. |
| An app's own components, on a general page or a journey's | Built, in `jadpo dev`, native deployables and Workers. |
| Drawing cards, a table's rows, tags, prices, the header and the footer yourself (`replaces:`) | Built, in `jadpo dev`, native deployables and Workers. |
| Fades between pages, and lists and sections that move into place (`motion:`) | Built. |
| Icons on the links of every page, an app's own pictures in a component, and bars and numbers sized and moved with no script | Built. |
| Pictures, questions and buttons in a component that have no words, refused | Built. |
| Which platforms a page is on, and what differs there, `supported_platforms:` and `platform_overrides:` | Built, drawn on the web, and sent to an app as data. |
| A page as data, for an app that asks | Built. |
| Signing in by an email's code from an app, and sending its presses and forms | Built, in `jadpo dev`, native deployables and Workers. |
| Signing in to the Android app with a provider | Built, in `jadpo dev`, native deployables and Workers. |
| Signing in to the Android app with a passkey | Built, in `jadpo dev`, native deployables and Workers. |
| An app for Android drawn from an app's pages, `phone_apps:` and `jadpo pages android` | Built. |
| Links to your pages that open in the Android app, `certificates:` | Built, in `jadpo dev`, native deployables and Workers. |
| An app for iPhones drawn from an app's pages | Not built yet. |
| A component and an offline press inside the Android app | Built. |
| Words that differ on a platform, `platform_overrides:` in a language file | Built, on the web and in what an app is sent. |
| Checking an app's own pages in a browser, `jadpo pages check` | Built. |
| Keeping a look until you choose a newer one (`theme: { look: }`) | Built. There is one look so far. |

### Errors

- [`component.declaration_invalid`](../errors/component.declaration_invalid.md)
- [`component.file_missing`](../errors/component.file_missing.md)
- [`component.name_missing`](../errors/component.name_missing.md)
- [`component.script_invalid`](../errors/component.script_invalid.md)
- [`component.template_invalid`](../errors/component.template_invalid.md)
- [`component.unused`](../errors/component.unused.md)
- [`component.use_invalid`](../errors/component.use_invalid.md)
- [`journey.button_invalid`](../errors/journey.button_invalid.md)
- [`journey.button_refusal`](../errors/journey.button_refusal.md)
- [`journey.button_stage`](../errors/journey.button_stage.md)
- [`journey.button_unusable`](../errors/journey.button_unusable.md)
- [`journey.form_choices_required`](../errors/journey.form_choices_required.md)
- [`journey.form_field_missing`](../errors/journey.form_field_missing.md)
- [`journey.form_file`](../errors/journey.form_file.md)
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
- [`page.kept_invalid`](../errors/page.kept_invalid.md)
- [`page.link_invalid`](../errors/page.link_invalid.md)
- [`page.maps_invalid`](../errors/page.maps_invalid.md)
- [`page.part_invalid`](../errors/page.part_invalid.md)
- [`page.phone_app_invalid`](../errors/page.phone_app_invalid.md)
- [`page.platform_invalid`](../errors/page.platform_invalid.md)
- [`theme.css_invalid`](../errors/theme.css_invalid.md)
- [`theme.settings_invalid`](../errors/theme.settings_invalid.md)
- [`theme.value_raw`](../errors/theme.value_raw.md)
