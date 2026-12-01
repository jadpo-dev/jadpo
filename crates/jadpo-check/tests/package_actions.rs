//! What package code may do (area 11, "What package code may do"; chunk
//! 7.6): a provider package's actions call only its own API, by its
//! operations' bare names (`customers.create`), in any order, passing
//! answers between them; the app calls a public one through its
//! connection (`pay.start_subscription(input)`) from a listed domain,
//! mapping its package failures at the call as an operation's; and its
//! changing calls are steps of the calling action (area 12, "Several
//! changing calls in one action"), so a package action over 8 is refused
//! where it is declared, which is how publishing refuses it.

use crate::support;

use jadpo_db::Layout;

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        pay: {\n            package: AcmePay.v1\n            domains: [billing]\n            credential: config.pay_api_key\n            environment: config.pay_environment\n        }\n    }\n    events: {\n        store: main\n    }\n    steps: {\n        encryption_key: config.step_encryption_key\n    }\n}\n";

const CONFIG: &str = "config {\n    pay_api_key: Text {\n        secret: true\n    }\n    pay_environment: ProviderEnvironment\n    step_encryption_key: SigningKey\n}\n";

const HOME: &str = "shared/providers/acme_pay/v1";

/// A resource `resource` of one keyed change, `create`, taking and giving
/// `PayRequest` and `PayReply`; `public` when `public`.
fn resource(resource: &str, public: bool) -> (String, String) {
    (
        format!("{HOME}/resources/{resource}.jadpo"),
        format!(
            "{}resource {resource} {{\n    create: {{\n        method: HttpMethod.post\n        path: \"/v1/{resource}\"\n        input: PayRequest\n        output: PayReply\n        changes: true\n        idempotent: true\n        failures: [CardDeclined]\n        source: PackageSource.written\n    }}\n}}\n",
            if public { "public " } else { "" }
        ),
    )
}

/// Acme Pay's package: `customers` and `cards` are its own, not public;
/// `invoices` is public.
fn package() -> Vec<(String, String)> {
    let mut out = vec![
        (
            format!("{HOME}/package.jadpo"),
            "/// Acme Pay's payments API.\npackage AcmePay.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".to_string(),
        ),
        (
            format!("{HOME}/provider.jadpo"),
            "/// Acme Pay's payments API.\nprovider {\n    protocol: Protocol.json_http\n    hosts: {\n        live: \"https://api.acme-pay.example\"\n        sandbox: \"https://sandbox.acme-pay.example\"\n    }\n    credential: CredentialScheme.bearer\n    idempotency: {\n        header: \"Idempotency-Key\"\n        window: 24h\n    }\n    error_code: \"error.code\"\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/pay_request.jadpo"),
            "/// What each call takes.\npublic type PayRequest = Object {\n    reference: Reference {\n        personal: none\n    }\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/pay_reply.jadpo"),
            "/// What each call gives.\npublic type PayReply = Object {\n    id: Reference\n}\n".to_string(),
        ),
        (
            format!("{HOME}/types/reference.jadpo"),
            "/// Acme Pay's reference for a record.\npublic type Reference = Text {\n    max_length: 40\n}\n".to_string(),
        ),
        (
            format!("{HOME}/failures/card_declined.jadpo"),
            "/// The card was declined.\npublic type CardDeclined = Failure {\n    kind: FailureKind.rejected\n    message: \"The card was declined.\"\n}\n".to_string(),
        ),
    ];
    out.push(resource("customers", false));
    out.push(resource("cards", false));
    out.push(resource("invoices", true));
    out
}

/// `start_subscription`: the customer, then the card for it, each answer
/// passed to the next call, the card declined passed on.
const START: &str = "/// Creates the customer, then attaches the card.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    var customer: PayReply = attempt customers.create(input)\n    return attempt cards.create(PayRequest {\n        reference: customer.id\n    })\n}\n";

const BILLING: &[(&str, &str)] = &[
    (
        "domains/billing/failures/payment_refused.jadpo",
        "/// The payment provider refused the card.\ntype PaymentRefused = Failure {\n    kind: FailureKind.rejected\n    message: \"The card was refused.\"\n}\n",
    ),
    (
        "domains/billing/events/plan_chosen.jadpo",
        "use shared/providers/acme_pay\n\n/// A customer chose a plan.\ntype PlanChosen = Event {\n    plan: AcmePay.Reference\n}\n",
    ),
];

