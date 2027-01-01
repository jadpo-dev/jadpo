//! A form that asks for several things (area 22, "Forms"; chunk PG10): a
//! basket, whose rows say how many, and answers that are ticked, filled in
//! as a browser with no script does. The routes here read no store.

use std::path::Path;

use crate::drawn_forms::{at, filled, has, posted, sent_to};
use crate::served_openapi::{get_with, project};

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
    ),
    (
        "domains/bakery/types/stage.jadpo",
        "/// Where an order is.\ntype Stage = Enum {\n    placed\n    collected\n}\n",
    ),
    (
        "domains/bakery/types/extra.jadpo",
        "/// What goes with it.\ntype Extra = Enum {\n    sliced\n    gift_wrapped\n}\n",
    ),
    (
        "domains/bakery/entities/bread.jadpo",
        "/// Something baked.\nentity Bread {\n    id: Uuid\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/bakery/entities/bake_order.jadpo",
        "use bakery/types { Stage }\n\n/// An order for bread.\nentity BakeOrder {\n    id: Uuid\n    stage: Stage\n\n    lifecycle: {\n        initial: {\n            stage: Stage.placed\n        }\n        transitions: {\n            collect: {\n                when: stage == Stage.placed\n                set: {\n                    stage: Stage.collected\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/bakery/failures/sold_out.jadpo",
        "/// Someone else had the last one.\ntype SoldOut = Failure {\n    kind: FailureKind.conflict\n}\n",
    ),
    (
        "domains/bakery/types/line_input.jadpo",
        r"use bakery/entities { Bread }

/// One bread, and how many.
type LineInput = Input {
    bread_id: Bread.id
    count: Int {
        min: 1
        max: 12
    }
}
",
    ),
    (
        "domains/bakery/types/order_input.jadpo",
        r"use bakery/types { Extra, LineInput }

/// What someone orders.
type OrderInput = Input {
    lines: List<LineInput>
    extras: Set<Extra>
}
",
    ),
    (
        "domains/bakery/types/bread_view.jadpo",
        "use bakery/entities { Bread }\n\n/// A bread to choose.\ntype BreadView = Output {\n    id: Bread.id\n    name: Text\n    price: Money\n    left: Int\n}\n",
    ),
    (
        "domains/bakery/types/order_view.jadpo",
        "use bakery/entities { BakeOrder }\nuse bakery/types { Stage }\n\n/// An order.\ntype OrderView = Output {\n    id: BakeOrder.id\n    stage: Stage\n    loaves: Int\n}\n",
    ),
    (
        "domains/bakery/actions/list_breads.jadpo",
        r#"use bakery/entities { Bread }
use bakery/types { BreadView }

/// Every bread.
action list_breads() -> List<BreadView> {
    return [
        BreadView {
            id: Bread.id(Uuid("00000000-0000-4000-8000-0000000000a1"))
            name: "Rye <dark>"
            price: money.from_minor(325, Currency.gbp)
            left: 3
        },
        BreadView {
            id: Bread.id(Uuid("00000000-0000-4000-8000-0000000000a2"))
            name: "Bun"
            price: money.from_minor(90, Currency.gbp)
            left: 40
        },
        BreadView {
            id: Bread.id(Uuid("00000000-0000-4000-8000-0000000000a3"))
            name: "Bagel"
            price: money.from_minor(110, Currency.gbp)
            left: 0
        }
    ]
}
"#,
    ),
    (
        "domains/bakery/actions/place_order.jadpo",
        r#"use bakery/entities { BakeOrder }
use bakery/failures { SoldOut }
use bakery/types { OrderInput, OrderView, Stage }

/// Orders bread.
action place_order(input: OrderInput) fails SoldOut -> OrderView {
    var loaves: Int = list.sum(list.map(input.lines, line -> line.count))
    if (loaves > 10) {
        reject SoldOut
    }
    return OrderView {
        id: BakeOrder.id(Uuid("00000000-0000-4000-8000-0000000000b1"))
        stage: Stage.placed
        loaves: loaves
    }
}
"#,
    ),
    (
        "domains/bakery/actions/show_order.jadpo",
        "use bakery/entities { BakeOrder }\nuse bakery/types { OrderView, Stage }\n\n/// One order.\naction show_order(order_id: BakeOrder.id) -> OrderView {\n    return OrderView {\n        id: order_id\n        stage: Stage.placed\n        loaves: 1\n    }\n}\n",
    ),
    (
        "domains/bakery/routes/api_orders.jadpo",
        r"use bakery/actions { list_breads, place_order, show_order }
use bakery/entities { BakeOrder }
use bakery/types { BreadView, OrderInput, OrderView }

/// Orders for bread.
routes ApiOrders {
    prefix: /api/orders

    /// What there is.
    GET /breads {
        authentication: RouteAuthentication.none
        output: List<BreadView>
        run: list_breads()
    }

    /// Orders some.
    POST / {
        authentication: RouteAuthentication.none
        input: OrderInput
        output: OrderView
        run: place_order(input)
    }

    /// One order.
    GET /{order_id: BakeOrder.id} {
        authentication: RouteAuthentication.none
        output: OrderView
        run: show_order(order_id)
    }
}
",
    ),
    (
        "domains/bakery/journeys/order_bread.jadpo",
        r"use bakery/entities { BakeOrder }
use bakery/types { BreadView }

/// Someone orders bread and collects it.
journey OrderBread {
    path: /orders/{order_id}
    load: GET /api/orders/{order_id}

    form: {
        on_submit: POST /api/orders
        steps: {
            bread: {
                fields: {
                    lines: {
                        from: GET /api/orders/breads
                        name: BreadView.name
                        price: BreadView.price
                        left: BreadView.left
                    }
                }
            }
            extras: {
                fields: [extras]
            }
        }
        if_refused: {
            SoldOut: {
                back_to: lines
            }
        }
    }

    stages: BakeOrder.stage {
        placed: {
            waits_for: {
                bakery: 1d
            }
        }
        collected: {
            ends: Ending.goal
        }
    }
}
",
    ),
    (
        "domains/bakery/translations/en_gb.jadpo",
        r#"translations {
    order_bread: {
        form: {
            steps: {
                bread: "What would you like?" {
                    fields: {
                        lines: "Your bread" {
                            none: "Nothing in your basket yet."
                            add: "Add {name}"
                            count: "How many"
                            remove: "Remove"
                            total: "Total"
                            left: {
                                some: "{left} left"
                                none: "Sold out"
                                short: "Only {left} left"
                            }
                        }
                    }
                }
                extras: "Anything else?" {
                    fields: {
                        extras: "Extras"
                    }
                }
            }
            check: "Check your order" {
                send: "Order"
            }
        }
        stages: {
            placed: "We're baking it"
            collected: "Enjoy your bread"
        }
    }
    extra: {
        sliced: "Sliced"
        gift_wrapped: "Gift wrapped"
    }
    sold_out: "Someone else had the last one."
}
"#,
    ),
    (
        "policy.jadpo",
        "use bakery\n\npolicy {\n    actions: {\n        bakery.list_breads: [Access.public]\n        bakery.place_order: [Access.public]\n        bakery.show_order: [Access.public]\n    }\n}\n",
    ),
];

