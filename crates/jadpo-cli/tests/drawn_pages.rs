//! A journey's page, drawn (area 22, "Drawing pages"; chunk PG6): a `GET`
//! of its address answers with finished HTML, made from what its route
//! answered and the words of the reader's language. The route here runs an
//! action that reads no store, so nothing is live.

use jadpo_runtime::http::Response;

use crate::served_openapi::{get_with, project};

pub(crate) const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb, Locale.en_us]\n}\n",
    ),
    (
        "domains/orders/types/order_stage.jadpo",
        "/// Where an order is.\ntype OrderStage = Enum {\n    placed\n    collected\n}\n",
    ),
    (
        "domains/orders/types/order_view.jadpo",
        "use orders/types { OrderStage }\n\n/// Who an order is for.\ntype BuyerName = Text {\n    max_length: 80\n}\n\n/// An order as its customer sees it.\ntype OrderView = Output {\n    stage: OrderStage\n    buyer: BuyerName\n    items: Int\n    packed: Bool\n}\n",
    ),
    (
        "domains/orders/entities/order.jadpo",
        "use orders/types { OrderStage }\n\n/// An order for collection.\nentity Order {\n    id: Uuid\n    stage: OrderStage\n\n    lifecycle: {\n        initial: {\n            stage: OrderStage.placed\n        }\n        transitions: {\n            hand_over: {\n                when: stage == OrderStage.placed\n                set: {\n                    stage: OrderStage.collected\n                }\n            }\n        }\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/orders/failures/order_gone.jadpo",
        "/// There is no such order.\ntype OrderGone = Failure {\n    kind: FailureKind.not_found\n    message: \"We can't find that order.\"\n}\n",
    ),
    (
        "domains/orders/failures/order_held.jadpo",
        "/// It can't be shown until the shop has gone through it.\ntype OrderHeld = Failure {\n    kind: FailureKind.conflict\n    message: \"That order is being checked.\"\n    client: {\n        buyer: PresentationText\n        ahead: Int\n        placed_on: CalendarDate\n        ready_at: Instant\n        wait: Duration\n    }\n}\n",
    ),
    (
        "domains/orders/actions/show_order.jadpo",
        r#"use orders/entities { Order }
use orders/failures { OrderGone, OrderHeld }
use orders/types { OrderStage, OrderView }

/// One order.
action show_order(order_id: Order.id) fails OrderGone, OrderHeld -> OrderView {
    if (order_id == Uuid("00000000-0000-4000-8000-000000000404")) {
        reject OrderGone
    }
    if (order_id == Uuid("00000000-0000-4000-8000-000000000409")) {
        reject OrderHeld {
            buyer: "<i>Jo</i>"
            ahead: 1200
            placed_on: CalendarDate("2026-12-03")
            ready_at: Instant("2026-12-04T09:05:00Z")
            wait: 90m
        }
    }
    return OrderView {
        stage: OrderStage.placed
        buyer: "<b>Tom & Jo</b>"
        items: 1200
        packed: order_id != Uuid("00000000-0000-4000-8000-000000000001")
    }
}
"#,
    ),
    (
        "domains/orders/actions/hand_over_order.jadpo",
        "use orders/entities { Order }\n\n/// The store hands it over.\naction hand_over_order(order_id: Order.id) {\n}\n",
    ),
    (
        "domains/orders/routes/api_orders.jadpo",
        "use orders/actions { hand_over_order, show_order }\nuse orders/entities { Order }\nuse orders/types { OrderView }\n\n/// Orders.\nroutes ApiOrders {\n    prefix: /api/orders\n\n    /// One order.\n    GET /{order_id: Order.id} {\n        authentication: RouteAuthentication.none\n        output: OrderView\n        run: show_order(order_id)\n    }\n\n    /// Hands it over.\n    POST /{order_id: Order.id}/hand-over {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: hand_over_order(order_id)\n    }\n}\n",
    ),
    (
        "domains/orders/journeys/place_order.jadpo",
        "use orders/entities { Order }\nuse orders/types { OrderView }\n\n/// A customer orders and collects.\njourney PlaceOrder {\n    path: /orders/{order_id}\n    load: GET /api/orders/{order_id}\n\n    stages: Order.stage {\n        placed: {\n            waits_for: {\n                store: 4h\n            }\n            actions: {\n                hand_over: {\n                    on_press: POST /api/orders/{order_id}/hand-over\n                    needs: OrderView.packed\n                }\n            }\n        }\n        collected: {\n            ends: Ending.goal\n        }\n    }\n}\n",
    ),
    (
        "domains/orders/translations/en_gb.jadpo",
        "translations {\n    place_order: {\n        stages: {\n            placed: \"Thanks, {buyer}\" {\n                say: \"We're packing {items} things.\"\n                actions: {\n                    hand_over: \"Hand over to {buyer}\" {\n                        needs: \"Pack it first.\"\n                    }\n                }\n            }\n            collected: \"All done\"\n        }\n    }\n    order_gone: \"We can't find that order.\"\n    order_held: \"{buyer}, {ahead} orders are ahead of yours, placed {placed_on}. Come back at {ready_at}, or wait {wait}.\"\n}\n",
    ),
    (
        "domains/orders/translations/en_us.jadpo",
        "translations {\n    place_order: {\n        stages: {\n            placed: \"Order placed, {buyer}\" {\n                say: \"Packing {items} items.\"\n                actions: {\n                    hand_over: \"Hand over\" {\n                        needs: \"Pack it first.\"\n                    }\n                }\n            }\n            collected: \"Picked up\"\n        }\n    }\n    order_gone: \"No such order.\"\n    order_held: \"Placed {placed_on}, ready {ready_at}.\"\n}\n",
    ),
    (
        "policy.jadpo",
        "use orders\n\npolicy {\n    actions: {\n        orders.hand_over_order: [Access.public]\n        orders.show_order: [Access.public]\n    }\n}\n",
    ),
];