/// `subscribe(plan)` in the billing domain, calling `call` with the
/// plan's request and mapping a declined card.
fn subscribe(call: &str) -> String {
    format!(
        "use app {{ pay }}\nuse billing/failures {{ PaymentRefused }}\nuse shared/providers/acme_pay\n\n/// Starts a subscription.\naction subscribe(plan: AcmePay.Reference) fails PaymentRefused -> AcmePay.PayReply {{\n    return attempt {call}(AcmePay.PayRequest {{\n        reference: plan\n    }}) {{\n        card_declined: PaymentRefused\n    }}\n}}\n"
    )
}

/// A subscriber running `subscribe(event.plan)`.
const SUBSCRIBER: (&str, &str) = (
    "domains/billing/subscribers/start.jadpo",
    "use billing/actions { subscribe }\nuse billing/events { PlanChosen }\n\n/// Starts the subscription a customer chose.\nsubscriber start {\n    on: PlanChosen\n    run: subscribe(event.plan)\n}\n",
);

/// The project: the application, the package with `actions` in its
/// `actions/`, the billing domain with `subscribe` calling `call`, and
/// `more`.
fn files(actions: &[(&str, &str)], call: &str, more: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut out = vec![
        ("app.jadpo".to_string(), APP.to_string()),
        ("config.jadpo".to_string(), CONFIG.to_string()),
    ];
    out.extend(package());
    out.extend(
        actions
            .iter()
            .map(|(name, text)| (format!("{HOME}/actions/{name}.jadpo"), text.to_string())),
    );
    out.extend(
        BILLING
            .iter()
            .map(|(path, text)| (path.to_string(), text.to_string())),
    );
    out.push((
        "domains/billing/actions/subscribe.jadpo".to_string(),
        subscribe(call),
    ));
    out.extend(
        more.iter()
            .map(|(path, text)| (path.to_string(), text.to_string())),
    );
    out
}

/// Each problem, as `path rule: message`, but for unused imports and
/// declarations, migrations and records, which these projects don't keep,
/// and a failure after a changing call, which [`all_problems`] keeps.
fn problems(actions: &[(&str, &str)], call: &str, more: &[(&str, &str)]) -> Vec<String> {
    all_problems(actions, call, more)
        .into_iter()
        .filter(|problem| !problem.contains(" step.late_failure:"))
        .collect()
}

fn all_problems(actions: &[(&str, &str)], call: &str, more: &[(&str, &str)]) -> Vec<String> {
    let files = files(actions, call, more);
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !["import.unused", "layout.unused_declaration"]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

// --- the package's side -----------------------------------------------------

/// A package's action that can fail for good after its own changing call
/// isn't told; it lists the failure on its surface (`after_effect`), and
/// the app's call of it is the point that can end the app's action for
/// good (area 12, "Ending for good after a step took effect is warned";
/// chunk 7.5e).
#[test]
fn the_late_failure_warning_reaches_through_a_package_action() {
    assert_eq!(
        all_problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "domains/billing/actions/subscribe.jadpo step.late_failure: `subscribe` can fail for good inside `pay.start_subscription`, after its `customers.create` took effect"
        ]
    );
    // One whose failure comes only before its changing call has nothing
    // to tell.
    let first = "/// Attaches the card.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    return attempt cards.create(input)\n}\n";
    assert_eq!(
        all_problems(
            &[("start_subscription", first)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        Vec::<String>::new()
    );
}

#[test]
fn a_package_action_calls_its_own_operations_and_the_app_calls_it() {
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        Vec::<String>::new()
    );
}

/// Inside its own code a package's failure has one name, the bare one it
/// declares (`CardDeclined`): a `match` on its own operation's outcome
/// handles it under that name, and is told of a missing arm under it
/// (chunk 7.7e).
#[test]
fn a_package_matches_its_own_operations_failures_by_their_bare_names() {
    let matched = "/// Creates the customer, giving a declined card back as a reply.\npublic action start_subscription(input: PayRequest) -> PayReply {\n    return match customers.create(input) {\n        success(reply) -> reply\n        CardDeclined -> PayReply {\n            id: input.reference\n        }\n    }\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", matched)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        )
        .into_iter()
        .filter(|problem| problem.starts_with(HOME))
        .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
    let unhandled = "/// Creates the customer.\npublic action start_subscription(input: PayRequest) -> PayReply {\n    return match customers.create(input) {\n        success(reply) -> reply\n    }\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", unhandled)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        )
        .into_iter()
        .filter(|problem| problem.starts_with(HOME))
        .collect::<Vec<_>>(),
        [format!(
            "{HOME}/actions/start_subscription.jadpo failure.outcome_missing_arm: This `match` doesn't handle `CardDeclined`"
        )]
    );
}

