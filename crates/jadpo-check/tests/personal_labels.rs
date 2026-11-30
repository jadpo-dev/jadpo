//! Personal-data labels on what a package sends (area 15, "What a package
//! sends"; chunk K8): every field of a type a provider package's operation
//! sends, however deep, carries a category, a standard type that is
//! personal data, or `personal: none`. A field with none is
//! `package.personal_unlabelled` in a package the app can change, and an
//! app's personal data given to a field labelled `none` is
//! `data.personal_into_unmarked`, naming the field, the operation and its
//! host, declinable with a reason.

use jadpo_db::{Database, Layout, Locked, Source, package_digest, write_lock};

use crate::support;

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        pay: {\n            package: Tidepay.v1\n            domains: [billing]\n            credential: config.pay_api_key\n            environment: config.pay_environment\n        }\n    }\n}\n";

const CONFIG: &str = "config {\n    pay_api_key: Text {\n        secret: true\n    }\n    pay_environment: ProviderEnvironment\n}\n";

/// The charge a package sends, with each of the three labels and a field
/// holding an object whose own fields carry theirs.
const CHARGE_REQUEST: &str = "/// A charge to make.
public type ChargeRequest = Object {
    amount: Money {
        personal: none
    }
    memo: Text {
        personal: PersonalData.financial
    }
    reference: Text {
        personal: none
    }
    receipt_email: Email
    payer: Payer
}
";

const PAYER: &str = "/// Who pays.
public type Payer = Object {
    name: Text {
        personal: PersonalData.identifying
    }
    country: Country {
        personal: none
    }
}
";

/// The provider package's files in `home`, with `request` and `payer` as
/// the two types it sends.
fn package(home: &str, request: &str, payer: &str) -> Vec<(String, String)> {
    let at = |path: &str| format!("{home}/{path}");
    vec![
        (
            at("package.jadpo"),
            "/// Tidepay's payments API.\npackage Tidepay.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n".to_string(),
        ),
        (
            at("provider.jadpo"),
            "/// Tidepay's payments API.\nprovider {\n    protocol: Protocol.json_http\n    hosts: {\n        live: \"https://api.tidepay.example\"\n        sandbox: \"https://sandbox.tidepay.example\"\n    }\n    credential: CredentialScheme.bearer\n}\n".to_string(),
        ),
        (at("types/charge_request.jadpo"), request.to_string()),
        (at("types/payer.jadpo"), payer.to_string()),
        (
            at("types/charge.jadpo"),
            // What a package receives needs no label: only what it sends.
            "/// A charge Tidepay made.\npublic type Charge = Object {\n    id: Text\n    note: Text\n}\n".to_string(),
        ),
        (
            at("resources/charges.jadpo"),
            "public resource charges {\n    create: {\n        method: HttpMethod.post\n        path: \"/v1/charges\"\n        input: ChargeRequest\n        output: Charge\n        changes: true\n        source: PackageSource.written\n    }\n}\n".to_string(),
        ),
    ]
}

const USER: (&str, &str) = (
    "domains/billing/entities/user.jadpo",
    "/// Someone who pays.\nentity User {\n    id: Uuid\n    email: Email {\n        unique: true\n    }\n    name: Text {\n        personal: PersonalData.identifying\n    }\n    plan: Text\n    person: true\n\n    policy: {\n        read: [Access.public]\n    }\n}\n",
);

/// `billing`'s action `charge`, charging a user, with `reference` and
/// `memo` as what it sends in those fields and `above` written above it.
fn charge(above: &str, reference: &str) -> String {
    format!(
        "use app {{ pay }}\nuse billing/entities {{ User, UserNotFound }}\nuse shared/providers/tidepay\n\n/// Charges a user.\n{above}action charge(user_id: User.id) fails UserNotFound -> Tidepay.Charge {{\n    var user: User = attempt User.get(user_id)\n    return pay.charges.create(Tidepay.ChargeRequest {{\n        amount: money.from_minor(1000, Currency.gbp)\n        memo: user.plan\n        reference: {reference}\n        receipt_email: user.email\n        payer: Tidepay.Payer {{\n            name: user.name\n            country: Country.gb\n        }}\n    }})\n}}\n"
    )
}

