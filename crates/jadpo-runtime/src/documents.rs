//! Documents as PDFs (area 16, "Documents"; chunk C6b): what both
//! executors run for `documents.pdf(document, locale:)`, once each has
//! rendered the document's HTML through its template's callable.
//!
//! - **Through the connection.** The HTML goes to the package operation
//!   the connection's mapping names, where its `input:` says, through the
//!   provider seam as any provider call does ([`crate::provider::call`]),
//!   so it is logged, retried, timed and held to the connection's
//!   `max_concurrent:`; the PDF is read from the answer's `Bytes` field
//!   its `pdf:` names, or is the answer itself, read whole (chunk C6c).
//!   A call that ran out of time on every attempt is `timed_out`, which
//!   the call's `attempt` maps.
//! - **In tests and `jadpo dev`.** The connection's place is taken by the
//!   capability's fake ([`PlaceholderDocuments`]), which answers every render
//!   with the placeholder PDF and leaves the package's own operations to
//!   its fake, so nothing leaves the machine. The render still goes
//!   through the seam, so it is refused inside an open transaction as a
//!   real one is.

use std::rc::Rc;

use jadpo_std::documents::{DocumentsPlan, PDF, PdfInput, RENDERED};
use jadpo_std::subscriber::Repeat;
use jadpo_value::Value;

use crate::capability::{Answer, Call, Capability, Source};
use crate::effects::Unanswered;
use crate::provider::{Calling, Done, Functions, Site};
use crate::{Ctx, Failure, FaultKind, LocalFuture, Plan};

/// How a render ended.
#[derive(Debug)]
pub enum Rendered {
    /// The PDF's bytes.
    Pdf(Value),
    /// The provider took longer than its `timeout:` on every attempt.
    TimedOut,
    /// What the runtime raises in the call's place: `unavailable`,
    /// `misconfigured`, `outcome_unknown`.
    Failed(Box<Failure>),
    Fault(FaultKind),
}

/// The PDF made of `html` through the connection `plan`'s `documents:`
/// names, from site `at`, the package's encoders and decoders run by
/// `functions`.
pub async fn pdf(
    ctx: &mut Ctx<'_>,
    plan: Plan<'_>,
    functions: &dyn Functions,
    html: &Value,
    at: u32,
) -> Rendered {
    let Some(documents) = plan.documents else {
        return Rendered::Fault(FaultKind::Defect(
            "a PDF rendered in a program with no documents connection".into(),
        ));
    };
    let Value::Text(text) = html else {
        return Rendered::Fault(FaultKind::Defect("a PDF rendered from no HTML".into()));
    };
    if placeholders(ctx, &documents.connection) {
        let input = Value::record(RENDERED, vec![(Rc::from("html"), html.clone())]);
        let call = Call::new(documents.connection.clone(), PDF, input, Repeat::Safe);
        return match crate::effects::call(ctx, call).await {
            Ok(bytes @ Value::Bytes(_)) => Rendered::Pdf(bytes),
            Ok(_) => Rendered::Fault(FaultKind::Defect(
                "the documents fake answered something other than a PDF".into(),
            )),
            Err(Unanswered::Failure(failure)) => Rendered::Failed(failure),
            Err(Unanswered::Fault(kind)) => Rendered::Fault(kind),
            Err(Unanswered::Failed(code)) => Rendered::Fault(FaultKind::Defect(format!(
                "the documents fake answered `{code}`, which nothing maps"
            ))),
        };
    }
    let input = match members(ctx, &documents.input, text) {
        Ok(members) => Value::record(&documents.ty, members),
        Err(failure) => return Rendered::Failed(failure),
    };
    let whole = crate::provider::whole_site(documents.called);
    let calling = Calling {
        plan,
        site: Site {
            call: &whole,
            functions,
            at,
        },
    };
    match crate::provider::call(ctx, calling, Some(input)).await {
        Done::Value(answer) => match bytes_at(&answer, documents) {
            Some(bytes) => Rendered::Pdf(bytes),
            None => Rendered::Fault(FaultKind::Defect(format!(
                "`{}`'s answer has no PDF at `{}`",
                documents.operation,
                documents.pdf.join(".")
            ))),
        },
        Done::Failed(failure) if failure.key == crate::provider::timed_out().key => {
            Rendered::TimedOut
        }
        Done::Failed(failure) => Rendered::Failed(failure),
        Done::Fault(kind) => Rendered::Fault(kind),
    }
}

