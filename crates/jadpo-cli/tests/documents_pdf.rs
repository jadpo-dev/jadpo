//! Documents as PDFs (area 16, "Documents"; area 13, "Documents"; chunk
//! C6b): an invoice issued, rendered to a PDF by a subscriber through the
//! connection `documents:` names, a hosted API's package (the Acme PDF
//! test package), and kept with `put`.
//!
//! In `jadpo test` the capability's fake answers the render with its
//! placeholder PDF, which the store keeps as a PDF, so nothing leaves the
//! machine; the HTML is what `documents.html` gives, which the test reads
//! itself. The project runs compiled too, with the interpreter's records,
//! in the gate's compiled step (`compiled.rs`, "documents as PDFs").
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! run. Nothing reaches a network.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

const HOME: &str = "shared/providers/acme_pdf/v1";

/// The Acme PDF package as this repository holds it, each file under
/// `under`.
pub(crate) fn package(under: &str) -> Vec<(String, String)> {
    fn walk(from: &Path, under: &str, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = fs::read_dir(from)
            .expect("a folder")
            .map(|entry| entry.expect("an entry"))
            .collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let at = format!("{under}/{name}");
            if path.is_dir() {
                walk(&path, &at, out);
            } else {
                out.push((at, fs::read_to_string(&path).expect("text")));
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packages/acme_pdf"),
        under,
        &mut files,
    );
    files
}

/// The invoice project: issuing an invoice emits `InvoiceIssued`, whose
/// subscriber renders it to a PDF and keeps it on the invoice.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = [
        (
            "app.jadpo",
            r#"application {
    display_name: "Acme"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        invoices: {
            driver: Driver.disk
            path: "/var/lib/acme/invoices"
        }
        pdfs: {
            package: AcmePdf.v1
            credential: config.pdf_key
            host: config.pdf_host
            paper: "a4"
        }
    }
    documents: {
        connection: pdfs
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"#,
        ),
        (
            "config.jadpo",
            r#"config {
    database_url: PostgresUrl
    pdf_host: Url {
        default: "https://pdf.invalid"
    }
    pdf_key: Text {
        secret: true
    }
}
"#,
        ),
        (
            "domains/billing/documents/invoice_document.jadpo",
            r#"use billing/types { InvoiceText }

/// An invoice as the customer receives it.
type InvoiceDocument = Document {
    number: InvoiceText
    customer_name: InvoiceText
    total: InvoiceText
}
"#,
        ),
        (
            "domains/billing/documents/invoice_document.html",
            r#"<h1>Invoice {{ number }}</h1>
<p>{{ customer_name }}</p>
<p>{{ total }}</p>
"#,
        ),
        (
            "domains/billing/types/invoice_text.jadpo",
            r#"/// A line of an invoice.
type InvoiceText = Text {
    min_length: 1
    max_length: 200
}
"#,
        ),
        (
            "domains/billing/entities/invoice.jadpo",
            r#"use billing/types { InvoiceText }

/// An invoice issued to a customer, and its PDF once rendered.
entity Invoice {
    id: Uuid
    number: InvoiceText
    customer_name: InvoiceText
    total: InvoiceText
    pdf: File? {
        store: invoices
        max_size: 5mb
        types: [FileType.pdf]
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
"#,
        ),
        (
            "domains/billing/events/invoice_issued.jadpo",
            r#"use billing/entities { Invoice }

/// An invoice was issued.
type InvoiceIssued = Event {
    invoice_id: Invoice.id
}
"#,
        ),
        (
            "domains/billing/failures/invoice_not_rendered.jadpo",
            r#"/// The PDF service didn't render an invoice in time.
type InvoiceNotRendered = Failure {
    kind: FailureKind.unavailable
    message: "The invoice couldn't be rendered yet."
}
"#,
        ),
        (
            "domains/billing/failures/invoice_not_kept.jadpo",
            r#"/// The invoices store had no room for an invoice's PDF.
type InvoiceNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the invoice."
}
"#,
        ),
        (
            "domains/billing/actions/issue_invoice.jadpo",
            r#"use billing/entities { Invoice }
use billing/types { InvoiceText }
use billing/events { InvoiceIssued }

/// Issues an invoice; its PDF follows in a subscriber.
action issue_invoice(
    number: InvoiceText,
    customer_name: InvoiceText,
    total: InvoiceText
) -> Invoice {
    var invoice: Invoice = Invoice.create {
        set: {
            number: number
            customer_name: customer_name
            total: total
            pdf: none
        }
    }
    emit InvoiceIssued {
        invoice_id: invoice.id
    }
    return invoice
}
"#,
        ),
        (
            "domains/billing/actions/render_invoice.jadpo",
            r#"use app { invoices }
use billing/entities { Invoice, InvoiceNotFound }
use billing/failures { InvoiceNotKept, InvoiceNotRendered }
use billing/documents { InvoiceDocument }

/// Renders an invoice to a PDF and keeps it on the invoice.
action render_invoice(
    invoice_id: Invoice.id
) fails InvoiceNotFound, InvoiceNotRendered, InvoiceNotKept -> Unit {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    var pdf: Bytes = attempt documents.pdf(
        InvoiceDocument {
            number: invoice.number
            customer_name: invoice.customer_name
            total: invoice.total
        },
        locale: Locale.en_gb
    ) {
        timed_out: InvoiceNotRendered
    }
    var file: File = attempt invoices.put(pdf, FileType.pdf) {
        storage_full: InvoiceNotKept
    }
    Invoice.update(invoice) {
        set: {
            pdf: file
        }
    }
}
"#,
        ),
        (
            "domains/billing/subscribers/render_issued.jadpo",
            r#"use billing/actions { render_invoice }
use billing/events { InvoiceIssued }

/// Renders each invoice issued.
subscriber render_issued {
    on: InvoiceIssued
    run: render_invoice(event.invoice_id)
}
"#,
        ),
        (
            "domains/billing/actions/issue_invoice.test.jadpo",
            r#"use billing/documents { InvoiceDocument }
use billing/entities { Invoice }

test "an issued invoice is rendered to a PDF and kept" {
    var invoice: Invoice = issue_invoice("INV-7", "Ada <Lovelace> & Co", "£12.50")
    assert invoice.pdf == none
    var kept: Invoice = attempt Invoice.get(invoice.id)
    assert kept.pdf != none
}

test "the PDF is made from the HTML documents.html gives" {
    var html: Text = documents.html(
        InvoiceDocument {
            number: "INV-7"
            customer_name: "Ada <Lovelace> & Co"
            total: "£12.50"
        },
        locale: Locale.en_gb
    )
    assert html == "<h1>Invoice INV-7</h1>\n<p>Ada &lt;Lovelace&gt; &amp; Co</p>\n<p>£12.50</p>\n"
}
"#,
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text.to_string()))
    .collect();
    files.extend(package(HOME));
    files
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty().with_var("SOURCE_DATE_EPOCH", "1792504800");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