fn project_of(db: &Database, files: &[(String, String)]) -> jadpo_db::Project {
    let mut all: Vec<(&str, &str)> = vec![("app.jadpo", APP), ("config.jadpo", CONFIG), USER];
    all.extend(
        files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );
    support::project(db, Layout::Project, &all)
}

/// Each problem as `path:line rule: message`, but the unused.
fn problems(files: &[(String, String)]) -> Vec<String> {
    let db = Database::default();
    let project = project_of(&db, files);
    jadpo_check::check(&db, project)
        .iter()
        .filter(|d| {
            !matches!(
                d.rule.id,
                "layout.unused_declaration"
                    | "import.unused"
                    | "record.out_of_date"
                    | "semantic.unused_variable"
            )
        })
        .map(|d| {
            let path = d
                .primary
                .as_ref()
                .map_or(String::new(), |label| label.span.path.clone());
            format!("{path} {}: {}", d.rule.id, d.message)
        })
        .collect()
}

const HOME: &str = "shared/providers/tidepay/v1";

fn own(request: &str, payer: &str, action: &str) -> Vec<(String, String)> {
    let mut files = package(HOME, request, payer);
    files.push((
        "domains/billing/actions/charge.jadpo".to_string(),
        action.to_string(),
    ));
    files
}

#[test]
fn a_package_that_labels_every_field_it_sends_checks() {
    let found = problems(&own(CHARGE_REQUEST, PAYER, &charge("", "\"order-1\"")));
    assert_eq!(found, Vec::<String>::new());
}

/// A field with no label is refused where it is declared, however deep
/// the operation sends it; a field holding an object needs none, since
/// its own fields carry theirs.
#[test]
fn an_unlabelled_field_an_operation_sends_is_refused() {
    let request = CHARGE_REQUEST.replace(
        "    reference: Text {\n        personal: none\n    }\n",
        "    reference: Text\n",
    );
    let payer = PAYER.replace(
        "    country: Country {\n        personal: none\n    }\n",
        "    country: Country\n",
    );
    let found = problems(&own(&request, &payer, &charge("", "\"order-1\"")));
    assert_eq!(
        found,
        [
            format!(
                "{HOME}/types/charge_request.jadpo package.personal_unlabelled: `ChargeRequest.reference` has no personal-data label"
            ),
            format!(
                "{HOME}/types/payer.jadpo package.personal_unlabelled: `Payer.country` has no personal-data label"
            ),
        ]
    );
    let db = Database::default();
    let project = project_of(&db, &own(&request, &payer, &charge("", "\"order-1\"")));
    let problem = jadpo_check::check(&db, project)
        .into_iter()
        .find(|d| d.rule.id == "package.personal_unlabelled")
        .expect("the problem");
    assert!(
        problem
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("`reference` is sent by `charges.create` to https://api.tidepay.example"),
        "{:?}",
        problem.reason
    );
    assert!(!problem.rule.declinable);
}

/// `personal: none` labels only what a package sends, and a standard type
/// that is personal data whatever holds it can't be labelled `none`.
#[test]
fn none_is_only_for_a_field_a_package_sends_that_can_be_none() {
    let request = CHARGE_REQUEST.replace(
        "    receipt_email: Email\n",
        "    receipt_email: Email {\n        personal: none\n    }\n",
    );
    let found = problems(&own(&request, PAYER, &charge("", "\"order-1\"")));
    assert_eq!(
        found,
        [format!(
            "{HOME}/types/charge_request.jadpo type.setting_value: `ChargeRequest.receipt_email` can't be labelled `personal: none`"
        )]
    );
    let mut files = own(CHARGE_REQUEST, PAYER, &charge("", "\"order-1\""));
    files.push((
        "domains/billing/entities/invoice.jadpo".to_string(),
        "use billing/entities { User }\n\n/// A user's invoice.\nentity Invoice {\n    id: Uuid\n    user_id: User.id {\n        on_delete: OnDelete.cascade\n    }\n    total: Int {\n        personal: none\n    }\n\n    policy: {\n        read: [Access.public]\n    }\n}\n".to_string(),
    ));
    let found = problems(&files);
    assert_eq!(
        found,
        [
            "domains/billing/entities/invoice.jadpo type.setting_value: `personal: none` labels only a field a package sends"
        ]
    );
}