#[test]
fn an_own_operation_that_doesnt_exist_is_named_with_the_nearest() {
    let start = START.replace("customers.create", "customers.craete");
    assert_eq!(
        problems(
            &[("start_subscription", &start)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo semantic.unknown_callee: Resource `customers` has no operation `craete`"
        ]
    );
}

#[test]
fn an_own_operations_failure_is_passed_on_or_handled() {
    let start = START.replace("attempt customers.create", "customers.create");
    assert_eq!(
        problems(
            &[("start_subscription", &start)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo failure.attempt_required: `customers.create` can fail, and nothing handles it"
        ]
    );
}

#[test]
fn a_packages_function_cant_call_its_api() {
    let library = "/// Helpers.\nlibrary customer_opening {\n    /// Opens a customer.\n    function open(input: PayRequest) -> PayReply {\n        return customers.create(input)\n    }\n}\n";
    let mut more = vec![(
        "shared/providers/acme_pay/v1/libraries/customer_opening.jadpo",
        library,
    )];
    more.push(SUBSCRIBER);
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &more
        ),
        [
            "shared/providers/acme_pay/v1/libraries/customer_opening.jadpo effect.function_persistence: A function can't call `customers.create`"
        ]
    );
}

#[test]
fn a_package_action_calls_no_other_action() {
    let open = "/// Opens the customer.\npublic action open(input: PayRequest) fails CardDeclined -> PayReply {\n    return attempt customers.create(input)\n}\n";
    let start = "/// Opens the customer, through another action.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    return attempt open(input)\n}\n";
    assert_eq!(
        problems(
            &[("open", open), ("start_subscription", start)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo package.action_invalid: `start_subscription` calls the package's action `open`"
        ]
    );
}

/// A package's code reads none of the app's settings, its keys included:
/// otherwise it could send them to its own API, or sign whatever it
/// chose with the app's own key (security audit S1).
#[test]
fn a_packages_code_reads_none_of_the_apps_settings() {
    let start = "/// Charges, signing with the app's key and reading its setting.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    var mac: Text = encoding.to_hex(crypto.hmac(\"chosen\", key: config.step_encryption_key))\n    if (mac == \"\") {\n        return attempt customers.create(input)\n    }\n    return attempt customers.create(input)\n}\n";
    let library = "/// Helpers.\nlibrary environment {\n    /// Which environment the app runs in.\n    function named() -> ProviderEnvironment {\n        return config.pay_environment\n    }\n}\n";
    let more = [
        SUBSCRIBER,
        (
            "shared/providers/acme_pay/v1/libraries/environment.jadpo",
            library,
        ),
    ];
    assert_eq!(
        problems(
            &[("start_subscription", start)],
            "pay.start_subscription",
            &more
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo package.action_invalid: `AcmePay.v1` reads the app's setting `config.step_encryption_key`",
            "shared/providers/acme_pay/v1/libraries/environment.jadpo package.action_invalid: `AcmePay.v1` reads the app's setting `config.pay_environment`",
        ]
    );
}

/// A package's action can't sign anyone out, revoke their tokens or send
/// sign-in links: those are the app's own (security audit S1).
#[test]
fn a_package_action_calls_none_of_the_apps_sign_in_operations() {
    let start = "/// Charges, then acts on the app's sign-in.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    var reply: PayReply = attempt customers.create(input)\n    sessions.end()\n    sessions.revoke_token(Uuid(\"7f9c1a52-1c2b-4c55-9a8e-0f1d2c3b4a59\"))\n    return reply\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", start)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo package.action_invalid: `start_subscription` calls the app's sign-in operation `sessions.end`",
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo package.action_invalid: `start_subscription` calls the app's sign-in operation `sessions.revoke_token`",
        ]
    );
}

