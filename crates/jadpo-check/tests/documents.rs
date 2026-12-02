//! Area 16, "Documents" (chunk C6), in the checker: a document is a `type
//! X = Document { ... }` in its domain's `documents/` folder, its `.html`
//! template beside it under the email template rules, wrapped in
//! `shared/documents/layout.html` or the layout `documents: { layout: }`
//! names, and rendered by `documents.html(document, locale:)`.
//! `documents.pdf` and `documents: { connection: }` come with chunk C6b.

use jadpo_db::Layout;

use crate::support;

const APP: (&str, &str) = (
    "app.jadpo",
    "application {\n    display_name: \"Acme\"\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n",
);

const TRANSLATIONS: (&str, &str) = (
    "domains/billing/translations/en_gb.jadpo",
    "translations {\n    invoice_heading: \"Invoice {number}\"\n}\n",
);

const HEADING: (&str, &str) = (
    "domains/billing/translations/invoice_heading.jadpo",
    "/// An invoice's heading.\ntype InvoiceHeading = Message {\n    number: Text\n}\n",
);

const DOCUMENT: (&str, &str) = (
    "domains/billing/documents/invoice_document.jadpo",
    "/// An invoice as the customer receives it.\ntype InvoiceDocument = Document {\n    number: Text\n    customer_name: Text\n    total: PresentationText\n}\n",
);

const TEMPLATE: &str = "<h1 dir=\"{{ locale.direction }}\">{{ translations.billing.invoice_heading(number: number) }}</h1>
<p>{{ customer_name }}, {{ app.display_name }}</p>
<p>{{ total }}</p>
";

/// Where a test renders the invoice.
const RENDERS: &str = "domains/billing/documents/invoice_document.test.jadpo";

/// A test of the invoice that renders it with `call`, `invoice` being an
/// invoice to render.
fn rendering(call: &str) -> String {
    format!(
        "test \"an invoice is rendered\" {{\n    var invoice: InvoiceDocument = InvoiceDocument {{\n        number: \"INV-1\"\n        customer_name: \"Ada\"\n        total: \"£12.50\"\n    }}\n    var html: Text = {call}\n    assert html != \"\"\n}}\n"
    )
}

fn render() -> &'static str {
    static RENDER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    RENDER.get_or_init(|| rendering("documents.html(invoice, locale: Locale.en_gb)"))
}

/// The invoice project with its template `template` and `more`.
fn files<'a>(template: &'a str, more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut files = vec![
        APP,
        TRANSLATIONS,
        HEADING,
        DOCUMENT,
        ("domains/billing/documents/invoice_document.html", template),
        (RENDERS, render()),
    ];
    files.extend_from_slice(more);
    files
}

fn problems(template: &str, more: &[(&str, &str)]) -> Vec<String> {
    support::problems(Layout::Project, &files(template, more))
}

#[test]
fn an_invoice_document_is_rendered_from_its_template() {
    let found = problems(TEMPLATE, &[]);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_shared_layout_wraps_it_with_its_content_and_locale() {
    let found = problems(
        TEMPLATE,
        &[(
            "shared/documents/layout.html",
            "<!doctype html>\n<html dir=\"{{ locale.direction }}\">\n<body>{{ content }}</body>\n</html>\n",
        )],
    );
    assert!(found.is_empty(), "{found:#?}");
    // A document has no subject, so its layout has none to read.
    let found = problems(
        TEMPLATE,
        &[(
            "shared/documents/layout.html",
            "<title>{{ subject }}</title>{{ content }}\n",
        )],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("shared/documents/layout.html ") && found[0].contains("`subject`"),
        "{found:#?}"
    );
}

#[test]
fn a_document_with_no_template_is_refused() {
    let mut files = files(TEMPLATE, &[]);
    files.retain(|(path, _)| !path.ends_with(".html"));
    let found = support::problems(Layout::Project, &files);
    assert_eq!(
        found,
        vec![
            "domains/billing/documents/invoice_document.jadpo email.template_missing: `InvoiceDocument` has no template"
        ]
    );
}

#[test]
fn a_template_beside_no_document_is_refused() {
    let found = problems(
        TEMPLATE,
        &[(
            "domains/billing/documents/receipt_document.html",
            "<p>Paid.</p>\n",
        )],
    );
    assert_eq!(
        found,
        vec![
            "domains/billing/documents/receipt_document.html email.template_missing: `receipt_document.html` belongs to no document"
        ]
    );
    let found = problems(
        TEMPLATE,
        &[("shared/documents/letterhead.html", "{{ content }}\n")],
    );
    assert_eq!(
        found,
        vec![
            "shared/documents/letterhead.html email.template_missing: `letterhead.html` isn't the document layout"
        ]
    );
}

#[test]
fn a_document_template_is_as_strict_as_an_emails() {
    let found = problems(
        "{{ number }}{{ customer_name }}{{ total }}{{ text.length(number) }}\n",
        &[],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with(
            "domains/billing/documents/invoice_document.html email.template_not_allowed:"
        ),
        "{found:#?}"
    );
    let found = problems(
        "{{ number }}{{ customer_name }}{{ total }}{{ totl }}\n",
        &[],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`totl`"), "{found:#?}");
}

#[test]
fn a_field_no_template_reads_is_reported() {
    let found = problems("{{ number }}{{ customer_name }}\n", &[]);
    assert_eq!(
        found,
        vec![
            "domains/billing/documents/invoice_document.jadpo email.field_unused: `InvoiceDocument.total` is written nowhere"
        ]
    );
}

#[test]
fn a_document_lives_in_its_domains_documents_folder() {
    let mut files = files(TEMPLATE, &[]);
    files.retain(|(path, _)| !path.starts_with("domains/billing/documents/"));
    files.push(("domains/billing/types/invoice_document.jadpo", DOCUMENT.1));
    let found = support::rules(Layout::Project, &files);
    assert!(
        found.iter().any(|rule| rule == "layout.wrong_folder"),
        "{found:#?}"
    );
}

#[test]
fn documents_html_takes_a_document_and_a_locale() {
    let check = |call: &str| {
        let text = rendering(call);
        let mut files = files(TEMPLATE, &[]);
        files.retain(|(at, _)| *at != RENDERS);
        files.push((RENDERS, &text));
        support::problems(Layout::Project, &files)
    };
    let found = check("documents.html(invoice, locale: Locale.en_gb)");
    assert!(found.is_empty(), "{found:#?}");
    let found = check("documents.html(invoice.number, locale: Locale.en_gb)");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].contains("type.mismatch") && found[0].contains("document"),
        "{found:#?}"
    );
    let found = check("documents.html(invoice)");
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("`locale:`"), "{found:#?}");
    // A template never renders another document: it reads, translates
    // and formats.
    let found = problems(
        "{{ number }}{{ customer_name }}{{ total }}{{ documents.html(number, locale: locale) }}\n",
        &[],
    );
    assert!(
        found
            .iter()
            .any(|problem| problem.starts_with("domains/billing/documents/invoice_document.html ")),
        "{found:#?}"
    );
}