const RYE: &str = "lines.00000000-0000-4000-8000-0000000000a1";
const BUN: &str = "lines.00000000-0000-4000-8000-0000000000a2";
const BAGEL: &str = "lines.00000000-0000-4000-8000-0000000000a3";

#[test]
fn a_basket_is_filled_checked_and_sent() {
    let (_dir, root) = project(FILES);
    let send = |html: &str, answers: &[(&str, &str)], go: &str| {
        sent_to(&root, "/orders", html, answers, go)
    };
    let title = "What would you like?";
    let empty = at(&opened(&root), 200, title);
    has(
        &empty,
        &[
            "<p class=\"none\">Nothing in your basket yet.</p>",
            &format!("value=\"add:{RYE}\""),
            ">Add Rye &lt;dark&gt;</button>",
            "<span class=\"price\">£3.25</span>",
            "Sold out",
        ],
    );
    assert!(!empty.contains(&format!("add:{BAGEL}")), "{empty}");
    assert!(!empty.contains("class=\"total\""), "{empty}");
    // Return goes on; it never adds what is first.
    let first = empty.split("<button ").nth(1).expect("a button");
    assert!(first.contains("value=\"next\""), "{first}");

    // Nothing in it isn't an order.
    let html = at(&send(&empty, &[], "next"), 422, title);
    has(&html, &["Choose one of these."]);

    let html = at(&send(&empty, &[], &format!("add:{RYE}")), 200, title);
    has(
        &html,
        &[&format!("name=\"{RYE}\""), "value=\"1\"", "£3.25</output>"],
    );
    let html = at(&send(&html, &[], &format!("add:{BUN}")), 200, title);
    has(&html, &["£4.15</output>"]);
    // A count is typed, and what is beside it follows at the next press.
    let html = at(
        &send(&html, &[(BUN, "2")], &format!("add:{RYE}")),
        200,
        title,
    );
    has(&html, &["£8.30</output>"]);
    let html = at(&send(&html, &[], &format!("remove:{BUN}")), 200, title);
    has(&html, &["£6.50</output>", &format!("add:{BUN}")]);
    // None of it takes it out.
    let gone = at(&send(&html, &[(RYE, "0")], "next"), 422, title);
    has(&gone, &["Nothing in your basket yet."]);

    // What isn't a number, and more than the route takes.
    let wrong = at(&send(&html, &[(RYE, "two")], "next"), 422, title);
    has(&wrong, &["value=\"two\"", "id=\"lines-wrong\""]);
    at(&send(&html, &[(RYE, "13")], "next"), 422, title);

    // The extras are ticked, or none are.
    let extras = at(&send(&html, &[], "next"), 200, "Anything else?");
    has(&extras, &["type=\"checkbox\"", "name=\"extras.sliced\""]);
    let check = at(&send(&extras, &[], "next"), 200, "Check your order");
    has(&check, &["2 × Rye &lt;dark&gt;<br>Total: £6.50"]);
    let ticked = [("extras.sliced", "1"), ("extras.gift_wrapped", "1")];
    let check = at(&send(&extras, &ticked, "next"), 200, "Check your order");
    has(&check, &["Sliced<br>Gift wrapped"]);
    let back = at(&send(&check, &[], "change.extras"), 200, "Anything else?");
    assert_eq!(back.matches(" checked").count(), 2, "{back}");

    // More than are left goes no further, and the basket says how many are.
    let html = at(&send(&html, &[(RYE, "4")], "next"), 422, title);
    has(&html, &["Rye &lt;dark&gt;: Only 3 left", "value=\"4\""]);

    let sent = send(&check, &[], "send");
    assert_eq!(sent.status, 303, "{}", String::from_utf8_lossy(&sent.body));
    let to = sent
        .headers
        .iter()
        .find(|(name, _)| name == "location")
        .map(|(_, to)| to.as_str());
    assert_eq!(to, Some("/orders/00000000-0000-4000-8000-0000000000b1"));

    // The route has the last word, beside the basket, which is kept.
    let mut many = at(&opened(&root), 200, title);
    many = at(&send(&many, &[(BUN, "12")], "next"), 200, "Anything else?");
    many = at(&send(&many, &[], "next"), 200, "Check your order");
    let html = at(&send(&many, &[], "send"), 409, title);
    has(&html, &["Someone else had the last one.", "value=\"12\""]);
    crate::page_quality::hold();
}