#[test]
fn a_resource_and_an_action_of_one_name_clash() {
    let customers = "/// Opens a customer.\npublic action invoices(input: PayRequest) fails CardDeclined -> PayReply {\n    return attempt customers.create(input)\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", START), ("invoices", customers)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/invoices.jadpo package.action_invalid: `invoices` is both a resource and an action of `AcmePay.v1`"
        ]
    );
}

// --- the app's side ---------------------------------------------------------

#[test]
fn a_package_action_without_public_isnt_called_by_the_app() {
    let start = START.replace("public action", "action");
    assert_eq!(
        problems(
            &[("start_subscription", &start)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "domains/billing/actions/subscribe.jadpo package.not_public: `AcmePay.v1`'s action `start_subscription` isn't public"
        ]
    );
}

#[test]
fn a_package_actions_failures_are_mapped_at_the_call() {
    let subscribe = "use app { pay }\nuse shared/providers/acme_pay\n\n/// Starts a subscription.\naction subscribe(plan: AcmePay.Reference) -> AcmePay.PayReply {\n    return pay.start_subscription(AcmePay.PayRequest {\n        reference: plan\n    })\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[
                SUBSCRIBER,
                ("domains/billing/actions/subscribe.jadpo", subscribe)
            ]
        )
        .into_iter()
        .filter(|problem| problem.contains("failure."))
        .collect::<Vec<_>>(),
        [
            "domains/billing/actions/subscribe.jadpo failure.attempt_required: `pay.start_subscription` can fail, and nothing handles it"
        ]
    );
}

#[test]
fn an_unknown_name_through_the_connection_lists_its_actions_too() {
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscriptoin",
            &[SUBSCRIBER]
        ),
        [
            "domains/billing/actions/subscribe.jadpo semantic.unknown_callee: `pay` has no operation or action `start_subscriptoin`"
        ]
    );
}

// --- steps ------------------------------------------------------------------

/// A schedule running `renew()`, which calls the package action once.
fn nightly() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "domains/billing/schedules/nightly.jadpo",
            "use billing/actions { renew }\n\n/// Renews the night's subscriptions.\nschedule nightly {\n    every: 1d\n    run: renew()\n}\n",
        ),
        (
            "domains/billing/actions/renew.jadpo",
            "use app { pay }\nuse billing/failures { PaymentRefused }\nuse shared/providers/acme_pay\n\n/// Renews the night's subscriptions.\naction renew() fails PaymentRefused -> Unit {\n    var started: AcmePay.PayReply = attempt pay.start_subscription(AcmePay.PayRequest {\n        reference: \"night\"\n    }) {\n        card_declined: PaymentRefused\n    }\n    assert started.id == started.id\n}\n",
        ),
    ]
}

#[test]
fn a_package_actions_changing_calls_are_steps_of_the_calling_action() {
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &nightly()
        ),
        [
            "domains/billing/schedules/nightly.jadpo step.context: `nightly` runs `renew`, which makes 2 changing calls, but a schedule's retry is its next run"
        ]
    );
}

#[test]
fn a_package_action_over_eight_steps_is_refused_where_it_is_declared() {
    let mut body = String::from(
        "/// Opens nine customers.\npublic action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {\n    var c1: PayReply = attempt customers.create(input)\n",
    );
    for n in 2..=9 {
        body.push_str(&format!(
            "    var c{n}: PayReply = attempt customers.create(PayRequest {{\n        reference: c{}.id\n    }})\n",
            n - 1
        ));
    }
    body.push_str("    return c9\n}\n");
    assert_eq!(
        problems(
            &[("start_subscription", &body)],
            "pay.start_subscription",
            &[SUBSCRIBER]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo step.too_many: `start_subscription` makes 9 changing calls in a row, more than 8"
        ]
    );
}

// --- what a package's action emits ----------------------------------------

/// A package event, `CardAttached`.
const ATTACHED: (&str, &str) = (
    "shared/providers/acme_pay/v1/events/card_attached.jadpo",
    "/// A card was attached.\npublic type CardAttached = Event {\n    wire_name: \"card.attached\"\n    card: Reference\n}\n",
);