pub(crate) const ORDER: &str = "/orders/00000000-0000-4000-8000-000000000001";

pub(crate) fn header<'r>(response: &'r Response, name: &str) -> Vec<&'r str> {
    response
        .headers
        .iter()
        .filter(|(seen, _)| seen == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

pub(crate) fn text(response: &Response) -> String {
    String::from_utf8(response.body.clone()).expect("text")
}

#[test]
fn a_page_is_drawn_from_what_its_route_answers() {
    let (_dir, root) = project(FILES);

    // What a record holds is text, never HTML, and a number is written the
    // reader's way.
    let page = get_with(&root, ORDER, &[]);
    let html = text(&page);
    assert_eq!(page.status, 200, "{html}");
    assert!(
        html.starts_with("<!doctype html>\n<html lang=\"en-GB\">"),
        "{html}"
    );
    assert!(
        html.contains("<h1>Thanks, &lt;b&gt;Tom &amp; Jo&lt;/b&gt;</h1>"),
        "{html}"
    );
    assert!(
        html.contains("<p>We&#39;re packing 1,200 things.</p>"),
        "{html}"
    );
    assert_eq!(header(&page, "content-type"), ["text/html; charset=utf-8"]);
    assert_eq!(header(&page, "cache-control"), ["no-store"]);
    assert_eq!(header(&page, "x-content-type-options"), ["nosniff"]);
    let policy = header(&page, "content-security-policy");
    assert!(
        policy.len() == 1 && policy[0].starts_with("default-src 'none'"),
        "{policy:?}"
    );
    // Its look comes with it, and is the only style let in: the policy
    // names it by the hash a browser makes of what is between the tags.
    let look = html
        .split_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(look, _)| look)
        .expect("a look");
    assert!(look.starts_with("@layer jadpo {"), "{look}");
    let hash = jadpo_value::hash::sha256(look.as_bytes());
    let named = format!(
        "style-src 'sha256-{}';",
        jadpo_value::encoding::to_base64(&hash)
    );
    assert!(policy[0].contains(&named), "{policy:?}");
    assert!(!html.contains(" style="), "{html}");
    // The app serves the typeface itself, for a browser to keep for good.
    let font = look
        .split_once("url(")
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(font, _)| font)
        .expect("a typeface");
    let font = get_with(&root, font, &[]);
    assert_eq!(font.status, 200);
    assert_eq!(header(&font, "content-type"), ["font/woff2"]);
    assert_eq!(
        header(&font, "cache-control"),
        ["public, max-age=31536000, immutable"]
    );
    assert!(font.body.starts_with(b"wOF2"));
    assert_eq!(page.route.as_deref(), Some("GET /orders/{order_id}"));

    // A button that can't be pressed yet says why.
    assert!(
        html.contains("<p class=\"needs\" id=\"needs-hand_over\">Pack it first.</p>")
            && html
                .contains(" disabled aria-describedby=\"needs-hand_over\">Hand over to &lt;b&gt;"),
        "{html}"
    );
    let packed = text(&get_with(
        &root,
        "/orders/00000000-0000-4000-8000-000000000002",
        &[],
    ));
    assert!(!packed.contains(" disabled"), "{packed}");
    assert!(packed.contains("class=\"primary\""), "{packed}");

    // In the reader's own language.
    let american = text(&get_with(&root, ORDER, &[("accept-language", "en-US")]));
    assert!(american.contains("<html lang=\"en-US\">"), "{american}");
    assert!(american.contains("<h1>Order placed, "), "{american}");

    // The route's own answer is still JSON.
    let json = get_with(&root, &format!("/api{ORDER}"), &[]);
    assert_eq!(header(&json, "content-type"), ["application/json"]);

    // What the route refuses, the page refuses, in words.
    let gone = get_with(&root, "/orders/00000000-0000-4000-8000-000000000404", &[]);
    assert_eq!(gone.status, 404);
    assert!(
        text(&gone).contains("<h1>We can&#39;t find that order.</h1>"),
        "{}",
        text(&gone)
    );
    // In the reader's language, each value written their way.
    let american = [("accept-language", "en-US")];
    let gone = "/orders/00000000-0000-4000-8000-000000000404";
    assert!(
        text(&get_with(&root, gone, &american)).contains("<h1>No such order.</h1>"),
        "{}",
        text(&get_with(&root, gone, &american))
    );
    let held = "/orders/00000000-0000-4000-8000-000000000409";
    let british = get_with(&root, held, &[]);
    assert_eq!(british.status, 409);
    assert!(
        text(&british).contains("<h1>&lt;i&gt;Jo&lt;/i&gt;, 1,200 orders are ahead of yours, placed 3 Dec 2026. Come back at 4 December 2026 at 09:05 UTC, or wait 1 hour, 30 minutes.</h1>"),
        "{}",
        text(&british)
    );
    let held = text(&get_with(&root, held, &american));
    assert!(
        held.contains("<h1>Placed Dec 3, 2026, ready December 4, 2026 at 9:05 AM UTC.</h1>"),
        "{held}"
    );
    let unreadable = get_with(&root, "/orders/%3Cscript%3E", &[]);
    assert!(unreadable.status >= 400);
    assert!(
        !text(&unreadable).contains("<script"),
        "{}",
        text(&unreadable)
    );
    crate::page_quality::hold();
}

