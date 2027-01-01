//! Paying on another site from a journey's page (area 22, "Leaving for
//! another site"; chunk PG11), as a browser with no script does it: a cake
//! is held back, its buyer is sent to a stand-in payment site, and comes
//! back to the same page whether they paid, were refused, gave up or
//! nobody knows yet. Only the payment site's own signed message says an
//! order is paid. `jadpo dev`, a native deployable and workerd do the same
//! (`deployable.rs`, `workers/pages.rs`).
//!
//! The payment site is a server on this machine that takes no money; the
//! address people are sent to, `https://pay.test`, is read and never
//! opened.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::support::cli::Jadpo;
use crate::support::fake_provider::FakeProvider;
use crate::webhooks::{hex, hmac};

pub(crate) const PAY_SITE: &str = "https://pay.test";
pub(crate) const PAY_KEY: &str = "made-up-for-this-test";
pub(crate) const PAY_SECRET: &str = "whsec_made_up_for_this_test";

const CAKE: &str = "00000000-0000-4000-8000-0000000000ca";

const PACKAGE: [(&str, &str); 8] = [
    (
        "shared/providers/pretend_pay/v1/package.jadpo",
        "/// A pretend payment site. It never asks for a card.\npackage PretendPay.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    ),
    (
        "shared/providers/pretend_pay/v1/provider.jadpo",
        r#"/// Takes a payment on its own page, then says what happened in a signed message.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    idempotency: {
        header: "Idempotency-Key"
        window: 24h
        max_length: 255
    }
    error_code: "error.code"
    webhooks: {
        check: SignatureScheme.stripe
        event_id: "id"
        event_type: "type"
        occurred_at: "created"
    }
}
"#,
    ),
    (
        "shared/providers/pretend_pay/v1/types/payment_page.jadpo",
        "/// Where someone pays.\npublic type PaymentPage = Object {\n    id: Text {\n        max_length: 60\n    }\n    pay_at: Url\n}\n",
    ),
    (
        "shared/providers/pretend_pay/v1/types/new_payment.jadpo",
        "/// What someone is to pay.\npublic type NewPayment = Object {\n    reference: Uuid {\n        personal: none\n    }\n    pence: Int {\n        min: 0\n        personal: none\n    }\n}\n",
    ),
    (
        "shared/providers/pretend_pay/v1/resources/payments.jadpo",
        r#"public resource payments {
    /// Opens a payment, or finds the one open for this reference.
    create: {
        method: HttpMethod.post
        path: "/v1/payments"
        input: NewPayment
        output: PaymentPage
        changes: true
        idempotent: true
        source: PackageSource.written
        docs: "https://pretend-pay.example/docs"
    }
}
"#,
    ),
    (
        "shared/providers/pretend_pay/v1/events/payment_taken.jadpo",
        "/// The money was taken.\npublic type PaymentTaken = Event {\n    wire_name: \"payment.taken\"\n    occurred_at: Instant\n    payment_id: Text {\n        max_length: 60\n    }\n}\n",
    ),
    (
        "shared/providers/pretend_pay/v1/events/payment_refused.jadpo",
        "/// The bank said no.\npublic type PaymentRefused = Event {\n    wire_name: \"payment.refused\"\n    occurred_at: Instant\n    payment_id: Text {\n        max_length: 60\n    }\n}\n",
    ),
    (
        "shared/providers/pretend_pay/v1/events/payment_given_up.jadpo",
        "/// Whoever was paying went back without paying.\npublic type PaymentGivenUp = Event {\n    wire_name: \"payment.given_up\"\n    occurred_at: Instant\n    payment_id: Text {\n        max_length: 60\n    }\n}\n",
    ),
];

