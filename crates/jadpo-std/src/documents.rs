//! Documents as PDFs (area 16, "Documents"; area 11, "How a package
//! provides a capability"; chunk C6b): what the checker, the plan and the
//! runtime share about `documents.pdf` and the `documents` capability.
//!
//! `documents.pdf(document, locale:)` renders the document's HTML, as
//! `documents.html` does, and hands it to the connection `documents: {
//! connection: }` names, whose package maps the capability's one
//! operation, `pdf:`, onto one of its own: the HTML goes where its
//! `input:` says, and the PDF's bytes are read where its `pdf:` says, a
//! `Bytes` field of the answer or the whole answer (chunk C6c). In tests and `jadpo dev` the capability's
//! fake answers a placeholder PDF ([`placeholder`]), so nothing leaves the
//! machine.

/// The capability a PDF-rendering package fills (area 11, "Capabilities").
pub const CAPABILITY: &str = "documents";

/// The capability's one operation, as a fake or a log names it.
pub const PDF: &str = "pdf";

/// The input type a call to the capability's fake is made with: the
/// rendered HTML as `html`.
pub const RENDERED: &str = "DocumentRendered";

/// The application's `documents: { connection: }` and how its package's
/// mapping calls the provider.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct DocumentsPlan {
    /// The connection the PDFs are made through, `pdfs`.
    pub connection: String,
    /// The package operation `pdf:` calls, `pdfs.convert`.
    pub operation: String,
    /// Its number in the plan's provider operations.
    pub called: u32,
    /// Its input type's name, which its value is made as.
    pub ty: String,
    /// Each member of its input, by its field's name.
    pub input: Vec<(String, PdfInput)>,
    /// Where the PDF's bytes are in its answer, by field names: none when
    /// the answer is the PDF itself, read whole (chunk C6c).
    pub pdf: Vec<String>,
}

/// A value a mapping gives the operation's input: data, never code.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PdfInput {
    /// The value of the setting numbered here, from the connection's
    /// setting of the package.
    Setting(u32),
    Text(String),
    Int(i64),
    Bool(bool),
    /// `document.html`: the HTML `documents.html` gives.
    Html,
    /// `document.html` given to a `Bytes` field, sent as a file: its UTF-8
    /// (chunk C6c).
    HtmlBytes,
    /// An object of type `ty`, each of its fields by name.
    Object {
        ty: String,
        members: Vec<(String, PdfInput)>,
    },
}

/// The words the placeholder PDF shows.
pub const PLACEHOLDER_TEXT: &str =
    "Placeholder PDF: in tests and jadpo dev, no document is sent to be rendered.";

/// The PDF the capability's fake answers every render with (area 13,
/// "Documents"): one A4 page holding [`PLACEHOLDER_TEXT`], the same bytes
/// every time, so a test that keeps it reads what it kept. Its
/// cross-reference table's offsets are counted as it is written, so any
/// PDF reader opens it.
pub fn placeholder() -> Vec<u8> {
    let stream = format!("BT /F1 12 Tf 56 780 Td ({PLACEHOLDER_TEXT}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_is_a_pdf_whose_offsets_point_at_its_objects() {
        let pdf = placeholder();
        assert!(pdf.starts_with(b"%PDF-1.4\n"));
        assert!(pdf.ends_with(b"%%EOF\n"));
        let text = String::from_utf8(pdf.clone()).unwrap();
        let start: usize = text
            .rsplit("startxref\n")
            .next()
            .and_then(|tail| tail.lines().next())
            .and_then(|line| line.parse().ok())
            .unwrap();
        assert!(text[start..].starts_with("xref\n"));
        for (number, line) in text[start..].lines().skip(3).take(5).enumerate() {
            let offset: usize = line[..10].parse().unwrap();
            assert!(text[offset..].starts_with(&format!("{} 0 obj", number + 1)));
        }
        assert_eq!(placeholder(), pdf);
    }
}