/// The web has a page as `platform_overrides:` leaves it there, what differs
/// on a phone changes nothing, and a page that isn't on the web isn't there.
#[test]
fn a_page_is_drawn_as_the_web_has_it() {
    let drawn = |items: &str| {
        let files: Vec<(&str, String)> = FILES
            .iter()
            .map(|&(path, text)| {
                let text = text.replacen(
                    "    load: GET /api/orders/{order_id}\n",
                    &format!("    load: GET /api/orders/{{order_id}}\n{items}"),
                    1,
                );
                (path, text)
            })
            .collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let (_dir, root) = project(&files);
        let page = get_with(&root, ORDER, &[]);
        (page.status, text(&page).contains("Hand over to"))
    };
    let differs = |platform: &str| {
        format!(
            "    platform_overrides: {{ {platform}: {{ stages: {{ placed: {{ actions: none }} }} }} }}\n"
        )
    };
    assert_eq!(drawn(&differs("android")), (200, true));
    assert_eq!(drawn(&differs("web")), (200, false));
    let phones = "    supported_platforms: [Platform.ios, Platform.android]\n";
    assert_eq!(drawn(phones), (404, false));
    crate::page_quality::hold_the_web();
}

#[test]
fn a_page_takes_the_apps_own_brand_colour() {
    let files: Vec<(&str, String)> = FILES
        .iter()
        .map(|&(path, text)| {
            let text = match path {
                "app.jadpo" => text.replacen(
                    "application {\n",
                    "application {\n    theme: {\n        brand: \"#c8324f\"\n    }\n",
                    1,
                ),
                _ => text.to_string(),
            };
            (path, text)
        })
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let (_dir, root) = project(&files);
    let page = get_with(&root, "/orders/00000000-0000-4000-8000-000000000001", &[]);
    assert_eq!(page.status, 200);
    let html = String::from_utf8(page.body.clone()).expect("text");
    let theme = html
        .split_once("</style><style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(theme, _)| theme)
        .expect("the app's own shades, after Jadpo's look");
    assert!(
        theme.starts_with(":root{--brand:#c8324f;--on-brand:#ffffff;"),
        "{theme}"
    );
    let hash = jadpo_value::hash::sha256(theme.as_bytes());
    let named = format!(" 'sha256-{}';", jadpo_value::encoding::to_base64(&hash));
    let policy = header(&page, "content-security-policy");
    assert!(policy[0].contains(&named), "{policy:?}");
    crate::page_quality::hold();
}

/// An app's own CSS (area 22, "Your own CSS"): sent after Jadpo's look, let
/// in by the page's policy, and given the names it may use.
#[test]
fn a_page_takes_the_apps_own_css() {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|&(path, text)| {
            let text = match path {
                "app.jadpo" => text.replacen(
                    "application {\n",
                    "application {\n    theme: {\n        colours: {\n            sale: {\n                light: \"#b3261e\"\n                dark: \"#ff9a9a\"\n            }\n        }\n        sizes: {\n            poster: 320\n        }\n    }\n",
                    1,
                ),
                _ => text.to_string(),
            };
            (path, text)
        })
        .collect();
    files.push((
        "app.css",
        "/* Ours. */\nh1 {\n    color: var(--sale);\n    max-width: var(--poster);\n}\n"
            .to_string(),
    ));
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let (_dir, root) = project(&files);
    let page = get_with(&root, "/orders/00000000-0000-4000-8000-000000000001", &[]);
    assert_eq!(page.status, 200);
    let html = String::from_utf8(page.body.clone()).expect("text");
    let theme = html
        .split_once("</style><style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(theme, _)| theme)
        .expect("the app's own CSS, after Jadpo's look");
    assert!(
        theme.starts_with(":root{--sale:#b3261e;--size-4:0.25rem;"),
        "{theme}"
    );
    assert!(
        theme.contains(
            "--poster:20rem;}@media(prefers-color-scheme:dark){:root{--sale:#ff9a9a;}}h1 {"
        ),
        "{theme}"
    );
    assert!(!theme.contains("Ours"), "{theme}");
    assert!(html.contains("<body class=\"page-"), "{html}");
    let hash = jadpo_value::hash::sha256(theme.as_bytes());
    let named = format!(" 'sha256-{}';", jadpo_value::encoding::to_base64(&hash));
    let policy = header(&page, "content-security-policy");
    assert!(policy[0].contains(&named), "{policy:?}");
    crate::page_quality::hold();
}

#[test]
fn a_time_is_marked_to_be_written_where_its_reader_is() {
    let mut files: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| (*path, (*text).to_string()))
        .collect();
    for (path, from, to) in [
        (
            "domains/orders/types/order_view.jadpo",
            "    packed: Bool\n",
            "    packed: Bool\n    ready_at: Instant\n    ready_on: CalendarDate\n    opens: LocalTime\n    rings: LocalTime?\n    shuts: LocalDateTime\n",
        ),
        (
            "domains/orders/actions/show_order.jadpo",
            "        items: 1200\n",
            "        items: 1200\n        ready_at: Instant(\"2026-12-04T23:05:00Z\")\n        ready_on: CalendarDate(\"2026-12-04\")\n        opens: LocalTime {\n            hour: 9\n            minute: 30\n            second: 0\n        }\n        rings: LocalTime {\n            hour: 7\n            minute: 5\n            second: 20\n        }\n        shuts: LocalDateTime {\n            date: CalendarDate(\"2026-12-05\")\n            time: LocalTime {\n                hour: 17\n                minute: 0\n                second: 0\n            }\n        }\n",
        ),
        (
            "domains/orders/journeys/place_order.jadpo",
            "    stages: Order.stage {\n",
            "    show: [ready_at, ready_on, opens, rings, shuts]\n\n    stages: Order.stage {\n",
        ),
        (
            "domains/orders/translations/en_gb.jadpo",
            "        stages: {\n",
            "        show: {\n            ready_at: \"Ready at\"\n            ready_on: \"Ready on\"\n            opens: \"Opens\"\n            rings: \"Rings\"\n            shuts: \"Shuts\"\n        }\n        stages: {\n",
        ),
        (
            "domains/orders/translations/en_us.jadpo",
            "        stages: {\n",
            "        show: {\n            ready_at: \"Ready at\"\n            ready_on: \"Ready on\"\n            opens: \"Opens\"\n            rings: \"Rings\"\n            shuts: \"Shuts\"\n        }\n        stages: {\n",
        ),
    ] {
        let (_, text) = files
            .iter_mut()
            .find(|(held, _)| *held == path)
            .expect("the file");
        assert_eq!(text.matches(from).count(), 1, "{path}: {from}");
        *text = text.replace(from, to);
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let (_dir, root) = project(&files);
    let html = text(&get_with(&root, ORDER, &[]));
    // With no script it is the time in UTC, and says so.
    assert!(
        html.contains("<dt>Ready at</dt><dd><time data-local datetime=\"2026-12-04T23:05:00Z\">4 December 2026 at 23:05 UTC</time></dd>"),
        "{html}"
    );
    // A day with no time is the same day wherever it is read.
    assert!(
        html.contains("<dt>Ready on</dt><dd>4 Dec 2026</dd>"),
        "{html}"
    );
    // Nor does a clock's own time have a zone to write it in.
    for clock in [
        "<dt>Opens</dt><dd>09:30</dd>",
        "<dt>Rings</dt><dd>07:05:20</dd>",
        "<dt>Shuts</dt><dd>5 December 2026 at 17:00</dd>",
    ] {
        assert!(html.contains(clock), "{clock}: {html}");
    }
    // The page is sent the script that writes it, and only for that.
    assert!(html.contains("<script src=\"/_jadpo/page-"), "{html}");
    let (_dir, root) = project(FILES);
    let html = text(&get_with(&root, ORDER, &[]));
    assert!(!html.contains("<script"), "{html}");
    crate::page_quality::hold();
}