#[test]
fn documents_as_pdfs_are_not_built_yet() {
    let text = rendering("documents.pdf(invoice, locale: Locale.en_gb)");
    let mut files = files(TEMPLATE, &[]);
    files.retain(|(path, _)| *path != RENDERS);
    files.push((RENDERS, &text));
    let found = support::problems(Layout::Project, &files);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("toolchain.not_built_yet")
                && problem.contains("documents.pdf")),
        "{found:#?}"
    );
}

#[test]
fn the_documents_section_names_the_layout() {
    let app = |documents: &str| {
        format!(
            "application {{\n    display_name: \"Acme\"\n    documents: {{\n{documents}\n    }}\n}}\n\nlocales {{\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}}\n"
        )
    };
    let check = |documents: &str, more: &[(&str, &str)]| {
        let text = app(documents);
        let mut files = files(TEMPLATE, more);
        files.retain(|(path, _)| *path != "app.jadpo");
        files.push(("app.jadpo", &text));
        support::problems(Layout::Project, &files)
    };
    let letterhead = (
        "shared/documents/letterhead.html",
        "<main>{{ content }}</main>\n",
    );
    let found = check(
        "        layout: \"shared/documents/letterhead.html\"",
        &[letterhead],
    );
    assert!(found.is_empty(), "{found:#?}");
    // A layout that isn't there, or isn't in `shared/documents/`.
    let found = check("        layout: \"shared/documents/letterhead.html\"", &[]);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("app.jadpo documents.settings_invalid:"),
        "{found:#?}"
    );
    let found = check(
        "        layout: \"domains/billing/documents/invoice_document.html\"",
        &[],
    );
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("app.jadpo documents.settings_invalid:"),
        "{found:#?}"
    );
    // Something `documents:` doesn't hold.
    let found = check("        paper: \"a4\"", &[]);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        found[0].starts_with("app.jadpo documents.settings_invalid:"),
        "{found:#?}"
    );
    // The connection that makes PDFs comes with chunk C6b.
    let found = check("        connection: pdfs", &[]);
    assert!(
        found
            .iter()
            .any(|problem| problem.starts_with("app.jadpo toolchain.not_built_yet:")),
        "{found:#?}"
    );
}

#[test]
fn a_document_includes_an_email_partial_as_an_emails_template_does() {
    let found = problems(
        "{{ include signature(name: customer_name) }}{{ number }}{{ total }}\n",
        &[
            (
                "shared/emails/signature.jadpo",
                "/// How every letter signs off.\ntype Signature = EmailPartial {\n    name: Text\n}\n",
            ),
            (
                "shared/emails/signature.html",
                "<p>Thanks, {{ name }}.</p>\n",
            ),
            ("shared/emails/signature.txt", "Thanks, {{ name }}.\n"),
        ],
    );
    assert!(found.is_empty(), "{found:#?}");
}
