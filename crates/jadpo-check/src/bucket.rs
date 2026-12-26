//! `temporal.bucket`'s `every:` (area 6, "A time bucket of an instant";
//! chunk TS2): a duration written out that divides a day exactly in whole
//! seconds, from `1s` to `1d`, so each span starts at a whole multiple of
//! it since midnight UTC and every target gives the same starts. Read the
//! same way for a call in code and for a query's group, each refusal
//! `query.bucket_invalid`.

use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_syntax::ast::{AstNode, Expr};

use crate::types::Const;

/// The spans a refusal suggests, shortest first: each divides a day.
const SPANS: [(&str, i64); 18] = [
    ("1s", 1_000),
    ("5s", 5_000),
    ("10s", 10_000),
    ("15s", 15_000),
    ("30s", 30_000),
    ("1m", 60_000),
    ("5m", 300_000),
    ("10m", 600_000),
    ("15m", 900_000),
    ("30m", 1_800_000),
    ("1h", 3_600_000),
    ("2h", 7_200_000),
    ("3h", 10_800_000),
    ("4h", 14_400_000),
    ("6h", 21_600_000),
    ("8h", 28_800_000),
    ("12h", 43_200_000),
    ("1d", 86_400_000),
];

const TAKES: &str = "`every:` is a duration that divides a day exactly in whole seconds, from `1s` to `1d`, such as `5m`, `15m`, `1h` or `6h`, so the spans of each day line up with its UTC midnight and every target gives the same starts.";

/// `every`, the expression given as `every:`, in milliseconds; or the
/// problem with it, `query.bucket_invalid`, at `at`.
pub(crate) fn every(value: &Expr, at: Span) -> Result<i64, Box<Diagnostic>> {
    let written = crate::tree::written(value.syntax());
    let millis = match Const::from_expr(value) {
        Const::Duration(text) => {
            jadpo_std::Dur::parse(&text).and_then(|found| i64::try_from(found.millis).ok())
        }
        _ => {
            return Err(Box::new(Diagnostic::new(
                &rule::QUERY_BUCKET_INVALID,
                "`temporal.bucket`'s `every:` is a duration written out, not a value",
            )
            .at(at, "a value")
            .reason("The spans are read while compiling, so a report and code give the same starts: `every:` is a duration written at the call that divides a day exactly in whole seconds, from `1s` to `1d`, such as `5m`, `15m`, `1h` or `6h`.")
            .next("Write the span itself, such as `every: 1h`")));
        }
    };
    if let Some(millis) = millis
        && jadpo_std::bucket_span(millis)
    {
        return Ok(millis);
    }
    let near = SPANS
        .iter()
        .rev()
        .find(|(_, span)| millis.is_some_and(|millis| *span <= millis))
        .unwrap_or(&SPANS[0])
        .0;
    Err(Box::new(Diagnostic::new(
        &rule::QUERY_BUCKET_INVALID,
        format!("`every: {written}` doesn't divide a day"),
    )
    .at(at, "not a span of a day")
    .reason(format!(
        "{TAKES} A day in a zone is a `CalendarDate` field, grouped by itself, and its month or year is `temporal.month` or `temporal.year` of it."
    ))
    .next(format!("Use a span that divides a day, such as `every: {near}`"))))
}