const SHOP: &[(&str, &str)] = &[
    (
        "domains/shop/types/order_stage.jadpo",
        "/// Where an order has got to. `paying` means someone was sent to pay, and nothing has come back yet.\ntype OrderStage = Enum {\n    to_pay\n    paying\n    refused\n    paid\n    let_go\n}\n",
    ),
    (
        "domains/shop/types/payment_ref.jadpo",
        "/// The payment site's name for a payment.\ntype PaymentRef = Text {\n    max_length: 60\n}\n",
    ),
    (
        "domains/shop/types/cakes.jadpo",
        "/// How many cakes.\ntype Cakes = Int {\n    min: 0\n    max: 1000\n}\n",
    ),
    (
        "domains/shop/types/new_order.jadpo",
        "use shop/entities { Cake }\n\n/// What someone wants.\ntype NewOrder = Input {\n    cake_id: Cake.id\n}\n",
    ),
    (
        "domains/shop/types/order_view.jadpo",
        "use shop/entities { Order }\n\n/// An order as its buyer sees it.\ntype OrderView = Output {\n    pick: [Order.id, Order.stage, Order.pay_at]\n}\n",
    ),
    (
        "domains/shop/entities/cake.jadpo",
        "use shop/types { Cakes }\n\n/// A cake, and how many are left.\nentity Cake {\n    id: Uuid\n    left: Cakes\n\n    policy: {\n        create: [Access.system]\n        read: [Access.public, Access.system]\n        update: [Access.public, Access.system]\n    }\n}\n",
    ),
    (
        "domains/shop/entities/order.jadpo",
        r"use shop/entities { Cake }
use shop/types { OrderStage, PaymentRef }

/// One cake, held back until it is paid for or let go.
entity Order {
    id: Uuid
    cake_id: Cake.id {
        on_delete: OnDelete.restricted
    }
    payment_ref: PaymentRef? {
        unique: true
    }
    pay_at: Url?
    stage: OrderStage

    lifecycle: {
        initial: {
            stage: OrderStage.to_pay
        }
        transitions: {
            open: {
                when: stage == OrderStage.to_pay or stage == OrderStage.refused
                set: {
                    stage: OrderStage.paying
                }
            }
            take: {
                when: stage == OrderStage.to_pay or stage == OrderStage.paying or stage == OrderStage.refused
                set: {
                    stage: OrderStage.paid
                }
            }
            refuse: {
                when: stage == OrderStage.paying
                set: {
                    stage: OrderStage.refused
                }
            }
            give_up: {
                when: stage == OrderStage.paying
                set: {
                    stage: OrderStage.to_pay
                }
            }
            let_go: {
                when: stage == OrderStage.to_pay or stage == OrderStage.paying or stage == OrderStage.refused
                set: {
                    stage: OrderStage.let_go
                }
            }
        }
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.public, Access.system]
    }
}
",
    ),
    (
        "domains/shop/failures/sold_out.jadpo",
        "/// Every cake is sold or held.\ntype SoldOut = Failure {\n    kind: FailureKind.conflict\n    message: \"That cake is sold out.\"\n}\n",
    ),
    (
        "domains/shop/failures/order_moved.jadpo",
        "/// The order has moved on.\ntype OrderMoved = Failure {\n    kind: FailureKind.conflict\n    message: \"This order has already moved on.\"\n}\n",
    ),
    (
        "domains/shop/failures/till_closed.jadpo",
        "/// The payment site didn't answer.\ntype TillClosed = Failure {\n    kind: FailureKind.unavailable\n    message: \"We can't take payments just now. Try again in a minute.\"\n}\n",
    ),
    (
        "domains/shop/queries/order_by_id.jadpo",
        "use shop/entities { Order, OrderNotFound }\nuse shop/types { OrderView }\n\n/// One order.\nquery order_by_id(order_id: Order.id) fails OrderNotFound -> OrderView {\n    from: Order\n    where: Order.id == order_id\n    missing: OrderNotFound\n}\n",
    ),
    (
        "domains/shop/queries/order_of_payment.jadpo",
        "use shop/entities { Order }\nuse shop/types { PaymentRef }\n\n/// The order a payment is for.\nquery order_of_payment(payment_ref: PaymentRef) -> Order? {\n    from: Order\n    where: Order.payment_ref == payment_ref\n}\n",
    ),
    (
        "domains/shop/actions/place_order.jadpo",
        r"use shop/entities { Cake, CakeNotFound, Order, OrderNotFound }
use shop/actions { let_go_order }
use shop/queries { order_by_id }
use shop/types { Cakes, NewOrder, OrderView }
use shop/failures { SoldOut }

/// Holds a cake for an hour, for someone to pay for.
action place_order(input: NewOrder) fails CakeNotFound, OrderNotFound, SoldOut -> OrderView {
    attempt Cake.update(input.cake_id) {
        set: {
            left: Cakes(Cake.left - 1) {
                min: SoldOut
            }
        }
    }
    var order: Order = attempt Order.create {
        set: {
            cake_id: input.cake_id
            payment_ref: none
            pay_at: none
        }
        conflict: {
            Order.payment_ref: SoldOut
        }
    }
    later.run(after: 1h, key: order.id, run: let_go_order(order.id))
    return attempt order_by_id(order.id)
}
",
    ),
    (
        "domains/shop/actions/let_go_order.jadpo",
        r"use shop/entities { Cake, CakeNotFound, Order, OrderNotFound }
use shop/types { Cakes, OrderStage }
use shop/failures { OrderMoved, SoldOut }

/// Puts a cake nobody paid for back on sale.
action let_go_order(order_id: Order.id) fails CakeNotFound, OrderMoved, OrderNotFound, SoldOut {
    var order: Order = attempt Order.get(order_id)
    if (order.stage in [OrderStage.to_pay, OrderStage.paying, OrderStage.refused]) {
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
",
    ),
    (
        "domains/shop/actions/open_payment.jadpo",
        r#"use app { till }
use shop/entities { Order, OrderNotFound }
use shop/failures { OrderMoved, TillClosed }
use shop/queries { order_by_id }
use shop/types { OrderStage, OrderView, PaymentRef }
use shared/providers/pretend_pay

decline step.late_failure: "An open payment takes no money until someone pays it, and the next press finds the same one."
/// Opens a payment for an order, or finds the one already open, and says where to pay it.
action open_payment(order_id: Order.id) fails OrderMoved, OrderNotFound, TillClosed -> OrderView {
    var order: Order = attempt Order.get(order_id)
    if (order.stage in [OrderStage.paying, OrderStage.paid, OrderStage.let_go]) {
        return attempt order_by_id(order_id)
    }
    var opened: PretendPay.PaymentPage = attempt till.payments.create(
        PretendPay.NewPayment {
            reference: order.id
            pence: 1200
        }
    ) {
        timed_out: TillClosed
    }
    attempt Order.update(order) {
        set: {
            payment_ref: PaymentRef(opened.id)
            pay_at: opened.pay_at
        }
        conflict: {
            Order.payment_ref: OrderMoved
        }
    }
    attempt Order.open(order_id) {
        conflict: {
            Order.open: OrderMoved
        }
    }
    return attempt order_by_id(order_id)
}
"#,
    ),
    (
        "domains/shop/actions/keep_taken.jadpo",
        r"use shop/entities { Order }
use shop/failures { OrderMoved }
use shop/queries { order_of_payment }
use shop/types { OrderStage, PaymentRef }
use shared/providers/pretend_pay

/// The money came. Hearing it twice changes nothing more.
action keep_taken(event: PretendPay.PaymentTaken) fails OrderMoved -> Unit {
    var order: Order? = order_of_payment(PaymentRef(event.payment_id))
    match order {
        some(found) -> {
            if (found.stage != OrderStage.paid) {
                attempt Order.take(found) {
                    conflict: {
                        Order.take: OrderMoved
                    }
                }
                later.cancel(found.id)
            }
        }
        none -> {}
    }
}
",
    ),
    (
        "domains/shop/actions/keep_refused.jadpo",
        r"use shop/entities { Order }
use shop/failures { OrderMoved }
use shop/queries { order_of_payment }
use shop/types { OrderStage, PaymentRef }
use shared/providers/pretend_pay

/// The bank said no, unless the order has moved on since.
action keep_refused(event: PretendPay.PaymentRefused) fails OrderMoved -> Unit {
    var order: Order? = order_of_payment(PaymentRef(event.payment_id))
    match order {
        some(found) -> {
            if (found.stage == OrderStage.paying) {
                attempt Order.refuse(found) {
                    conflict: {
                        Order.refuse: OrderMoved
                    }
                }
            }
        }
        none -> {}
    }
}
",
    ),
    (
        "domains/shop/actions/keep_given_up.jadpo",
        r"use shop/entities { Order }
use shop/failures { OrderMoved }
use shop/queries { order_of_payment }
use shop/types { OrderStage, PaymentRef }
use shared/providers/pretend_pay

/// Whoever was paying went back, so they may try again.
action keep_given_up(event: PretendPay.PaymentGivenUp) fails OrderMoved -> Unit {
    var order: Order? = order_of_payment(PaymentRef(event.payment_id))
    match order {
        some(found) -> {
            if (found.stage == OrderStage.paying) {
                attempt Order.give_up(found) {
                    conflict: {
                        Order.give_up: OrderMoved
                    }
                }
            }
        }
        none -> {}
    }
}
",
    ),
    (
        "domains/shop/subscribers/payment_taken.jadpo",
        "use shop/actions { keep_taken }\nuse shared/providers/pretend_pay\n\nsubscriber payment_taken {\n    on: PretendPay.PaymentTaken\n    run: keep_taken(event)\n}\n",
    ),
    (
        "domains/shop/subscribers/payment_refused.jadpo",
        "use shop/actions { keep_refused }\nuse shared/providers/pretend_pay\n\nsubscriber payment_refused {\n    on: PretendPay.PaymentRefused\n    run: keep_refused(event)\n}\n",
    ),
    (
        "domains/shop/subscribers/payment_given_up.jadpo",
        "use shop/actions { keep_given_up }\nuse shared/providers/pretend_pay\n\nsubscriber payment_given_up {\n    on: PretendPay.PaymentGivenUp\n    run: keep_given_up(event)\n}\n",
    ),
    (
        "domains/shop/routes/api_orders.jadpo",
        r"use shop/entities { Order }
use shop/actions { open_payment, place_order }
use shop/queries { order_by_id }
use shop/types { NewOrder, OrderView }

/// Orders.
routes ApiOrders {
    prefix: /api/orders

    /// Holds a cake.
    POST / {
        authentication: RouteAuthentication.none
        input: NewOrder
        output: OrderView
        run: place_order(input)
    }

    /// One order.
    GET /{order_id: Order.id} {
        authentication: RouteAuthentication.none
        output: OrderView
        run: order_by_id(order_id)
    }

    /// Opens a payment.
    POST /{order_id: Order.id}/pay {
        authentication: RouteAuthentication.none
        output: OrderView
        run: open_payment(order_id)
    }
}
",
    ),
    (
        "domains/shop/journeys/buy_cake.jadpo",
        r"use shop/entities { Order }
use shop/types { OrderView }

/// Someone pays for the cake held for them.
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
                    if_refused: {
                        OrderMoved: {}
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
        refused: {
            waits_for: {
                customer: 1h
            }
            actions: {
                pay_again: {
                    on_press: POST /api/orders/{order_id}/pay
                    leaves_for: OrderView.pay_at {
                        only: config.pay_site
                    }
                    if_refused: {
                        OrderMoved: {}
                    }
                }
            }
        }
        paid: {
            ends: Ending.goal
        }
        let_go: {
            ends: Ending.stopped
        }
    }
}
",
    ),
    (
        "domains/shop/translations/en_gb.jadpo",
        r#"translations {
    buy_cake: {
        stages: {
            to_pay: "Pay for your cake" {
                say: "It is yours for an hour."
                actions: {
                    pay: "Pay £12"
                }
            }
            paying: "We're waiting to hear about your payment" {
                say: "If you've paid, there is nothing more to do."
                actions: {
                    carry_on: "Go back to paying"
                }
            }
            refused: "Your payment didn't go through" {
                say: "Nothing was taken."
                actions: {
                    pay_again: "Try again"
                }
            }
            paid: "Your cake is paid for"
            let_go: "We've let this cake go" {
                say: "Nobody paid for it within an hour."
            }
        }
    }
    sold_out: "That cake is sold out."
    order_moved: "This order has already moved on."
    till_closed: "We can't take payments just now. Try again in a minute."
    cake_not_found: "We can't find that cake."
    order_not_found: "We can't find that order."
}
"#,
    ),
    (
        "domains/shop/fixtures/one_cake.jadpo",
        "use shop/entities { Cake }\nuse shop/types { Cakes }\n\n/// The last cake.\nfixture one_cake() -> Cake {\n    return Cake.create {\n        set: {\n            left: Cakes(1)\n        }\n    }\n}\n",
    ),
    (
        "domains/shop/actions/place_order.test.jadpo",
        r#"use shop/entities { Cake, Order }
use shop/actions { let_go_order }
use shop/fixtures { one_cake }
use shop/types { NewOrder, OrderStage, OrderView }

test "a cake nobody pays for goes back on sale after an hour" {
    clock: "2026-12-25T18:00:00Z"
    var cake: Cake = one_cake()
    var held: OrderView = attempt place_order(
        NewOrder {
            cake_id: cake.id
        }
    )
    clock.advance(59m)
    var still: Cake = attempt Cake.get(cake.id)
    assert still.left == 0
    clock.advance(1m)
    var back: Cake = attempt Cake.get(cake.id)
    assert back.left == 1
    var gone: Order = attempt Order.get(held.id)
    assert gone.stage == OrderStage.let_go
}

test "letting go twice puts one cake back" {
    var cake: Cake = one_cake()
    var held: OrderView = attempt place_order(
        NewOrder {
            cake_id: cake.id
        }
    )
    attempt let_go_order(held.id)
    attempt let_go_order(held.id)
    var back: Cake = attempt Cake.get(cake.id)
    assert back.left == 1
}
"#,
    ),
];

