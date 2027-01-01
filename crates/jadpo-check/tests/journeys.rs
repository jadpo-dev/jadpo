//! Area 22's journeys, in the checker: `journey` in a domain's
//! `journeys/` folder takes `path:`, `load:`, a `GET` route its address
//! gives what it needs, and `stages:`, an entity's stage field with an
//! entry for every stage saying who it waits for or how it ends.

use jadpo_db::Layout;

use crate::support;

const APP: (&str, &str) = (
    "app.jadpo",
    "application {\n    apis: {\n        main: {\n            prefix: /api\n        }\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
);

const FILES: [(&str, &str); 8] = [
    (
        "domains/orders/translations/en_gb.jadpo",
        "translations {\n    place_order: {\n        stages: {\n            placed: \"We've got your order\"\n            ready: \"Ready to collect\"\n            collected: \"All done\"\n            cancelled: \"Cancelled\"\n        }\n    }\n    order_moved: \"This order has moved on.\"\n    order_not_found: \"We can't find that order.\"\n}\n",
    ),
    (
        "domains/orders/types/order_stage.jadpo",
        "/// Where an order is.\ntype OrderStage = Enum {\n    placed\n    ready\n    collected\n    cancelled\n}\n",
    ),
    (
        "domains/orders/entities/order.jadpo",
        "use orders/types { OrderStage }\n\n/// An order for collection.\nentity Order {\n    id: Uuid\n    stage: OrderStage\n    paid: Bool\n\n    lifecycle: {\n        initial: {\n            stage: OrderStage.placed\n        }\n        transitions: {\n            pack: {\n                when: stage == OrderStage.placed\n                set: {\n                    stage: OrderStage.ready\n                }\n            }\n            hand_over: {\n                when: stage == OrderStage.ready and paid == true\n                set: {\n                    stage: OrderStage.collected\n                }\n            }\n            cancel: {\n                when: stage == OrderStage.placed\n                set: {\n                    stage: OrderStage.cancelled\n                }\n            }\n        }\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [Access.public]\n        update: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/orders/types/order_view.jadpo",
        "use orders/types { OrderStage }\n\n/// An order as its customer sees it.\ntype OrderView = Output {\n    stage: OrderStage\n    paid: Bool\n}\n",
    ),
    (
        "domains/orders/queries/find_order.jadpo",
        "use orders/entities { Order, OrderNotFound }\nuse orders/types { OrderView }\n\n/// One order.\nquery find_order(order_id: Order.id) fails OrderNotFound -> OrderView {\n    from: Order\n    where: Order.id == order_id\n    missing: OrderNotFound\n}\n",
    ),
    (
        "domains/orders/failures/order_moved.jadpo",
        "/// The order has moved on.\ntype OrderMoved = Failure {\n    kind: FailureKind.conflict\n    message: \"This order has moved on.\"\n}\n",
    ),
    (
        "domains/orders/actions/pack_order.jadpo",
        "use orders/entities { Order, OrderNotFound }\nuse orders/failures { OrderMoved }\n\n/// Marks an order packed.\naction pack_order(order_id: Order.id) fails OrderNotFound, OrderMoved -> Unit {\n    attempt Order.pack(order_id) {\n        conflict: {\n            Order.pack: OrderMoved\n        }\n    }\n}\n",
    ),
    (
        "domains/orders/routes/api_orders.jadpo",
        "use orders/actions { pack_order }\nuse orders/entities { Order }\nuse orders/queries { find_order }\nuse orders/types { OrderView }\n\n/// Orders.\nroutes ApiOrders {\n    prefix: /api/orders\n\n    /// One order.\n    GET /{order_id: Order.id} {\n        output: OrderView\n        authentication: RouteAuthentication.none\n        run: find_order(order_id)\n    }\n\n    /// Marks one packed.\n    POST /{order_id: Order.id}/pack {\n        status: SuccessStatus.no_content\n        authentication: RouteAuthentication.none\n        run: pack_order(order_id)\n    }\n}\n",
    ),
];