/// A page whose buttons each ask with a basket, one of them in a dialog.
const TILL: &str = r"use bakery/types { BreadView }

/// Where more bread is added to an order.
page Till {
    path: /tills/{order_id}
    load: GET /api/orders/{order_id}
    actions: {
        more: {
            on_press: POST /api/orders
            fields: {
                lines: {
                    from: GET /api/orders/breads
                    name: BreadView.name
                    price: BreadView.price
                    left: BreadView.left
                }
                extras: {}
            }
            if_refused: {
                SoldOut: {
                    back_to: lines
                }
            }
        }
        gift: {
            on_press: POST /api/orders
            button: Button.secondary
            dialog: Dialog.side
            fields: {
                lines: {
                    from: GET /api/orders/breads
                    name: BreadView.name
                }
                extras: {}
            }
            if_refused: {
                SoldOut: {
                    back_to: lines
                }
            }
        }
    }
}
";

const TILL_WORDS: &str = r#"    till: "The till" {
        actions: {
            more: "Order these" {
                fields: {
                    lines: "More bread" {
                        none: "Nothing in your basket yet."
                        add: "Add {name}"
                        count: "How many"
                        remove: "Remove"
                        total: "Total"
                        left: {
                            some: "{left} left"
                            none: "Sold out"
                            short: "Only {left} left"
                        }
                    }
                    extras: "Extras"
                }
            }
            gift: "Send a gift" {
                dialog: "What shall we send?"
                fields: {
                    lines: "Their bread" {
                        none: "Nothing chosen yet."
                        add: "Add {name}"
                        count: "How many"
                        remove: "Remove"
                    }
                    extras: "Extras"
                }
            }
        }
    }
"#;

const AT_THE_TILL: &str = "/tills/00000000-0000-4000-8000-0000000000b1";

/// The form of `html` that the button `name` is in.
fn form_of<'h>(html: &'h str, name: &str) -> &'h str {
    let press = format!("\" name=\"_press\" value=\"{name}\"");
    html.split("<form ")
        .skip(1)
        .filter_map(|form| form.split_once("</form>"))
        .map(|(form, _)| form)
        .find(|form| form.contains(&press))
        .unwrap_or_else(|| panic!("no button {name}: {html}"))
}