/// The shop, its application's settings `inside` it and `settings` in its
/// `config { }` besides its own.
fn files(connections: &str, inside: &str, settings: &str) -> Vec<(&'static str, String)> {
    let mut files: Vec<(&str, String)> = PACKAGE
        .iter()
        .chain(SHOP)
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    files.push((
        "app.jadpo",
        format!(
            "application {{\n    apis: {{\n        main: {{\n            prefix: /api\n        }}\n    }}\n    connections: {{\n{connections}        till: {{\n            package: PretendPay.v1\n            domains: [shop]\n            host: config.pay_host\n            credential: config.pay_key\n            timeout: 2s\n            webhooks: {{\n                secret: config.pay_webhook_secret\n            }}\n            development: {{\n                sandbox: [payments]\n            }}\n        }}\n    }}\n{inside}}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
        ),
    ));
    files.push((
        "config.jadpo",
        format!(
            "config {{\n{settings}    pay_host: Url\n    pay_key: Text {{\n        secret: true\n    }}\n    pay_site: Url\n    pay_webhook_secret: Text {{\n        secret: true\n    }}\n}}\n"
        ),
    ));
    files
}

/// The shop as one deployable built for `target`, in the folder `name` below
/// the compiled tests' own.
pub(crate) fn built(name: &str, target: &str) -> std::path::PathBuf {
    let own = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = own
        .parent()
        .unwrap_or(own)
        .join("jadpo-compiled")
        .join(name);
    // The build stays between runs; the project is written afresh.
    for folder in ["domains", "database", "shared"] {
        let _ = std::fs::remove_dir_all(root.join(folder));
    }
    let (limits, counted) = match target {
        "wasm" => (
            "        limits: {\n            driver: Driver.cloudflare_rate_limits\n            namespace: 1001\n        }\n",
            "    rate_limits: {\n        store: limits\n    }\n",
        ),
        _ => ("", ""),
    };
    let files = files(
        &format!(
            "{limits}        main: {{\n            driver: Driver.postgres\n            url: config.database_url\n        }}\n"
        ),
        &format!(
            "{counted}    deployables: {{\n        shop: {{\n            serves: [main, webhooks]\n            runs: [Trigger.subscribers]\n            target: Target.{target}\n        }}\n    }}\n"
        ),
        "    database_url: PostgresUrl\n",
    );
    crate::sockets::write_at(&root, &files);
    root
}

