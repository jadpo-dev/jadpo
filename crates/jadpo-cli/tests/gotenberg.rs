//! PDFs answered whole, and Gotenberg (area 11, "Decoding", "How a
//! package provides a capability" and "Running a service in a container";
//! area 16, "PDFs"; chunk C6c): Gotenberg's package, whose one operation
//! reads its whole answer as `Bytes`, run by `jadpo dev` as a service, so
//! an issued invoice is rendered through `documents.pdf` and kept.
//!
//! The engine is a double on a Unix socket
//! ([`crate::support::fake_engine`]) whose container answers as Gotenberg
//! does: a body of parts holding `index.html` posted to
//! `/forms/chromium/convert/html` is answered with `application/pdf`
//! bytes. The real image was run once by hand against the same project
//! (see the pull request). The server is the one `JADPO_TEST_DATABASE_URL`
//! names or one started from the machine's PostgreSQL tools;
//! `JADPO_SKIP_POSTGRES=1` skips the run. Nothing reaches a network.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

use crate::http::{Dev, wait_for};
use crate::support::fake_engine::FakeEngine;
use crate::support::fake_provider::Request;

const HOME: &str = "shared/providers/gotenberg/v9";

/// The image Gotenberg's package runs, pinned by its digest.
const IMAGE: &str = "gotenberg/gotenberg:9.12.0-chromium@sha256:ba65b2fee2749b6e55e3bdb60d4ea5f55f970a0182cd06dd37e54527f0550a49";

/// What the stand-in for Gotenberg answers: a PDF whose second line holds
/// bytes that aren't UTF-8, as a PDF's binary marker does.
const PDF: &[u8] = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj\n<< /Type /Catalog >>\nendobj\n%%EOF\n";

/// Gotenberg's package as this repository holds it, each file under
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
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/packages/gotenberg"),
        under,
        &mut files,
    );
    files
}

/// The invoice project of area 16's "PDFs", its PDFs made by Gotenberg run
/// beside the app, and a route that issues an invoice.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = crate::documents_pdf::files()
        .into_iter()
        .filter(|(path, _)| {
            !path.starts_with("shared/providers/acme_pdf/")
                && path != "app.jadpo"
                && path != "config.jadpo"
                && !path.ends_with(".test.jadpo")
        })
        .collect();
    files.extend(
        [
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
            package: Gotenberg.v9
            paper: "A4"
            timeout: 30s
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
                "config {\n    database_url: PostgresUrl\n}\n",
            ),
            (
                "policy.jadpo",
                "use billing\n\npolicy {\n    actions: {\n        billing.issue: [Access.public]\n    }\n}\n",
            ),
            (
                "domains/billing/types/invoice_asked.jadpo",
                "use billing/types { InvoiceText }\n\n/// An invoice to issue.\ntype InvoiceAsked = Input {\n    number: InvoiceText\n    customer_name: InvoiceText\n    total: InvoiceText\n}\n",
            ),
            (
                "domains/billing/types/invoice_issued_view.jadpo",
                "use billing/entities { Invoice }\n\n/// An invoice issued.\ntype InvoiceIssuedView = Output {\n    id: Invoice.id\n}\n",
            ),
            (
                "domains/billing/actions/issue.jadpo",
                "use billing/actions { issue_invoice }\nuse billing/entities { Invoice }\nuse billing/types { InvoiceAsked, InvoiceIssuedView }\n\n/// Issues the invoice asked for.\naction issue(input: InvoiceAsked) -> InvoiceIssuedView {\n    var invoice: Invoice = issue_invoice(input.number, input.customer_name, input.total)\n    return InvoiceIssuedView {\n        id: invoice.id\n    }\n}\n",
            ),
            (
                "domains/billing/routes/invoices.jadpo",
                "use billing/actions { issue }\nuse billing/types { InvoiceAsked, InvoiceIssuedView }\n\n/// Invoices.\nroutes Invoices {\n    prefix: /invoices\n\n    /// Issues an invoice; its PDF follows.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: InvoiceAsked\n        output: InvoiceIssuedView\n        status: SuccessStatus.created\n        run: issue(input)\n    }\n}\n",
            ),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_string(), text.to_string())),
    );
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
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("gotenberg-c6c-{name}"));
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