/// An installed package's fields are its publisher's: one published before
/// labels keeps working in the app.
#[test]
fn an_installed_packages_unlabelled_field_is_its_publishers() {
    let folder = "packages/tidepay/v1";
    let request = CHARGE_REQUEST.replace(
        "    reference: Text {\n        personal: none\n    }\n",
        "    reference: Text\n",
    );
    let files = package(folder, &request, PAYER);
    let held: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let prefix = format!("{folder}/");
    let bytes: Vec<(&str, &[u8])> = held
        .iter()
        .filter_map(|(path, text)| Some((path.strip_prefix(&prefix)?, text.as_bytes())))
        .collect();
    let lock = write_lock(&[Locked {
        package: "Tidepay.v1".to_string(),
        source: Source::Path {
            version: "1.0.0".to_string(),
            path: "../tidepay".to_string(),
            digest: package_digest(&bytes),
        },
    }]);
    let mut all: Vec<(String, String)> = files.clone();
    all.push(("jadpo.lock".to_string(), lock));
    all.push((
        "domains/billing/actions/charge.jadpo".to_string(),
        charge("", "\"order-1\"").replace("shared/providers/tidepay", "packages/tidepay"),
    ));
    let found = problems(&all);
    assert!(
        !found
            .iter()
            .any(|p| p.contains("package.personal_unlabelled")),
        "{found:#?}"
    );
}

/// An app's personal data given to a field labelled `none` is refused,
/// naming the field, the operation and its host; anything else is sent.
#[test]
fn personal_data_given_to_a_field_labelled_none_is_refused() {
    let found = problems(&own(
        CHARGE_REQUEST,
        PAYER,
        &charge("", "text.from(user.email)"),
    ));
    assert_eq!(
        found,
        [
            "domains/billing/actions/charge.jadpo data.personal_into_unmarked: `User.email` is sent into `ChargeRequest.reference`, which `Tidepay` labels `personal: none`"
        ]
    );
    let db = Database::default();
    let project = project_of(
        &db,
        &own(CHARGE_REQUEST, PAYER, &charge("", "text.from(user.email)")),
    );
    let problem = jadpo_check::check(&db, project)
        .into_iter()
        .find(|d| d.rule.id == "data.personal_into_unmarked")
        .expect("the problem");
    let reason = problem.reason.clone().unwrap_or_default();
    assert!(
        reason.contains(
            "`Tidepay`'s `charges.create` sends `reference` to https://api.tidepay.example"
        ),
        "{reason}"
    );
    assert!(reason.contains("`PersonalData.contact`"), "{reason}");
    // A marked field built into text is still that field.
    let found = problems(&own(
        CHARGE_REQUEST,
        PAYER,
        &charge("", "text.trim(user.name)"),
    ));
    assert_eq!(
        found,
        [
            "domains/billing/actions/charge.jadpo data.personal_into_unmarked: `User.name` is sent into `ChargeRequest.reference`, which `Tidepay` labels `personal: none`"
        ]
    );
    // What only decided the value isn't sent in it.
    let decided = charge("", "reference").replace(
        "    return pay",
        "    var mut reference: Text = \"named\"\n    if (user.name == \"\") {\n        reference = \"anonymous\"\n    }\n    return pay",
    );
    let found = problems(&own(CHARGE_REQUEST, PAYER, &decided));
    assert_eq!(found, Vec::<String>::new());
}

/// A decline with a reason answers it: the app may know the provider better
/// than its package says.
#[test]
fn a_decline_with_a_reason_answers_it_and_the_report_lists_it() {
    let files = own(
        CHARGE_REQUEST,
        PAYER,
        &charge(
            "decline data.personal_into_unmarked: \"Tidepay's contract treats references as personal data\"\n",
            "text.from(user.email)",
        ),
    );
    let found = problems(&files);
    assert_eq!(found, Vec::<String>::new());
    let db = Database::default();
    let project = project_of(&db, &files);
    let report = jadpo_check::personal_data::report(&db, project);
    assert!(
        report.markdown.contains(
            "## Sent into fields labelled not personal\n\nEach action or function that sends personal data into a field its package labels `personal: none`, and why.\n\n| Where | Reason |\n|---|---|\n| `charge` in `domains/billing/actions/charge.jadpo` | Tidepay's contract treats references as personal data |\n"
        ),
        "{}",
        report.markdown
    );
}

