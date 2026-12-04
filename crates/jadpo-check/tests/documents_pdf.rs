//! Area 16, "Documents", and area 11, "How a package provides a
//! capability" (chunk C6b), in the checker: `documents.pdf(document,
//! locale:)` gives the PDF's `Bytes` through the connection `documents: {
//! connection: }` names, a package that maps the `documents` capability
//! in `provides/documents.jadpo`; it can end in `timed_out`, and a route
//! that reaches it is refused, naming the subscriber shape.

use jadpo_db::Layout;

use crate::support;

const HOME: &str = "shared/providers/acme_pdf/v1";

/// The Acme PDF package the CLI's tests hold, as the app's own
/// integration, by its path in the package.
const PACKAGE: [(&str, &str); 6] = [
    (
        "package.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/package.jadpo"),
    ),
    (
        "provider.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/provider.jadpo"),
    ),
    (
        "resources/pdfs.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/resources/pdfs.jadpo"),
    ),
    (
        "types/render_request.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/types/render_request.jadpo"),
    ),
    (
        "types/rendered_pdf.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/types/rendered_pdf.jadpo"),
    ),
    (
        "provides/documents.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/acme_pdf/provides/documents.jadpo"),
    ),
];

const CONNECTION: &str = "        pdfs: {\n            package: AcmePdf.v1\n            credential: config.pdf_key\n            host: config.pdf_host\n            paper: \"a4\"\n        }\n";

const CONFIG: &str = "config {\n    pdf_host: Url {\n        default: \"https://pdf.invalid\"\n    }\n    pdf_key: Text {\n        secret: true\n    }\n}\n";

const DOCUMENT: &str = "use billing/types { InvoiceText }\n\n/// An invoice as the customer receives it.\ntype InvoiceDocument = Document {\n    number: InvoiceText\n    customer_name: InvoiceText\n}\n";

const TEXT: &str = "/// A line of an invoice.\ntype InvoiceText = Text {\n    min_length: 1\n    max_length: 200\n}\n";

const PDF: &str = "/// An invoice's PDF.\ntype InvoicePdf = Output {\n    pdf: Bytes\n}\n";

const TEMPLATE: &str = "<h1>Invoice {{ number }}</h1>\n<p>{{ customer_name }}</p>\n";

const FAILURE: &str = "/// The PDF service didn't render an invoice in time.\ntype InvoiceNotRendered = Failure {\n    kind: FailureKind.unavailable\n    message: \"The invoice couldn't be rendered yet.\"\n}\n";

/// An action rendering an invoice with `attempt documents.pdf(...)` and
/// `mapped`, the block after it.
fn rendering(mapped: &str) -> String {
    format!(
        "use billing/documents {{ InvoiceDocument }}\nuse billing/failures {{ InvoiceNotRendered }}\nuse billing/types {{ InvoicePdf, InvoiceText }}\n\n/// Renders an invoice to a PDF.\naction render_invoice(number: InvoiceText, customer_name: InvoiceText) fails InvoiceNotRendered -> InvoicePdf {{\n    var pdf: Bytes = attempt documents.pdf(\n        InvoiceDocument {{\n            number: number\n            customer_name: customer_name\n        }},\n        locale: Locale.en_gb\n    ){mapped}\n    return InvoicePdf {{\n        pdf: pdf\n    }}\n}}\n"
    )
}

