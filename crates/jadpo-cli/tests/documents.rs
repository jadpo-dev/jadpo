//! Documents rendered to HTML (area 16, "Documents"; chunk C6): an
//! invoice's template run with its fields, written in the locale given and
//! wrapped in the document layout, every value escaped where it is
//! written, translated words included, and an `Html` value written as the
//! sanitiser keeps it, so the one way markup reaches a document is a
//! security boundary. The project's tests run in the interpreter here and
//! compiled beside it in the `compiled` group's differential run, which
//! compares their records ([`files`]).

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

/// The invoice project, whose tests render an invoice and compare the
/// HTML whole.
pub(crate) fn files() -> Vec<(String, String)> {
    [
        (
            "app.jadpo",
            r#"application {
    display_name: "Acme"
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
"#,
        ),
        (
            "domains/billing/documents/invoice_document.jadpo",
            r#"/// An invoice as the customer receives it.
type InvoiceDocument = Document {
    number: Text
    customer_name: Text
    lines: List<Text>
    paid: Bool
    total: PresentationText
    note: Html
}
"#,
        ),
        (
            "domains/billing/documents/invoice_document.html",
            r#"<h1 title="{{ customer_name }}">{{ translations.billing.invoice_heading(number: number) }}</h1>
<ul>{{ for line in lines }}<li>{{ line }}</li>{{ end }}</ul>
{{ if (paid) }}<p>Paid</p>{{ else }}<p>{{ total }}</p>{{ end }}
{{ note }}
"#,
        ),
        (
            "domains/billing/documents/invoice_document.test.jadpo",
            r#"test "an invoice is rendered whole, in its layout" {
    var html: Text = documents.html(
        InvoiceDocument {
            number: "INV-7"
            customer_name: "Ada"
            lines: ["Rye loaf", "Sourdough"]
            paid: false
            total: "£12.50"
            note: Html("<p>Thanks</p>")
        },
        locale: Locale.en_gb
    )
    assert html == "<!doctype html>\n<html dir=\"ltr\">\n<body>\n<h1 title=\"Ada\">Invoice INV-7</h1>\n<ul><li>Rye loaf</li><li>Sourdough</li></ul>\n<p>£12.50</p>\n<p>Thanks</p>\n\n</body>\n</html>\n"
}

test "every value is escaped where it is written" {
    var pasted: Text = "<p onclick=\"steal()\">Thanks</p><script>steal()</script><a href=\"javascript:steal()\">x</a>"
    var html: Text = documents.html(
        InvoiceDocument {
            number: "<b>7</b>"
            customer_name: "\"Ada\" & O'Neil <script>steal()</script>"
            lines: ["<i>Rye</i>"]
            paid: true
            total: "£0"
            note: Html(pasted)
        },
        locale: Locale.en_gb
    )
    assert html == "<!doctype html>\n<html dir=\"ltr\">\n<body>\n<h1 title=\"&quot;Ada&quot; &amp; O&#39;Neil &lt;script&gt;steal()&lt;/script&gt;\">Invoice &lt;b&gt;7&lt;/b&gt;</h1>\n<ul><li>&lt;i&gt;Rye&lt;/i&gt;</li></ul>\n<p>Paid</p>\n<p>Thanks</p><a rel=\"noopener noreferrer nofollow\">x</a>\n\n</body>\n</html>\n"
}
"#,
        ),
        (
            "domains/billing/translations/invoice_heading.jadpo",
            r#"/// An invoice's heading.
type InvoiceHeading = Message {
    number: Text
}
"#,
        ),
        (
            "domains/billing/translations/en_gb.jadpo",
            r#"translations {
    invoice_heading: "Invoice {number}"
}
"#,
        ),
        (
            "shared/documents/layout.html",
            r#"<!doctype html>
<html dir="{{ locale.direction }}">
<body>
{{ content }}
</body>
</html>
"#,
        ),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text.to_string()))
    .collect()
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &Environment::empty().with_cwd(cwd))
}

/// The invoice project in a folder of its own, `name`, with `changed`
/// written over its files and `removed` left out.
fn project(name: &str, changed: &[(&str, &str)], removed: &[&str]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("documents-{name}"));
    let _ = fs::remove_dir_all(&root);
    let mut written = files();
    written.retain(|(path, _)| !removed.contains(&path.as_str()));
    for (path, text) in changed {
        written.retain(|(at, _)| at != path);
        written.push((path.to_string(), text.to_string()));
    }
    for (path, text) in written {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        fs::write(path, text).expect("write");
    }
    root
}

/// A test rendering an invoice for Ada and asserting its HTML is `html`.
fn renders(html: &str) -> String {
    format!(
        "test \"an invoice is rendered\" {{\n    var html: Text = documents.html(\n        InvoiceDocument {{\n            number: \"INV-7\"\n            customer_name: \"Ada\"\n            lines: [\"Rye loaf\"]\n            paid: true\n            total: \"£12.50\"\n            note: Html(\"<p>Thanks</p>\")\n        }},\n        locale: Locale.en_gb\n    )\n    assert html == \"{}\"\n}}\n",
        html.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

const TESTS: &str = "domains/billing/documents/invoice_document.test.jadpo";

#[test]
fn an_invoice_renders_to_html_escaped_and_in_its_layout() {
    let root = project("invoice", &[], &[]);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}{}", checked.stdout, checked.stderr);
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
    assert!(
        tested.stdout.starts_with("tested: 2 passed, 2 pure tests"),
        "{}",
        tested.stdout
    );
}

#[test]
fn with_no_layout_a_document_is_its_templates_own_html() {
    let test = renders(
        "<h1 title=\"Ada\">Invoice INV-7</h1>\n<ul><li>Rye loaf</li></ul>\n<p>Paid</p>\n<p>Thanks</p>\n",
    );
    let root = project(
        "plain",
        &[(TESTS, &test)],
        &["shared/documents/layout.html"],
    );
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
}

#[test]
fn the_layout_documents_names_wraps_every_document() {
    let test = renders(
        "<main>\n<h1 title=\"Ada\">Invoice INV-7</h1>\n<ul><li>Rye loaf</li></ul>\n<p>Paid</p>\n<p>Thanks</p>\n</main>\n",
    );
    let app = "application {\n    display_name: \"Acme\"\n    documents: {\n        layout: \"shared/documents/letterhead.html\"\n    }\n}\n\nlocales {\n    default: Locale.en_gb\n    supported: [Locale.en_gb]\n}\n";
    let root = project(
        "letterhead",
        &[
            (TESTS, &test),
            ("app.jadpo", app),
            (
                "shared/documents/letterhead.html",
                "<main>\n{{ content }}</main>\n",
            ),
        ],
        &["shared/documents/layout.html"],
    );
    let tested = jadpo(&root, &["test", "--seed", "1"]);
    assert_eq!(tested.code, 0, "{}{}", tested.stdout, tested.stderr);
}
