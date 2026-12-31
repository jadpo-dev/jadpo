//! A button that leaves for another site (area 22, "Leaving for another
//! site"; chunk PG11): it goes only to the one site its page names, over
//! HTTPS, and says so on the page when it can't. The routes here run actions
//! that read no store, so nothing is live; `drawn_payments.rs` pays for an
//! order from start to finish.

use jadpo_runtime::FaultKind;
use jadpo_runtime::http::Response;

use crate::http::tempdir;
use crate::served_openapi::{get_with, posted_with, project};

/// The order whose number ends so has this address to pay at.
const ADDRESSES: [(&str, &str); 8] = [
    ("01", "https://pay.test/pay/1?a=b"),
    ("02", "https://elsewhere.test/pay"),
    ("03", "http://pay.test/pay"),
    ("04", "https://pay.test.elsewhere.test/pay"),
    ("05", "https://pay.test:8443/pay"),
    ("06", "HTTPS://PAY.TEST:443/pay"),
    ("07", "https://shop.pay.test/pay"),
    ("08", "http://127.0.0.1:3720/pay"),
];

fn files(site: &str) -> Vec<(&'static str, String)> {
    let mut show = String::new();
    for (order, address) in ADDRESSES {
        show.push_str(&format!(
            "    if (order_id == Uuid(\"00000000-0000-4000-8000-0000000000{order}\")) {{\n        return OrderView {{\n            stage: OrderStage.to_pay\n            pay_at: Url(\"{address}\")\n        }}\n    }}\n"
        ));
    }
    vec![
        (
            "app.jadpo",
            "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n".into(),
        ),
        (
            "config.jadpo",
            format!("config {{\n    pay_site: Url {{\n        test: \"{site}\"\n    }}\n}}\n"),
        ),
        (
            "domains/orders/types/order_stage.jadpo",
            "/// Where an order is.\ntype OrderStage = Enum {\n    to_pay\n    paid\n}\n".into(),
        ),
        (
            "domains/orders/types/order_view.jadpo",
            "use orders/types { OrderStage }\n\n/// An order as its customer sees it.\ntype OrderView = Output {\n    stage: OrderStage\n    pay_at: Url?\n}\n".into(),
        ),
        (
            "domains/orders/entities/order.jadpo",
            "use orders/types { OrderStage }\n\n/// An order to pay for.\nentity Order {\n    id: Uuid\n    stage: OrderStage\n\n    lifecycle: {\n        initial: {\n            stage: OrderStage.to_pay\n        }\n        transitions: {\n            take: {\n                when: stage == OrderStage.to_pay\n                set: {\n                    stage: OrderStage.paid\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n".into(),
        ),
        (
            "domains/orders/actions/show_order.jadpo",
            format!("use orders/entities {{ Order }}\nuse orders/types {{ OrderStage, OrderView }}\n\n/// One order.\naction show_order(order_id: Order.id) -> OrderView {{\n{show}    return OrderView {{\n        stage: OrderStage.to_pay\n        pay_at: none\n    }}\n}}\n"),
        ),
        (
            "domains/orders/actions/open_payment.jadpo",
            "use orders/entities { Order }\nuse orders/actions { show_order }\nuse orders/types { OrderView }\n\n/// Opens a payment.\naction open_payment(order_id: Order.id) -> OrderView {\n    return show_order(order_id)\n}\n".into(),
        ),
        (
            "domains/orders/routes/api_orders.jadpo",
            "use orders/actions { open_payment, show_order }\nuse orders/entities { Order }\nuse orders/types { OrderView }\n\n/// Orders.\nroutes ApiOrders {\n    prefix: /api/orders\n\n    /// One order.\n    GET /{order_id: Order.id} {\n        authentication: RouteAuthentication.none\n        output: OrderView\n        run: show_order(order_id)\n    }\n\n    /// Opens a payment.\n    POST /{order_id: Order.id}/pay {\n        authentication: RouteAuthentication.none\n        output: OrderView\n        run: open_payment(order_id)\n    }\n}\n".into(),
        ),
        (
            "domains/orders/journeys/pay_order.jadpo",
            "use orders/entities { Order }\nuse orders/types { OrderView }\n\n/// A customer pays.\njourney PayOrder {\n    path: /orders/{order_id}\n    load: GET /api/orders/{order_id}\n\n    stages: Order.stage {\n        to_pay: {\n            waits_for: {\n                customer: 1h\n            }\n            actions: {\n                pay: {\n                    on_press: POST /api/orders/{order_id}/pay\n                    leaves_for: OrderView.pay_at {\n                        only: config.pay_site\n                    }\n                }\n                carry_on: {\n                    leaves_for: OrderView.pay_at {\n                        only: config.pay_site\n                    }\n                    button: Button.secondary\n                }\n            }\n        }\n        paid: {\n            ends: Ending.goal\n        }\n    }\n}\n".into(),
        ),
        (
            "domains/orders/translations/en_gb.jadpo",
            "translations {\n    pay_order: {\n        stages: {\n            to_pay: \"Ready to pay\" {\n                actions: {\n                    pay: \"Pay now\"\n                    carry_on: \"Go back to paying\"\n                }\n            }\n            paid: \"Paid\"\n        }\n    }\n}\n".into(),
        ),
        (
            "policy.jadpo",
            "use orders\n\npolicy {\n    actions: {\n        orders.open_payment: [Access.public]\n        orders.show_order: [Access.public]\n    }\n}\n".into(),
        ),
    ]
}