/// The payment site: one open payment for each order, however often it is
/// asked for.
pub(crate) struct Till {
    provider: FakeProvider,
    state: Arc<Mutex<Payments>>,
}

#[derive(Default)]
struct Payments {
    /// Each order's open payment.
    open: BTreeMap<String, String>,
    opened: usize,
    /// Sends people somewhere else, as a payment site someone broke into
    /// would.
    elsewhere: bool,
    down: bool,
}

impl Till {
    pub(crate) fn start() -> Till {
        let state = Arc::new(Mutex::new(Payments::default()));
        let provider = FakeProvider::start();
        let kept = Arc::clone(&state);
        provider.respond(move |request| {
            let mut kept = kept.lock().expect("the payments");
            if kept.down {
                return (503, "{\"error\":{\"code\":\"down\"}}".to_string());
            }
            assert_eq!(request.path, "/v1/payments");
            let bearer = format!("Bearer {PAY_KEY}");
            assert_eq!(request.header("authorization"), Some(bearer.as_str()));
            let order = request.json()["reference"]
                .as_str()
                .expect("a reference")
                .to_string();
            let id = match kept.open.get(&order) {
                Some(id) => id.clone(),
                None => {
                    kept.opened += 1;
                    let id = format!("pay_{}", kept.opened);
                    kept.open.insert(order, id.clone());
                    id
                }
            };
            let site = if kept.elsewhere {
                "https://elsewhere.test"
            } else {
                PAY_SITE
            };
            (
                200,
                serde_json::json!({ "id": id, "pay_at": format!("{site}/pay/{id}") }).to_string(),
            )
        });
        Till { provider, state }
    }