/// The invoice project, its `documents:` holding `documents`, its package
/// `package` (each file by its path in the package), its rendering action
/// `action`, and `more`.
fn files(
    documents: &str,
    package: &[(String, String)],
    action: &str,
    more: &[(&str, &str)],
) -> Vec<(String, String)> {
    let app = format!(
        "application {{\n    display_name: \"Acme\"\n    connections: {{\n{CONNECTION}    }}\n{documents}}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    );
    let mut out: Vec<(String, String)> = vec![
        ("app.jadpo".into(), app),
        ("config.jadpo".into(), CONFIG.into()),
        (
            "domains/billing/documents/invoice_document.jadpo".into(),
            DOCUMENT.into(),
        ),
        (
            "domains/billing/documents/invoice_document.html".into(),
            TEMPLATE.into(),
        ),
        (
            "domains/billing/failures/invoice_not_rendered.jadpo".into(),
            FAILURE.into(),
        ),
        (
            "domains/billing/types/invoice_text.jadpo".into(),
            TEXT.into(),
        ),
        ("domains/billing/types/invoice_pdf.jadpo".into(), PDF.into()),
        (
            "domains/billing/actions/render_invoice.jadpo".into(),
            action.into(),
        ),
    ];
    out.extend(
        package
            .iter()
            .map(|(path, text)| (format!("{HOME}/{path}"), text.clone())),
    );
    for (path, text) in more {
        out.retain(|(at, _)| at != path);
        out.push((path.to_string(), text.to_string()));
    }
    out
}

fn the_package() -> Vec<(String, String)> {
    PACKAGE
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

/// The package with `path`'s text replaced by `text`.
fn changed(path: &str, text: &str) -> Vec<(String, String)> {
    let mut package = the_package();
    for (at, written) in &mut package {
        if at == path {
            *written = text.to_string();
        }
    }
    package
}

const NAMED: &str = "    documents: {\n        connection: pdfs\n    }\n";

fn problems(files: &[(String, String)]) -> Vec<String> {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    support::problems(Layout::Project, &borrowed)
}

const TIMED_OUT: &str = " {\n        timed_out: InvoiceNotRendered\n    }";

#[test]
fn a_pdf_is_rendered_through_the_connection_documents_names() {
    let found = problems(&files(NAMED, &the_package(), &rendering(TIMED_OUT), &[]));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_render_maps_timed_out_to_an_unavailable_failure() {
    // Nothing maps `timed_out`.
    let found = problems(&files(NAMED, &the_package(), &rendering(""), &[]));
    assert!(
        found.iter().any(|problem| problem.contains("timed_out")),
        "{found:#?}"
    );
    // A failure that isn't `unavailable` doesn't say what happened.
    let found = problems(&files(
        NAMED,
        &the_package(),
        &rendering(TIMED_OUT),
        &[(
            "domains/billing/failures/invoice_not_rendered.jadpo",
            "/// The invoice wasn't rendered.\ntype InvoiceNotRendered = Failure {\n    kind: FailureKind.invalid_value\n    message: \"The invoice couldn't be rendered.\"\n}\n",
        )],
    ));
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("failure.mapping_kind")),
        "{found:#?}"
    );
}

#[test]
fn a_render_needs_a_connection_that_provides_documents() {
    // No `documents: { connection: }`.
    let found = problems(&files("", &the_package(), &rendering(TIMED_OUT), &[]));
    assert!(
        found.iter().any(|problem| problem.starts_with(
            "domains/billing/actions/render_invoice.jadpo documents.settings_invalid:"
        ) && problem.contains("documents: { connection: }")),
        "{found:#?}"
    );
    // A connection that isn't there.
    let found = problems(&files(
        "    documents: {\n        connection: pdf\n    }\n",
        &the_package(),
        &rendering(TIMED_OUT),
        &[],
    ));
    assert!(
        found.iter().any(|problem| problem
            .starts_with("app.jadpo documents.settings_invalid: `connection:` names `pdf`")),
        "{found:#?}"
    );
    // A package that doesn't provide `documents`.
    let mut package = the_package();
    package.retain(|(path, _)| path != "provides/documents.jadpo");
    let found = problems(&files(NAMED, &package, &rendering(TIMED_OUT), &[]));
    assert!(
        found.iter().any(|problem| problem.starts_with(
            "app.jadpo documents.settings_invalid: `pdfs`'s package doesn't provide `documents`"
        )),
        "{found:#?}"
    );
}

#[test]
fn the_mapping_is_checked_against_the_packages_operation() {
    let mapping = |pdf: &str| {
        let text = format!("/// Prints each document.\nprovide documents {{\n{pdf}}}\n");
        problems(&files(
            NAMED,
            &changed("provides/documents.jadpo", &text),
            &rendering(TIMED_OUT),
            &[],
        ))
    };
    // The HTML sent nowhere.
    let found = mapping(
        "    pdf: {\n        call: pdfs.render\n        input: {\n            html: \"<p>hi</p>\"\n            paper: settings.paper\n        }\n        pdf: response.pdf\n    }\n",
    );
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `pdf:` doesn't give `document.html`")),
        "{found:#?}"
    );
    // The PDF read from something that isn't `Bytes`.
    let found = mapping(
        "    pdf: {\n        call: pdfs.render\n        input: {\n            html: document.html\n            paper: settings.paper\n        }\n        pdf: response\n    }\n",
    );
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("package.provider_invalid")),
        "{found:#?}"
    );
    // An operation that isn't the package's.
    let found = mapping(
        "    pdf: {\n        call: pdfs.print\n        input: {\n            html: document.html\n        }\n        pdf: response.pdf\n    }\n",
    );
    assert!(
        found.iter().any(|problem| problem.contains(
            "package.provider_invalid: `pdfs.print` isn't one of the package's operations"
        )),
        "{found:#?}"
    );
    // A key `pdf:` doesn't take, and an operation `documents` hasn't.
    let found = mapping(
        "    pdf: {\n        call: pdfs.render\n        input: {\n            html: document.html\n            paper: settings.paper\n        }\n        pdf: response.pdf\n        pages: 1\n    }\n    html: {\n    }\n",
    );
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("`pdf:` has no key `pages:`")),
        "{found:#?}"
    );
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("`provide documents` has no operation `html:`")),
        "{found:#?}"
    );
    // An operation that changes something at the provider.
    let package = changed(
        "resources/pdfs.jadpo",
        &PACKAGE[2].1.replace("changes: false", "changes: true"),
    );
    let found = problems(&files(NAMED, &package, &rendering(TIMED_OUT), &[]));
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `pdfs.render` changes something at the provider")),
        "{found:#?}"
    );
}