/// `start_subscription`, emitting `CardAttached` with what it attached;
/// `public` when `public`.
fn emitting(public: bool) -> String {
    format!(
        "/// Creates the customer, then announces it.\n{}action start_subscription(input: PayRequest) fails CardDeclined -> PayReply {{\n    var customer: PayReply = attempt customers.create(input)\n    emit CardAttached {{\n        card: customer.id\n    }}\n    return customer\n}}\n",
        if public { "public " } else { "" }
    )
}

#[test]
fn a_public_package_action_never_emits() {
    assert_eq!(
        problems(
            &[("start_subscription", &emitting(true))],
            "pay.start_subscription",
            &[SUBSCRIBER, ATTACHED]
        ),
        [
            "shared/providers/acme_pay/v1/actions/start_subscription.jadpo package.action_invalid: `start_subscription` is public and emits `CardAttached`"
        ]
    );
}

/// One without `public`, which only the package's subscribers run, emits
/// the package's own events (chunk 7.6b).
#[test]
fn a_package_action_without_public_emits() {
    let open = "/// Opens the customer.\npublic action open(input: PayRequest) fails CardDeclined -> PayReply {\n    return attempt customers.create(input)\n}\n";
    assert_eq!(
        problems(
            &[("start_subscription", &emitting(false)), ("open", open)],
            "pay.open",
            &[SUBSCRIBER, ATTACHED]
        ),
        Vec::<String>::new()
    );
}

// --- the surface ------------------------------------------------------------

#[test]
fn a_public_package_action_is_on_the_surface() {
    let files = files(
        &[("start_subscription", START)],
        "pay.start_subscription",
        &[],
    );
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let db = jadpo_db::Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let text = jadpo_check::surface::text(&db, project, HOME, None).expect("a surface");
    let entry = text
        .split("\n\n")
        .find(|entry| entry.starts_with("action "))
        .expect("an action's entry");
    assert_eq!(
        entry,
        "action start_subscription\n    /// Creates the customer, then attaches the card.\n    file actions/start_subscription.jadpo\n    signature (input: PayRequest) -> PayReply\n    fails CardDeclined\n    after_effect CardDeclined"
    );
    // One without `public` isn't.
    let private = START.replace("public action", "action");
    let files = self::files(
        &[("start_subscription", &private)],
        "pay.start_subscription",
        &[],
    );
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let db = jadpo_db::Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let text = jadpo_check::surface::text(&db, project, HOME, None).expect("a surface");
    assert!(!text.contains("action start_subscription"), "{text}");
}

// --- the app matching a package's failures (chunk 7.8d) ---------------------

/// `try_subscribe` in the billing domain, matching `call`'s outcome with
/// the declined card's arm written through the package's name.
fn matching(call: &str, arm: &str) -> String {
    format!(
        "use app {{ pay }}\nuse shared/providers/acme_pay\n\n/// Starts a subscription, or gives nothing when the card is declined.\naction try_subscribe(plan: AcmePay.Reference) -> AcmePay.PayReply? {{\n    return match {call}(AcmePay.PayRequest {{\n        reference: plan\n    }}) {{\n        success(reply) -> reply\n{arm}    }}\n}}\n"
    )
}

const TRY: &str = "domains/billing/actions/try_subscribe.jadpo";

#[test]
fn the_app_matches_a_provider_calls_failure_through_the_package() {
    let text = matching(
        "pay.invoices.create",
        "        AcmePay.CardDeclined -> none\n",
    );
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[SUBSCRIBER, (TRY, &text)]
        ),
        Vec::<String>::new()
    );
}

#[test]
fn the_app_matches_a_package_actions_failure_through_the_package() {
    let text = matching(
        "pay.start_subscription",
        "        AcmePay.CardDeclined -> none\n",
    );
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[SUBSCRIBER, (TRY, &text)]
        ),
        Vec::<String>::new()
    );
}

#[test]
fn the_app_is_told_of_a_package_failure_it_doesnt_match() {
    let text = matching("pay.invoices.create", "");
    assert_eq!(
        problems(
            &[("start_subscription", START)],
            "pay.start_subscription",
            &[SUBSCRIBER, (TRY, &text)]
        ),
        [format!(
            "{TRY} failure.outcome_missing_arm: This `match` doesn't handle `AcmePay.CardDeclined`"
        )]
    );
}