const PATH: &str = "domains/orders/journeys/place_order.jadpo";
const JOURNEY: &str = "use orders/entities { Order }\n\n/// A customer orders and collects.\njourney PlaceOrder {\n    path: /orders/{order_id}\n    load: GET /api/orders/{order_id}\n\n    stages: Order.stage {\n        placed: {\n            waits_for: {\n                store: 4h\n            }\n        }\n        ready: {\n            waits_for: {\n                customer: 7d\n            }\n        }\n        collected: {\n            ends: Ending.goal\n        }\n        cancelled: {\n            ends: Ending.stopped\n        }\n    }\n}\n";

fn every(journey: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let mut files = vec![APP];
    files.extend(FILES);
    files.push((PATH, journey));
    files.extend(extra);
    // The routes' API record, which `jadpo records update` writes, isn't
    // what these tests are about.
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect()
}

/// The problems of the project with `from` in the journey written `to`.
fn with(from: &str, to: &str) -> Vec<String> {
    assert_eq!(JOURNEY.matches(from).count(), 1, "{from}");
    every(&JOURNEY.replace(from, to), &[])
}

#[track_caller]
fn one(found: &[String], rule: &str, message: &str) {
    assert_eq!(found, [format!("{PATH} {rule}: {message}")]);
}

#[test]
fn a_whole_journey_has_no_problems() {
    assert_eq!(every(JOURNEY, &[]), Vec::<String>::new());
}

/// The problems in the journey and its words once it holds `items`, its
/// route returns the order's lines, and `words` are in the English file.
fn listing(items: &str, words: &str) -> Vec<String> {
    let journey = JOURNEY
        .replace("{ Order }\n", "{ Order }\nuse orders/types { OrderView }\n")
        .replace("    stages:", &format!("{items}\n    stages:"));
    let mut files = vec![APP, (PATH, &journey)];
    files.push((
        "domains/orders/types/line_view.jadpo",
        "/// One thing in an order.\ntype LineView = Output {\n    title: Text\n    how_many: Int\n}\n",
    ));
    let edited: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| {
            let text = text
                .replace(
                    "use orders/types { OrderStage }\n\n/// An order as",
                    "use orders/types { LineView, OrderStage }\n\n/// An order as",
                )
                .replace(
                    "    paid: Bool\n}\n",
                    "    paid: Bool\n    lines: List<LineView>\n}\n",
                )
                .replace("place_order: {\n", &format!("place_order: {{\n{words}"));
            (*path, text)
        })
        .collect();
    files.extend(edited.iter().map(|(path, text)| (*path, text.as_str())));
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|problem| problem.starts_with(PATH) || problem.contains("translation"));
    found
}

#[test]
fn a_journey_lists_what_its_record_holds() {
    let rows = "    rows: OrderView.lines\n    each: {\n        show: [how_many]\n    }\n";
    let words = "        each: \"{title}\" {\n            show: {\n                how_many: \"How many\"\n            }\n        }\n        none: \"Nothing in it\"\n";
    assert_eq!(listing(rows, words), Vec::<String>::new());
    let unsaid = listing(rows, "").join("\n");
    for word in ["each", "each.show.how_many", "none"] {
        assert!(unsaid.contains(&format!("place_order.{word}`")), "{unsaid}");
    }
    let found = listing("    each: {\n        show: [how_many]\n    }\n", "").join("\n");
    assert!(
        found.contains(
            "journey.item_invalid: `each:` is about a list's rows, and this journey has no `rows:`"
        ),
        "{found}"
    );
    one(
        &listing("    rows: OrderView.paid\n", ""),
        "page.part_invalid",
        "`rows:` isn't a list the page is given",
    );
    let lost = "    rows: OrderView.lines\n    each: {\n        goes_to: /titles/{title}\n    }\n";
    one(
        &listing(
            lost,
            "        each: \"{title}\"\n        none: \"Nothing in it\"\n",
        ),
        "page.link_invalid",
        "No page of the app is at `/titles/{title}`",
    );
}