#[test]
fn a_render_a_route_reaches_is_refused_naming_the_subscriber_shape() {
    let found = problems(&files(
        NAMED,
        &the_package(),
        &rendering(TIMED_OUT),
        &[
            (
                "policy.jadpo",
                "use billing\n\npolicy {\n    actions: {\n        billing.render_invoice: [Access.public]\n    }\n}\n",
            ),
            (
                "domains/billing/types/render_asked.jadpo",
                "use billing/types { InvoiceText }\n\n/// Which invoice to render.\ntype RenderAsked = Input {\n    number: InvoiceText\n    customer_name: InvoiceText\n}\n",
            ),
            (
                "domains/billing/routes/invoices.jadpo",
                "use billing/types { InvoicePdf, RenderAsked }\nuse billing/actions { render_invoice }\n\n/// Where invoices are rendered.\nroutes Invoices {\n    prefix: /invoices\n\n    /// Renders an invoice while the client waits.\n    POST /render {\n        authentication: RouteAuthentication.none\n        input: RenderAsked\n        output: InvoicePdf\n        status: SuccessStatus.ok\n        run: render_invoice(input.number, input.customer_name)\n    }\n}\n",
            ),
        ],
    ));
    let refused: Vec<&String> = found
        .iter()
        .filter(|problem| problem.contains("documents.pdf_in_route"))
        .collect();
    assert_eq!(refused.len(), 1, "{found:#?}");
    assert!(
        refused[0].starts_with("domains/billing/actions/render_invoice.jadpo documents.pdf_in_route: `documents.pdf` is reached from route"),
        "{found:#?}"
    );
}

#[test]
fn a_function_never_renders_a_pdf() {
    let found = problems(&files(
        NAMED,
        &the_package(),
        &rendering(TIMED_OUT),
        &[(
            "domains/billing/libraries/invoice_files.jadpo",
            "use billing/documents { InvoiceDocument }\nuse billing/types { InvoicePdf, InvoiceText }\n\n/// Helpers for invoices.\nlibrary invoice_files {\n    /// An invoice's PDF.\n    function invoice_pdf(number: InvoiceText) -> InvoicePdf {\n        return InvoicePdf {\n            pdf: documents.pdf(\n                InvoiceDocument {\n                    number: number\n                    customer_name: \"Ada\"\n                },\n                locale: Locale.en_gb\n            )\n        }\n    }\n}\n",
        )],
    ));
    assert!(
        found
            .iter()
            .any(|problem| problem
                .starts_with("domains/billing/libraries/invoice_files.jadpo effect.")),
        "{found:#?}"
    );
}

#[test]
fn a_test_reads_the_html_and_renders_through_an_action() {
    let found = problems(&files(
        NAMED,
        &the_package(),
        &rendering(TIMED_OUT),
        &[(
            "domains/billing/actions/render_invoice.test.jadpo",
            "use billing/documents { InvoiceDocument }\n\ntest \"an invoice is rendered\" {\n    var pdf: Bytes = documents.pdf(\n        InvoiceDocument {\n            number: \"INV-1\"\n            customer_name: \"Ada\"\n        },\n        locale: Locale.en_gb\n    )\n    assert pdf != encoding.to_utf8(\"\")\n}\n",
        )],
    ));
    assert!(
        found.iter().any(|problem| problem.starts_with(
            "domains/billing/actions/render_invoice.test.jadpo semantic.not_callable: A test can't call `documents.pdf`"
        )),
        "{found:#?}"
    );
}

// --- an answer read whole (chunk C6c) ------------------------------------------

const GOTENBERG: &str = "shared/providers/gotenberg/v9";