fn order(number: &str) -> String {
    format!("/orders/00000000-0000-4000-8000-0000000000{number}")
}

fn header<'r>(response: &'r Response, name: &str) -> Option<&'r str> {
    response
        .headers
        .iter()
        .find(|(seen, _)| seen == name)
        .map(|(_, value)| value.as_str())
}

/// The shop whose `config.pay_site` is `site`, and what pressing `button`
/// on an order's page answers.
struct Shop {
    _dir: tempdir::Dir,
    root: std::path::PathBuf,
}

impl Shop {
    fn new(site: &str) -> Shop {
        Shop::of(&files(site))
    }

    fn of(files: &[(&str, String)]) -> Shop {
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        let (dir, root) = project(&files);
        Shop { _dir: dir, root }
    }

    fn press(&self, number: &str, button: &str) -> Response {
        posted_with(
            &self.root,
            &order(number),
            &[
                ("host", "shop.test"),
                ("origin", "http://shop.test"),
                ("content-type", "application/x-www-form-urlencoded"),
            ],
            &format!("_key=k-{number}-{button}&_press=to_pay.{button}"),
        )
    }
}

/// The page never shows the address: it says only which site it may send
/// someone to, which the browser then holds it to as well.
#[test]
fn a_page_names_the_one_site_it_may_leave_for() {
    let shop = Shop::new("https://pay.test/v1");
    let page = get_with(&shop.root, &order("01"), &[]);
    let html = String::from_utf8(page.body.clone()).expect("text");
    assert_eq!(page.status, 200, "{html}");
    assert!(html.contains(">Pay now</button>"), "{html}");
    assert!(html.contains(">Go back to paying</button>"), "{html}");
    assert!(!html.contains("pay.test"), "{html}");
    let policy = header(&page, "content-security-policy").expect("a policy");
    assert!(
        policy.contains("; form-action 'self' https://pay.test; "),
        "{policy}"
    );
    crate::page_quality::hold();
}

#[test]
fn a_button_leaves_for_that_site_and_nowhere_else() {
    let shop = Shop::new("https://pay.test/v1");
    for button in ["pay", "carry_on"] {
        for (number, address) in ADDRESSES {
            let answered = shop.press(number, button);
            let html = String::from_utf8(answered.body.clone()).expect("text");
            if ["01", "06"].contains(&number) {
                assert_eq!(answered.status, 303, "{html}");
                assert_eq!(header(&answered, "location"), Some(address));
                assert_eq!(header(&answered, "cache-control"), Some("no-store"));
                continue;
            }
            // Refused in words, on the page as it is now, and kept for
            // whoever runs the app: never with the address, which could hold
            // anything.
            assert_eq!(answered.status, 500, "{address}: {html}");
            assert_eq!(header(&answered, "location"), None);
            assert!(
                html.contains(
                    "role=\"alert\">We can&#39;t open the other site just now. Try again later.</p>"
                ),
                "{html}"
            );
            assert!(html.contains("<h1>Ready to pay</h1>"), "{html}");
            assert!(!html.contains(address), "{html}");
            let fault = answered.fault.as_ref().expect("a fault");
            assert_eq!(
                fault.kind,
                FaultKind::Provider(
                    "`pay_at` isn't an address on the site `config.pay_site` names".into()
                )
            );
        }
        // No address, such as for an order paid already: the page as it is.
        let stayed = shop.press("99", button);
        assert_eq!(stayed.status, 303);
        assert_eq!(header(&stayed, "location"), Some(order("99").as_str()));
    }
    crate::page_quality::hold();
}