/// The problems of the journey once it holds `items`, its `placed` stage holds
/// `stage`, and its route says where the order is.
fn mapped(items: &str, stage: &str) -> Vec<String> {
    let journey = JOURNEY
        .replace("{ Order }\n", "{ Order }\nuse orders/types { OrderView }\n")
        .replace("    stages:", &format!("{items}\n    stages:"))
        .replace(
            "        placed: {\n",
            &format!("        placed: {{\n{stage}"),
        );
    let edited: Vec<(&str, String)> = FILES
        .iter()
        .map(|(path, text)| {
            let placed = "    paid: Bool\n    place: Point?\n    shop: Point\n";
            (*path, text.replace("    paid: Bool\n", placed))
        })
        .collect();
    let mut files = vec![APP, (PATH, &journey)];
    files.extend(edited.iter().map(|(path, text)| (*path, text.as_str())));
    let mut found = support::problems(Layout::Project, &files);
    found.retain(|problem| problem.starts_with(PATH) || problem.contains("translation"));
    found
}

#[test]
fn a_journey_and_a_stage_say_where_its_record_is() {
    let none = Vec::<String>::new();
    let place = "    map: OrderView.place\n";
    let shop = "            map: OrderView.shop\n";
    assert_eq!(mapped(place, ""), none);
    assert_eq!(mapped("", shop), none);
    assert_eq!(mapped(place, shop), none);
    for (items, stage) in [
        ("    map: OrderView.paid\n", ""),
        ("", "            map: OrderView.paid\n"),
        (place, "            map: Order.stage\n"),
    ] {
        one(
            &mapped(items, stage),
            "page.part_invalid",
            "`map:` isn't a place the page is given",
        );
    }
    // A phone may show another, or none.
    let on = |part: &str| {
        format!(
            "    platform_overrides: {{ ios: {{ stages: {{ placed: {{ map: {part} }} }} }} }}\n"
        )
    };
    assert_eq!(mapped(&on("none"), shop), none);
    one(
        &mapped(&on("OrderView.paid"), shop),
        "page.part_invalid",
        "On iOS, `map:` isn't a place the page is given",
    );
}

#[test]
fn every_stage_is_covered() {
    one(
        &with(
            "        ready: {\n            waits_for: {\n                customer: 7d\n            }\n        }\n",
            "",
        ),
        "journey.stage_missing",
        "Nothing says what people see at `ready`",
    );
}

#[test]
fn a_stage_the_enum_lacks_is_refused_beside_the_one_it_leaves_out() {
    let found = with("        ready: {", "        redy: {");
    assert!(
        found.contains(&format!(
            "{PATH} journey.stages_invalid: `Order` has no stage `redy`"
        )),
        "{found:?}"
    );
    assert!(
        found.iter().any(|p| p.contains("journey.stage_missing")),
        "{found:?}"
    );
}

#[test]
fn stages_names_a_field_the_lifecycle_moves() {
    one(
        &with("Order.stage {", "Order.paid {"),
        "journey.stages_invalid",
        "`Order.paid` isn't a stage",
    );
}

#[test]
fn a_stage_says_what_happens_next() {
    one(
        &with(
            "            ends: Ending.goal\n",
            "            // nothing yet\n",
        ),
        "journey.stage_next_required",
        "`collected` doesn't say what happens next",
    );
}

#[test]
fn a_stage_a_transition_leaves_is_not_the_end() {
    // `hand_over` starts at `ready` though it asks about `paid` too.
    one(
        &with(
            "            waits_for: {\n                customer: 7d\n            }\n",
            "            ends: Ending.goal\n",
        ),
        "journey.stage_next_required",
        "The journey doesn't end at `ready`: `hand_over` moves it on",
    );
}

#[test]
fn a_stage_never_waits_and_ends() {
    one(
        &with(
            "            ends: Ending.goal\n",
            "            waits_for: {\n                store: 1d\n            }\n            ends: Ending.goal\n",
        ),
        "journey.stage_next_required",
        "`collected` waits for someone and ends",
    );
}

#[test]
fn how_long_is_a_duration() {
    one(
        &with("customer: 7d", "customer: 7"),
        "journey.item_invalid",
        "`customer` doesn't say how long it usually takes",
    );
}

#[test]
fn load_names_a_route_the_app_has() {
    one(
        &with("GET /api/orders/{order_id}", "GET /api/order/{order_id}"),
        "journey.route_invalid",
        "The app has no route `GET /api/order/{order_id}`",
    );
}