fn project(name: &str, files: &[(String, String)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("documents-pdf-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        fs::write(path, text).expect("write");
    }
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let out = jadpo(&root, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    root
}

/// A subscriber renders the invoice through the package's fake, which
/// answers the placeholder PDF, and keeps it with `put` as a PDF.
#[test]
fn a_subscriber_renders_an_invoice_and_keeps_it() {
    let root = project("rendered", &files());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    if !jadpo_test::live() {
        return;
    }
    let tested = jadpo(&root, &["test"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(
        tested.stdout.contains("3 passed"),
        "{}{}",
        tested.stdout,
        tested.stderr
    );
}

/// The same render reached from a route is refused, naming the subscriber
/// shape.
#[test]
fn a_render_a_route_reaches_is_refused() {
    let mut files = files();
    files.push((
        "policy.jadpo".into(),
        "use billing\n\npolicy {\n    actions: {\n        billing.render_invoice: [Access.public]\n    }\n}\n".into(),
    ));
    files.push((
        "domains/billing/types/render_asked.jadpo".into(),
        "use billing/entities { Invoice }\n\n/// Which invoice to render.\ntype RenderAsked = Input {\n    invoice_id: Invoice.id\n}\n".into(),
    ));
    files.push((
        "domains/billing/routes/invoices.jadpo".into(),
        "use billing/types { RenderAsked }\nuse billing/actions { render_invoice }\n\n/// Where invoices are rendered.\nroutes Invoices {\n    prefix: /invoices\n\n    /// Renders an invoice while the client waits.\n    POST /render {\n        authentication: RouteAuthentication.none\n        input: RenderAsked\n        status: SuccessStatus.no_content\n        run: render_invoice(input.invoice_id)\n    }\n}\n".into(),
    ));
    // Its check fails, so it is written without a migration.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("documents-pdf-routed");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in &files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        fs::write(path, text).expect("write");
    }
    let checked = jadpo(&root, &["check"]);
    assert_ne!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let shown = format!("{}{}", checked.stdout, checked.stderr);
    assert!(shown.contains("documents.pdf_in_route"), "{shown}");
    assert!(shown.contains("subscriber"), "{shown}");
}