/// Gotenberg's package the CLI's tests hold, by its path in the package.
const GOTENBERG_PACKAGE: [(&str, &str); 5] = [
    (
        "package.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/gotenberg/package.jadpo"),
    ),
    (
        "provider.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/gotenberg/provider.jadpo"),
    ),
    (
        "resources/chromium.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/gotenberg/resources/chromium.jadpo"),
    ),
    (
        "types/convert_html.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/gotenberg/types/convert_html.jadpo"),
    ),
    (
        "provides/documents.jadpo",
        include_str!("../../jadpo-cli/tests/fixtures/packages/gotenberg/provides/documents.jadpo"),
    ),
];

const GOTENBERG_CONNECTION: &str = "        pdfs: {\n            package: Gotenberg.v9\n            paper: \"A4\"\n            timeout: 30s\n        }\n";

/// The invoice project rendering through Gotenberg, its package's file
/// `path` replaced by `text` when given.
fn gotenberg(path: Option<(&str, &str)>) -> Vec<(String, String)> {
    let app = format!(
        "application {{\n    display_name: \"Acme\"\n    connections: {{\n{GOTENBERG_CONNECTION}    }}\n{NAMED}}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
    );
    let mut out: Vec<(String, String)> = files(NAMED, &[], &rendering(TIMED_OUT), &[])
        .into_iter()
        .filter(|(at, _)| at != "app.jadpo" && at != "config.jadpo")
        .collect();
    out.push(("app.jadpo".into(), app));
    for (at, text) in GOTENBERG_PACKAGE {
        let text = match path {
            Some((changed, written)) if changed == at => written.to_string(),
            _ => text.to_string(),
        };
        out.push((format!("{GOTENBERG}/{at}"), text));
    }
    out
}

#[test]
fn a_pdf_answered_whole_is_read_from_the_response_itself() {
    let found = problems(&gotenberg(None));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_html_sent_as_a_file_is_a_bytes_field() {
    // `document.html` given to a field that is neither `Text` nor `Bytes`.
    let types = GOTENBERG_PACKAGE[3]
        .1
        .replace("index_html: Bytes {", "index_html: Int {");
    let found = problems(&gotenberg(Some(("types/convert_html.jadpo", &types))));
    assert!(
        found.iter().any(|problem| problem.contains(
            "package.provider_invalid: `document.html` doesn't fit a field of type `Int`"
        )),
        "{found:#?}"
    );
}

#[test]
fn only_an_answer_read_whole_is_the_pdf_itself() {
    // `pdf: response` where the answer is JSON holding the PDF.
    let mapping = PACKAGE[5].1.replace("pdf: response.pdf", "pdf: response");
    let found = problems(&files(
        NAMED,
        &changed("provides/documents.jadpo", &mapping),
        &rendering(TIMED_OUT),
        &[],
    ));
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("package.provider_invalid: `response` isn't `Bytes`")),
        "{found:#?}"
    );
    // A field of an answer read whole.
    let mapping = GOTENBERG_PACKAGE[4]
        .1
        .replace("pdf: response\n", "pdf: response.pdf\n");
    let found = problems(&gotenberg(Some(("provides/documents.jadpo", &mapping))));
    assert!(
        found.iter().any(|problem| problem
            .contains("package.provider_invalid: `response.pdf` has no field `pdf`")),
        "{found:#?}"
    );
}

#[test]
fn an_answer_read_whole_is_not_looked_into() {
    for (key, line) in [
        ("output_at", "        output_at: \"data\"\n"),
        (
            "failed_when",
            "        failed_when: {\n            path: \"ok\"\n            equals: false\n        }\n",
        ),
    ] {
        let resource = GOTENBERG_PACKAGE[2].1.replace(
            "        changes: false\n",
            &format!("{line}        changes: false\n"),
        );
        let found = problems(&gotenberg(Some(("resources/chromium.jadpo", &resource))));
        assert!(
            found.iter().any(|problem| problem.contains(&format!(
                "package.operation_invalid: `chromium.convert_html` reads its whole answer as `Bytes`, so it can't give `{key}:`"
            ))),
            "{key}: {found:#?}"
        );
    }
    // An answer read whole is always there.
    let resource = GOTENBERG_PACKAGE[2]
        .1
        .replace("output: Bytes\n", "output: Bytes?\n");
    let found = problems(&gotenberg(Some(("resources/chromium.jadpo", &resource))));
    assert!(
        found.iter().any(|problem| problem.contains(
            "package.operation_invalid: `chromium.convert_html`'s `output:` is `Bytes` that may be `none`"
        )),
        "{found:#?}"
    );
}