/// A stand-in on this machine will do while the app is made; any other
/// plain HTTP site won't, even one the setting names.
#[test]
fn only_a_stand_in_on_this_machine_may_go_without_https() {
    let shop = Shop::new("http://127.0.0.1:3720");
    let left = shop.press("08", "pay");
    assert_eq!(left.status, 303);
    assert_eq!(header(&left, "location"), Some("http://127.0.0.1:3720/pay"));

    let shop = Shop::new("http://pay.test");
    let refused = shop.press("03", "pay");
    assert_eq!(refused.status, 500);
    let fault = refused.fault.expect("a fault");
    assert_eq!(
        fault.kind,
        FaultKind::Provider("`config.pay_site` isn't an https:// address".into())
    );
    let page = get_with(&shop.root, &order("03"), &[]);
    let policy = header(&page, "content-security-policy").expect("a policy");
    assert!(policy.contains("; form-action 'self'; "), "{policy}");
    crate::page_quality::hold();
}

/// A page that has Jadpo's script as well keeps the policy that lets it run,
/// and leaves the sending of such a button to the browser: the script could
/// read no answer from another site, and would say the press was lost.
#[test]
fn a_page_with_the_script_leaves_for_that_site_too() {
    let mut files = files("https://pay.test/v1");
    for (path, from, to) in [
        (
            "domains/orders/journeys/pay_order.jadpo",
            "                carry_on: {\n",
            "                later: {\n                    on_press: POST /api/orders/{order_id}/pay\n                    keep_offline: true\n                }\n                carry_on: {\n",
        ),
        (
            "domains/orders/translations/en_gb.jadpo",
            "                    pay: \"Pay now\"\n",
            "                    pay: \"Pay now\"\n                    later: \"Remind me\"\n",
        ),
    ] {
        let file = files.iter_mut().find(|(held, _)| *held == path);
        let (_, text) = file.expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{text}");
        *text = text.replace(from, to);
    }
    let shop = Shop::of(&files);
    let page = get_with(&shop.root, &order("01"), &[]);
    let html = String::from_utf8(page.body.clone()).expect("text");
    let head: String = page
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    crate::page_script::has_it(&html, &head, &|path| {
        let file = get_with(&shop.root, path, &[]);
        let head = file
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let text = String::from_utf8(file.body.clone()).expect("text");
        (file.status, head, text)
    });
    let policy = header(&page, "content-security-policy").expect("a policy");
    assert!(
        policy.contains("; form-action 'self' https://pay.test; "),
        "{policy}"
    );
    assert_eq!(
        html.matches("<form method=\"post\" data-leaves>").count(),
        2
    );
    assert_eq!(html.matches("<form method=\"post\" data-keep>").count(), 1);
    // With no JavaScript, or with it, the browser is sent on the same way.
    for button in ["pay", "carry_on"] {
        let left = shop.press("01", button);
        assert_eq!(left.status, 303);
        assert_eq!(
            header(&left, "location"),
            Some("https://pay.test/pay/1?a=b")
        );
    }
    crate::page_quality::hold();
}

/// Another site's page can't send anyone off either.
#[test]
fn another_site_cant_press_it() {
    let shop = Shop::new("https://pay.test");
    for button in ["pay", "carry_on"] {
        let answered = posted_with(
            &shop.root,
            &order("01"),
            &[
                ("host", "shop.test"),
                ("origin", "https://elsewhere.test"),
                ("content-type", "application/x-www-form-urlencoded"),
            ],
            &format!("_press=to_pay.{button}"),
        );
        assert_eq!(answered.status, 403);
        assert_eq!(header(&answered, "location"), None);
    }
    crate::page_quality::hold();
}