#[test]
fn a_page_s_button_asks_with_a_basket() {
    let words = FILES
        .iter()
        .find(|(path, _)| path.ends_with("en_gb.jadpo"))
        .expect("the words")
        .1
        .replacen("    extra: {\n", &format!("{TILL_WORDS}    extra: {{\n"), 1);
    let mut files: Vec<(&str, &str)> = FILES.to_vec();
    files.retain(|(path, _)| !path.ends_with("en_gb.jadpo"));
    files.push(("domains/bakery/translations/en_gb.jadpo", &words));
    files.push(("domains/bakery/pages/till.jadpo", TILL));
    let (_dir, root) = project(&files);
    // A press of `go` in the basket, or of the button itself.
    let press = |html: &str, name: &str, answers: &[(&str, &str)], go: Option<&str>| {
        let form = form_of(html, name);
        let mut fields = filled(form);
        for (name, value) in answers {
            fields.retain(|(held, _)| held != name);
            fields.push(((*name).to_string(), (*value).to_string()));
        }
        // A browser sends only the button that was pressed.
        match go {
            Some(go) => {
                assert!(
                    form.contains(&format!("name=\"_go\" value=\"{go}\"")),
                    "{form}"
                );
                fields.push(("_go".to_string(), go.to_string()));
            }
            None => fields.push(("_press".to_string(), name.to_string())),
        }
        posted(&root, AT_THE_TILL, &fields)
    };
    let title = "The till";
    let more = {
        let drawn = get_with(&root, AT_THE_TILL, &[("host", "spokes.test")]);
        at(&drawn, 200, title)
    };
    let names = more.split("name=\"_press\" value=\"").skip(1);
    let mut names = names.filter_map(|rest| rest.split('"').next());
    let gift = names.clone().find(|name| name.ends_with(".gift"));
    let gift = gift.expect("the gift").to_string();
    let name = names.find(|name| name.ends_with(".more"));
    let name = name.expect("the button").to_string();
    // Adding, counting and taking away only draw the basket again.
    let add = |bread: &str| format!("add:{bread}");
    let html = at(&press(&more, &name, &[], Some(&add(RYE))), 200, title);
    has(
        form_of(&html, &name),
        &[&format!("name=\"{RYE}\""), "value=\"1\"", "£3.25</output>"],
    );
    assert!(!form_of(&html, &gift).contains("How many"), "{html}");
    let html = at(
        &press(&html, &name, &[(RYE, "2")], Some(&add(BUN))),
        200,
        title,
    );
    has(form_of(&html, &name), &["value=\"2\"", "£7.40</output>"]);
    let html = at(
        &press(&html, &name, &[], Some(&format!("remove:{BUN}"))),
        200,
        title,
    );
    has(
        form_of(&html, &name),
        &["£6.50</output>", &format!("add:{BUN}")],
    );

    // Nothing in it isn't an order, and no more than are left goes on.
    let none = at(&press(&more, &name, &[], None), 422, title);
    has(form_of(&none, &name), &["Choose one of these."]);
    let short = at(&press(&html, &name, &[(RYE, "4")], None), 422, title);
    has(form_of(&short, &name), &["Only 3 left", "value=\"4\""]);

    // The button itself sends it, and what the route refuses is said there.
    assert_eq!(press(&html, &name, &[], None).status, 303);
    let html = at(&press(&html, &name, &[], Some(&add(BUN))), 200, title);
    let many = at(&press(&html, &name, &[(BUN, "12")], None), 409, title);
    has(
        form_of(&many, &name),
        &["Someone else had the last one.", "value=\"12\""],
    );

    // In a dialog, which stays open.
    let html = at(&press(&more, &gift, &[], Some(&add(BUN))), 200, title);
    has(form_of(&html, &gift), &[&format!("name=\"{BUN}\"")]);
    let (before, _) = html.split_once(form_of(&html, &gift)).expect("the form");
    let dialog = before.rsplit("<dialog ").next().expect("a dialog");
    assert!(dialog.contains(" open>"), "{dialog}");
    assert_eq!(press(&html, &gift, &[], None).status, 303);

    // Return presses the button itself; it never adds what is first.
    let first = form_of(&more, &name).split("<button ").nth(1);
    assert!(!first.expect("a button").contains("_go"), "{more}");

    // Only what is in a basket is added to one.
    let odd = [("_go", "add:extras.sliced")];
    let html = at(&press(&more, &name, &odd, None), 422, title);
    assert!(!html.contains(" checked"), "{html}");
    crate::page_quality::hold();
}

fn opened(root: &Path) -> jadpo_runtime::http::Response {
    get_with(root, "/orders", &[("host", "spokes.test")])
}