    /// Where the app calls it.
    pub(crate) fn url(&self) -> &str {
        &self.provider.url
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Payments> {
        self.state.lock().expect("the payments")
    }

    /// The payment open for `order`, which `what` ends.
    fn ends(&self, order: &str) -> String {
        self.state().open.remove(order).expect("an open payment")
    }
}

/// What a host answered.
pub(crate) struct Answered {
    pub status: u16,
    /// Its `Location` and its `Content-Security-Policy`.
    pub location: Option<String>,
    pub policy: Option<String>,
    pub body: String,
}

/// Sends a request, by its method, path, headers and body.
pub(crate) type Send<'a> = &'a dyn Fn(&str, &str, &[(&str, &str)], &str) -> Answered;

/// The value of `name` in `head`, an answer's headers as sent.
pub(crate) fn header(head: &str, name: &str) -> Option<String> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(held, _)| held.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim().to_string())
}

fn heading(html: &str) -> &str {
    html.split_once("<h1>")
        .and_then(|(_, rest)| rest.split_once("</h1>"))
        .map_or_else(|| panic!("no heading: {html}"), |(heading, _)| heading)
}

const TO_PAY: &str = "Pay for your cake";
const PAYING: &str = "We&#39;re waiting to hear about your payment";
const REFUSED: &str = "Your payment didn&#39;t go through";
const PAID: &str = "Your cake is paid for";