/// A parameter given to a field labelled `none` is checked where its
/// action is called, against what the caller passes.
#[test]
fn a_parameter_given_to_none_is_checked_where_it_is_passed() {
    let charge_with = "use app { pay }\nuse shared/providers/tidepay\n\n/// Charges with `reference` as the charge's reference.\naction charge_with(reference: Tidepay.ChargeRequest.reference) -> Tidepay.Charge {\n    return pay.charges.create(Tidepay.ChargeRequest {\n        amount: money.from_minor(1000, Currency.gbp)\n        memo: \"plan\"\n        reference: reference\n        receipt_email: Email(\"billing@example.com\")\n        payer: Tidepay.Payer {\n            name: \"Acme Ltd\"\n            country: Country.gb\n        }\n    })\n}\n";
    let action = |reference: &str| {
        format!(
            "use billing/actions {{ charge_with }}\nuse billing/entities {{ User, UserNotFound }}\nuse shared/providers/tidepay\n\n/// Charges a user.\naction charge(user_id: User.id) fails UserNotFound -> Tidepay.Charge {{\n    var user: User = attempt User.get(user_id)\n    return charge_with({reference})\n}}\n"
        )
    };
    let with = |reference: &str| {
        let mut files = package(HOME, CHARGE_REQUEST, PAYER);
        files.push((
            "domains/billing/actions/charge_with.jadpo".to_string(),
            charge_with.to_string(),
        ));
        files.push((
            "domains/billing/actions/charge.jadpo".to_string(),
            action(reference),
        ));
        files
    };
    let found = problems(&with(
        "Tidepay.ChargeRequest.reference(text.from(user.email))",
    ));
    assert_eq!(
        found,
        [
            "domains/billing/actions/charge.jadpo data.personal_into_unmarked: `User.email` is sent into `ChargeRequest.reference`, which `Tidepay` labels `personal: none`"
        ]
    );
    assert_eq!(
        problems(&with("Tidepay.ChargeRequest.reference(\"order-1\")")),
        Vec::<String>::new()
    );
}

/// A package's action giving its parameter to a field labelled `none` is
/// checked where the app calls it, against what the app passes.
#[test]
fn a_package_action_passing_on_its_parameter_is_checked_where_it_is_called() {
    let charge_by = "/// Charges with `reference` as the charge's reference.\npublic action charge_by(reference: ChargeRequest.reference) -> Charge {\n    return charges.create(ChargeRequest {\n        amount: money.from_minor(1000, Currency.gbp)\n        memo: \"plan\"\n        reference: reference\n        receipt_email: Email(\"billing@example.com\")\n        payer: Payer {\n            name: \"Acme Ltd\"\n            country: Country.gb\n        }\n    })\n}\n";
    let action = |reference: &str| {
        format!(
            "use app {{ pay }}\nuse billing/entities {{ User, UserNotFound }}\nuse shared/providers/tidepay\n\n/// Charges a user.\naction charge(user_id: User.id) fails UserNotFound -> Tidepay.Charge {{\n    var user: User = attempt User.get(user_id)\n    return pay.charge_by({reference})\n}}\n"
        )
    };
    let with = |reference: &str| {
        let mut files = package(HOME, CHARGE_REQUEST, PAYER);
        files.push((
            format!("{HOME}/actions/charge_by.jadpo"),
            charge_by.to_string(),
        ));
        files.push((
            "domains/billing/actions/charge.jadpo".to_string(),
            action(reference),
        ));
        files
    };
    let found = problems(&with(
        "Tidepay.ChargeRequest.reference(text.from(user.email))",
    ));
    assert_eq!(
        found,
        [
            "domains/billing/actions/charge.jadpo data.personal_into_unmarked: `User.email` is sent into `ChargeRequest.reference`, which `Tidepay` labels `personal: none`"
        ]
    );
    assert_eq!(
        problems(&with("Tidepay.ChargeRequest.reference(\"order-1\")")),
        Vec::<String>::new()
    );
}