#[test]
fn load_never_names_a_route_that_changes_something() {
    one(
        &with(
            "GET /api/orders/{order_id}",
            "POST /api/orders/{order_id}/pack",
        ),
        "journey.route_invalid",
        "`load:` only reads, and `POST` may change something",
    );
}

#[test]
fn load_never_names_a_query() {
    one(
        &with("GET /api/orders/{order_id}", "\"find_order\""),
        "journey.route_invalid",
        "`load:` doesn't name a route",
    );
}

#[test]
fn the_address_gives_the_route_what_it_needs() {
    one(
        &with("path: /orders/{order_id}", "path: /orders/{id}"),
        "journey.route_invalid",
        "Nothing gives `load:` its `{order_id}`",
    );
}

#[test]
fn a_pages_placeholder_is_only_its_name() {
    one(
        &with(
            "path: /orders/{order_id}",
            "path: /orders/{order_id: Order.id}",
        ),
        "journey.path_invalid",
        "A page's placeholder is only its name",
    );
}

/// What a `when:` can refuse isn't known until it can be read, so nothing is
/// said of the `conflict:` that names it.
#[test]
fn a_mistake_in_a_when_isnt_said_of_what_it_refuses_too() {
    let mut files = vec![APP];
    files.extend(FILES);
    files.push((PATH, JOURNEY));
    let entity = "domains/orders/entities/order.jadpo";
    let held = files.iter_mut().find(|(path, _)| *path == entity);
    let (_, text) = held.expect("the order");
    let pack = "pack: {\n                when: stage == OrderStage.placed";
    assert_eq!(text.matches(pack).count(), 1);
    let wrong = text.replace(
        pack,
        "pack: {\n                when: stage in [OrderStage.placed, OrderStage.ready]",
    );
    *text = &wrong;
    let found: Vec<String> = support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| !problem.contains("`api/main.jadpo_record` is missing"))
        .collect();
    assert!(
        matches!(found.as_slice(), [one] if one.starts_with(entity) && one.contains("isn't a condition a lifecycle can use")),
        "{found:#?}"
    );
}

#[test]
fn a_page_never_has_a_routes_address() {
    one(
        &with("path: /orders/{order_id}", "path: /api/orders/{order_id}"),
        "journey.path_taken",
        "`PlaceOrder` is at `/api/orders/{order_id}`, which `GET /api/orders/{order_id}` answers",
    );
}

#[test]
fn two_pages_never_share_an_address() {
    let second = JOURNEY.replace("PlaceOrder", "TrackOrder");
    let found = every(
        JOURNEY,
        &[("domains/orders/journeys/track_order.jadpo", &second)],
    );
    // The second page has no words, which isn't what this test is about.
    let found: Vec<&String> = found
        .iter()
        .filter(|problem| !problem.contains("translation."))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("journey.path_taken"), "{found:?}");
}

#[test]
fn a_stage_s_button_may_be_on_one_platform_alone() {
    let differs = |inside: &str| {
        with(
            "    stages: ",
            &format!(
                "    platform_overrides: {{
        android: {inside}
    }}

    stages: "
            ),
        )
    };
    let found = differs(
        "{ stages: { placed: { actions: { pack: { on_press: POST /api/orders/{order_id}/pack if_refused: { OrderMoved: {} } } } } } }",
    );
    // Its words are all that is missing.
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("translation.")
            && found[0].contains("place_order.stages.placed.actions.pack"),
        "{found:#?}"
    );
    one(
        &differs("{ stages: { placed: { waits_for: { store: 1h } } } }"),
        "page.platform_invalid",
        "`stages.placed.waits_for` can't differ between platforms",
    );
}

#[test]
fn a_missing_item_and_a_misspelt_one_are_said() {
    let found = with("    load: ", "    laod: ");
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found.iter().all(|p| p.contains("journey.item_invalid")),
        "{found:?}"
    );
}

#[test]
fn an_action_still_refuses_a_route_as_a_value() {
    let found = support::problems(
        Layout::Loose,
        &[(
            "main.jadpo",
            "function first() -> Text {\n    var place: Text = GET /orders\n    return place\n}\n",
        )],
    );
    assert!(!found.is_empty());
}