struct Buyer<'a> {
    origin: &'a str,
    send: Send<'a>,
}

impl Buyer<'_> {
    /// Holds a cake: the order's id.
    fn holds(&self) -> String {
        let held = (self.send)(
            "POST",
            "/api/orders",
            &[],
            &format!("{{\"cake_id\":\"{CAKE}\"}}"),
        );
        assert_eq!(held.status, 200, "{}", held.body);
        let json: serde_json::Value = serde_json::from_str(&held.body).expect("JSON");
        json["id"].as_str().expect("an id").to_string()
    }

    /// The order's page, as someone who comes back from another site gets
    /// it.
    fn page(&self, order: &str) -> String {
        let page = (self.send)(
            "GET",
            &format!("/orders/{order}"),
            &[
                ("referer", "https://pay.test/"),
                ("sec-fetch-site", "cross-site"),
            ],
            "",
        );
        assert_eq!(page.status, 200, "{}", page.body);
        let policy = page.policy.expect("a policy");
        assert!(
            policy.contains("form-action 'self' https://pay.test;"),
            "{policy}"
        );
        assert!(!page.body.contains("<script"), "{}", page.body);
        assert!(!page.body.contains("pay.test"), "{}", page.body);
        page.body
    }

    fn sees(&self, order: &str, words: &str) {
        assert_eq!(heading(&self.page(order)), words);
    }

    /// Waits for a message's work, which a host does after it answers. It may
    /// be done between any two requests, so what an app is told meanwhile is
    /// what the page said just before or says just after.
    fn soon_sees(&self, order: &str, sees: &str) {
        let asked = |accept: &str| {
            let path = format!("/orders/{order}");
            let answered = (self.send)("GET", &path, &[("accept", accept)], "");
            assert_eq!(answered.status, 200, "{}", answered.body);
            answered.body
        };
        let drawn = || heading(&asked("text/html")).replace("&#39;", "'");
        let words = sees.replace("&#39;", "'");
        let from = Instant::now();
        let mut before = drawn();
        while before != words {
            let told = asked(crate::page_quality::AS_DATA.1);
            let told: serde_json::Value = serde_json::from_str(&told).expect("JSON");
            let after = drawn();
            assert!(
                told["title"] == before.as_str() || told["title"] == after.as_str(),
                "`{before}`, then {told}, then `{after}`"
            );
            assert!(
                from.elapsed() < Duration::from_secs(30),
                "never `{words}`: `{after}`"
            );
            before = after;
            std::thread::sleep(Duration::from_millis(50));
        }
        // Now that nothing moves it on, both say all of the same.
        self.sees(order, sees);
    }

    /// Presses the only button on `html`, the order's page.
    fn presses(&self, order: &str, html: &str) -> Answered {
        let value = |name: &str| {
            html.split_once(&format!("name=\"{name}\" value=\""))
                .and_then(|(_, rest)| rest.split('"').next())
                .unwrap_or_else(|| panic!("no `{name}`: {html}"))
        };
        (self.send)(
            "POST",
            &format!("/orders/{order}"),
            &[
                ("content-type", "application/x-www-form-urlencoded"),
                ("origin", self.origin),
            ],
            &format!("_key={}&_press={}", value("_key"), value("_press")),
        )
    }

    /// Presses the page's button, and is sent to pay: the address.
    fn leaves(&self, order: &str) -> String {
        let left = self.presses(order, &self.page(order));
        assert_eq!(left.status, 303, "{}", left.body);
        let to = left.location.expect("somewhere to go");
        assert!(to.starts_with("https://pay.test/pay/pay_"), "{to}");
        to
    }

    /// The payment site says `kind` of `payment`, in the message `id`.
    fn says(&self, id: &str, kind: &str, payment: &str) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("after 1970")
            .as_secs();
        let body = format!(
            "{{\"id\":\"{id}\",\"type\":\"payment.{kind}\",\"created\":{now},\"payment_id\":\"{payment}\"}}"
        );
        let mac = hmac(PAY_SECRET.as_bytes(), format!("{now}.{body}").as_bytes());
        let signature = format!("t={now},v1={}", hex(&mac));
        let told = (self.send)(
            "POST",
            "/webhooks/till",
            &[
                ("content-type", "application/json"),
                ("stripe-signature", &signature),
            ],
            &body,
        );
        assert!(told.status < 300, "{}: {}", told.status, told.body);
    }
}