/// Every file under `folder`, however deep.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                files_in(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

/// What the stand-in for Gotenberg answers `request`: its PDF for a body
/// of parts holding `index.html` posted to the HTML route, and a refusal
/// as Gotenberg words one for anything else.
fn as_gotenberg(request: &Request) -> (u16, String, Vec<u8>) {
    let parts = request
        .header("content-type")
        .is_some_and(|kind| kind.starts_with("multipart/form-data; boundary="));
    if request.method == "POST"
        && request.path == "/forms/chromium/convert/html"
        && parts
        && request
            .body
            .contains("name=\"index.html\"; filename=\"index.html\"")
    {
        return (200, "application/pdf".to_string(), PDF.to_vec());
    }
    (
        400,
        "text/plain; charset=UTF-8".to_string(),
        b"Invalid form data: no form file found for extensions: [.html]".to_vec(),
    )
}

/// Gotenberg's package checks: an operation whose `output:` is `Bytes`,
/// read whole, and a mapping that sends the HTML as the file `index.html`
/// and reads the PDF from the answer itself.
#[test]
fn gotenbergs_package_fills_documents() {
    let root = project("checked", &files());
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
}

/// `jadpo dev` starts Gotenberg as a service, and an issued invoice's
/// subscriber renders it through `documents.pdf`: its HTML posted as the
/// file `index.html`, the connection's paper and backgrounds as fields,
/// and the PDF read whole, byte for byte, and kept with `put`.
#[test]
fn jadpo_dev_renders_an_invoice_through_gotenberg() {
    let root = project("dev", &files());
    if !jadpo_test::live() {
        return;
    }
    let engine = FakeEngine::responding("gotenberg", Arc::new(as_gotenberg));
    let dev = Dev::start_in_with_database(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &engine.host),
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    let services = &listening["data"]["services"];
    assert_eq!(services[0]["connection"], "pdfs", "{listening}");
    assert_eq!(services[0]["image"], IMAGE);
    assert_eq!(services[0]["state"], "running", "{listening}");

    let issued = dev.send(
        "POST",
        "/invoices",
        &[],
        r#"{"number": "INV-7", "customer_name": "Ada <Lovelace> & Co", "total": "£12.50"}"#,
    );
    assert_eq!(issued.status, 201, "{issued:?}");

    let kept = root.join(".jadpo/files/invoices");
    let started = Instant::now();
    let file = loop {
        if let Some(file) = files_in(&kept).into_iter().next() {
            break file;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no PDF was kept:\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let started = Instant::now();
    while fs::read(&file).map(|bytes| bytes.len()).unwrap_or(0) < PDF.len() {
        assert!(started.elapsed() < Duration::from_secs(10), "{}", dev.log());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(fs::read(&file).expect("the PDF"), PDF);

    let containers = engine.containers();
    assert_eq!(containers.len(), 1, "{containers:?}");
    let calls = engine.calls(&containers[0]);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let call = &calls[0];
    assert_eq!(call.method, "POST");
    assert_eq!(call.path, "/forms/chromium/convert/html");
    assert_eq!(call.header("accept"), Some("*/*"));
    let boundary = call
        .header("content-type")
        .and_then(|kind| kind.strip_prefix("multipart/form-data; boundary="))
        .expect("a body of parts")
        .to_string();
    let part = |name: &str, value: &str| {
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
        )
    };
    let expected = [
        part("paperSize", "A4"),
        part("printBackground", "true"),
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"index.html\"; filename=\"index.html\"\r\nContent-Type: application/octet-stream\r\n\r\n<h1>Invoice INV-7</h1>\n<p>Ada &lt;Lovelace&gt; &amp; Co</p>\n<p>£12.50</p>\n\r\n"
        ),
        format!("--{boundary}--\r\n"),
    ]
    .concat();
    assert_eq!(call.body, expected);

    // The development call log names the service as where the answer
    // came from, and keeps the answer as it is carried: its Base64.
    let listed = jadpo(&root, &["calls", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&listed.stdout).expect("JSON");
    let calls = document["data"]["calls"].as_array().expect("calls").clone();
    let render = calls
        .iter()
        .find(|call| call["operation"] == "chromium.convert_html")
        .unwrap_or_else(|| panic!("the render: {document}"));
    assert_eq!(render["source"], "service", "{render}");
    assert_eq!(
        render["answer"],
        format!("\"{}\"", jadpo_value::encoding::to_base64(PDF)),
        "{render}"
    );

    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
}

/// `--fake pdfs` keeps the connection faked and starts nothing, so each
/// render is answered with the capability's placeholder PDF.
#[test]
fn a_faked_gotenberg_answers_the_placeholder() {
    let root = project("faked", &files());
    if !jadpo_test::live() {
        return;
    }
    let engine = FakeEngine::responding("gotenberg-faked", Arc::new(as_gotenberg));
    let dev = Dev::start_in_with_database_faking(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &engine.host),
        vec!["pdfs".to_string()],
    );
    wait_for(&dev, "\"listening\"");
    let issued = dev.send(
        "POST",
        "/invoices",
        &[],
        r#"{"number": "INV-8", "customer_name": "Ada", "total": "£1.00"}"#,
    );
    assert_eq!(issued.status, 201, "{issued:?}");
    let kept = root.join(".jadpo/files/invoices");
    let started = Instant::now();
    let placeholder = jadpo_std::documents::placeholder();
    loop {
        let found = files_in(&kept)
            .into_iter()
            .any(|file| fs::read(file).is_ok_and(|bytes| bytes == placeholder));
        if found {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no placeholder was kept:\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(engine.containers(), Vec::<String>::new());
}

/// `jadpo package record` keeps an answer read whole as it is carried, its
/// Base64, since no generated value stands in for a file's bytes: here
/// from a Gotenberg run elsewhere, the connection's `host:`.
#[test]
fn a_recording_of_an_answer_read_whole_is_its_base64() {
    let gotenberg = crate::support::fake_provider::FakeProvider::start();
    gotenberg.respond_bytes(Arc::new(as_gotenberg));
    let mut files: Vec<(String, String)> = files()
        .into_iter()
        .filter(|(path, _)| !path.ends_with("recordings/chromium.convert_html.json"))
        .collect();
    for (path, text) in &mut files {
        if path == "app.jadpo" {
            *text = text.replace(
                "            paper: \"A4\"\n",
                "            host: config.pdf_host\n            paper: \"A4\"\n",
            );
        }
        if path == "config.jadpo" {
            *text = "config {\n    database_url: PostgresUrl\n    pdf_host: Url\n}\n".to_string();
        }
    }
    let root = project("record", &files);
    fs::write(
        root.join(".env.local"),
        format!("PDF_HOST={}\n", gotenberg.url),
    )
    .expect("write");
    let recorded = jadpo(
        &root,
        &[
            "package",
            "record",
            "pdfs",
            "chromium.convert_html",
            "--input",
            r#"{"index.html": "PGgxPkludm9pY2U8L2gxPg==", "paperSize": "A4", "printBackground": true}"#,
        ],
    );
    assert_eq!(recorded.code, 0, "{}{}", recorded.stdout, recorded.stderr);
    assert_eq!(
        fs::read_to_string(root.join(format!("{HOME}/recordings/chromium.convert_html.json")))
            .expect("the recording"),
        format!("\"{}\"\n", jadpo_value::encoding::to_base64(PDF))
    );
    let requests = gotenberg.requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert!(
        requests[0].body.contains("<h1>Invoice</h1>"),
        "{requests:?}"
    );
}