/// Whether `ctx`'s host answers renders through `connection` with the
/// placeholder PDF, as tests and `jadpo dev` do.
fn placeholders(ctx: &Ctx<'_>, connection: &str) -> bool {
    ctx.host()
        .capability(connection)
        .is_some_and(Capability::renders_placeholder_documents)
}

/// The PDF's bytes in `answer`, where the mapping's `pdf:` says.
fn bytes_at(answer: &Value, documents: &DocumentsPlan) -> Option<Value> {
    let found = documents.pdf.iter().try_fold(answer, |at, name| match at {
        Value::Record(record) => record.get(name),
        _ => None,
    })?;
    matches!(found, Value::Bytes(_)).then(|| found.clone())
}

/// An input's members from its mapping.
fn members(
    ctx: &Ctx<'_>,
    mapped: &[(String, PdfInput)],
    html: &str,
) -> Result<Vec<(Rc<str>, Value)>, Box<Failure>> {
    let mut out = Vec::with_capacity(mapped.len());
    for (name, input) in mapped {
        let value = match input {
            PdfInput::Text(text) => Value::text(text),
            PdfInput::Int(n) => Value::Int(*n),
            PdfInput::Bool(flag) => Value::Bool(*flag),
            PdfInput::Html => Value::text(html),
            PdfInput::HtmlBytes => Value::Bytes(Rc::from(html.as_bytes())),
            PdfInput::Setting(at) => match ctx.setting(*at) {
                Some(value) => value.clone(),
                // A setting nothing gives: the connection is misconfigured.
                None => return Err(Box::new(crate::misconfigured())),
            },
            PdfInput::Object { ty, members: inner } => {
                Value::record(ty, members(ctx, inner, html)?)
            }
        };
        out.push((Rc::from(name.as_str()), value));
    }
    Ok(out)
}

// --- the capability's fake ------------------------------------------------------

/// A documents connection in `jadpo dev` and tests: its package's own
/// operations answered by `inner`, the package's fake, and every render
/// answered with the placeholder PDF, as area 13's "One fake per
/// capability" says, so no provider is needed to run a test.
pub struct PlaceholderDocuments {
    inner: Rc<dyn Capability>,
}

impl std::fmt::Debug for PlaceholderDocuments {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaceholderDocuments")
            .finish_non_exhaustive()
    }
}

impl PlaceholderDocuments {
    pub fn new(inner: Rc<dyn Capability>) -> PlaceholderDocuments {
        PlaceholderDocuments { inner }
    }
}

impl Capability for PlaceholderDocuments {
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        if call.operation == PDF && call.request.is_none() {
            return Box::pin(async {
                Answer::Value(Value::Bytes(Rc::from(jadpo_std::documents::placeholder())))
            });
        }
        self.inner.call(call)
    }

    fn source(&self) -> Source {
        self.inner.source()
    }

    fn source_of(&self, call: &Call) -> Source {
        if call.operation == PDF && call.request.is_none() {
            return Source::Fake;
        }
        self.inner.source_of(call)
    }

    fn script(
        &self,
        connection: &str,
        operation: &str,
        answer: Answer,
        from: crate::Frame,
    ) -> bool {
        self.inner.script(connection, operation, answer, from)
    }

    fn requests(&self, connection: &str, operation: &str) -> Vec<Value> {
        self.inner.requests(connection, operation)
    }

    fn undecodable(&self, call: &Call, answer: &Rc<str>) {
        self.inner.undecodable(call, answer);
    }

    fn renders_placeholder_documents(&self) -> bool {
        true
    }
}