/// Everyone who buys a cake, whatever happens on the payment site. `sql`
/// changes the host's own database, and a page of its is from `origin`.
pub(crate) fn pays_as_on_every_host(origin: &str, send: Send<'_>, till: &Till, sql: &dyn Fn(&str)) {
    sql(&format!(
        "INSERT INTO cake (id, \"left\") VALUES ('{CAKE}', 100)"
    ));
    let buyer = Buyer { origin, send };
    let opened = || till.state().opened;

    // Paid, and back before the payment site has said so. The page doesn't
    // take coming back for paying, and lets them go back to it.
    let order = buyer.holds();
    buyer.sees(&order, TO_PAY);
    let paying_at = buyer.leaves(&order);
    buyer.sees(&order, PAYING);
    assert_eq!(buyer.leaves(&order), paying_at);
    // Told, twice, and once more as another message.
    let payment = till.ends(&order);
    buyer.says("evt_1", "taken", &payment);
    buyer.soon_sees(&order, PAID);
    buyer.says("evt_1", "taken", &payment);
    buyer.says("evt_2", "taken", &payment);
    // A refusal that comes late changes nothing.
    buyer.says("evt_3", "refused", &payment);
    buyer.sees(&order, PAID);

    // Refused, and tried again: a payment of its own.
    let order = buyer.holds();
    let first = buyer.leaves(&order);
    buyer.says("evt_4", "refused", &till.ends(&order));
    buyer.soon_sees(&order, REFUSED);
    let second = buyer.leaves(&order);
    assert_ne!(first, second);
    // The browser is closed there: nobody comes back, and it is still paid.
    buyer.says("evt_5", "taken", &till.ends(&order));
    buyer.soon_sees(&order, PAID);

    // Gave up. A page a browser's Back button kept leads to the payment
    // that was given up, which the payment site says is over, and the page
    // opened afresh leads to a new one.
    let order = buyer.holds();
    let kept = buyer.page(&order);
    let first = buyer.presses(&order, &kept).location;
    buyer.says("evt_6", "given_up", &till.ends(&order));
    buyer.soon_sees(&order, TO_PAY);
    assert_eq!(buyer.presses(&order, &kept).location, first);
    buyer.sees(&order, TO_PAY);
    assert_ne!(Some(buyer.leaves(&order)), first);
    buyer.sees(&order, PAYING);

    // Pressed twice, and in another tab opened before either: one payment.
    let order = buyer.holds();
    let (tab, other) = (buyer.page(&order), buyer.page(&order));
    let before = opened();
    let left: Vec<Option<String>> = [&tab, &tab, &other]
        .iter()
        .map(|page| {
            let left = buyer.presses(&order, page);
            assert_eq!(left.status, 303, "{}", left.body);
            left.location
        })
        .collect();
    assert!(left.iter().all(|to| *to == left[0]), "{left:?}");
    assert_eq!(opened(), before + 1);
    let waiting = buyer.page(&order);
    buyer.says("evt_7", "taken", &till.ends(&order));
    buyer.soon_sees(&order, PAID);
    // Both old tabs go to the page as it is now, never to pay again.
    let left = buyer.presses(&order, &waiting);
    assert_eq!(left.status, 303);
    assert_eq!(left.location, Some(format!("/orders/{order}")));
    assert_eq!(opened(), before + 1);

    // The payment site is down: said in words, with nothing changed.
    let order = buyer.holds();
    till.state().down = true;
    let refused = buyer.presses(&order, &buyer.page(&order));
    assert!(refused.status >= 500, "{}", refused.status);
    assert_eq!(refused.location, None);
    assert!(refused.body.contains("role=\"alert\""), "{}", refused.body);
    assert_eq!(heading(&refused.body), TO_PAY);
    till.state().down = false;
    buyer.leaves(&order);

    // It names another site: nobody is sent there.
    let order = buyer.holds();
    till.state().elsewhere = true;
    let refused = buyer.presses(&order, &buyer.page(&order));
    till.state().elsewhere = false;
    assert_eq!(refused.status, 500, "{}", refused.body);
    assert_eq!(refused.location, None);
    assert!(
        refused
            .body
            .contains("role=\"alert\">We can&#39;t open the other site just now."),
        "{}",
        refused.body
    );
    assert!(!refused.body.contains("elsewhere.test"), "{}", refused.body);

    // A message somebody else made up pays for nothing.
    let order = buyer.holds();
    buyer.leaves(&order);
    let forged = send(
        "POST",
        "/webhooks/till",
        &[
            ("content-type", "application/json"),
            ("stripe-signature", "t=1,v1=00"),
        ],
        "{}",
    );
    assert_eq!(forged.status, 401);
    // Nor does the address they come back to.
    let back = send("GET", &format!("/orders/{order}?paid=yes"), &[], "");
    assert_ne!(heading(&back.body), PAID);
    buyer.sees(&order, PAYING);
}

#[test]
fn jadpo_dev_takes_someone_to_pay_and_back() {
    if !jadpo_test::live() {
        return;
    }
    let till = Till::start();
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("drawn_payments");
    let _ = std::fs::remove_dir_all(&root);
    crate::sockets::write_at(&root, &files("", "", ""));
    std::fs::write(
        root.join(".env.local"),
        format!(
            "PAY_HOST={}\nPAY_KEY={PAY_KEY}\nPAY_SITE={PAY_SITE}\nPAY_WEBHOOK_SECRET={PAY_SECRET}\n",
            till.url()
        ),
    )
    .expect("written");
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
        // What it holds back goes on sale again.
        &["test"],
    ] {
        Jadpo::default().dated().succeeds(&root, args);
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database("drawn_payments")
        .expect("a database");
    crate::deployable::apply(&url, &crate::deployable::migrations(&root));
    let dev = crate::http::Dev::start_on(&root, &url);
    pays_as_on_every_host(
        "http://localhost",
        &|method, path, headers, body| {
            let reply = dev.send(method, path, headers, body);
            Answered {
                status: reply.status,
                location: reply.header("location").map(str::to_string),
                policy: reply.header("content-security-policy").map(str::to_string),
                body: reply.body().to_string(),
            }
        },
        &till,
        &|sql| crate::drawn_people::changed(&url, sql),
    );
    crate::page_quality::hold();
}
