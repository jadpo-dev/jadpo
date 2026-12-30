//! A chart of the numbers in a page's list (area 22, "Showing records"):
//! bars, one under another, or a line when they are along a time. It is
//! finished HTML and SVG, so it needs no script. The bars are a table's own
//! rows; a line's numbers are in a table after it, for whoever can't see it.

use jadpo_std::email::escape_html;
use jadpo_std::pages::{PageChart, PageList};
use jadpo_value::Value;

use super::forms::Reader;
use super::listing;
use super::pages::field;

/// `chart`, of the rows of `list` that `answered` holds. A row with nothing
/// to draw is left out, and amounts in more than one currency, which no one
/// scale fits, are left to the list.
pub(super) fn of(
    reader: Reader<'_>,
    chart: &PageChart,
    list: &PageList,
    answered: &serde_json::Value,
) -> Option<String> {
    let mut points = Vec::new();
    let mut currency = None;
    for sent in listing::held(list, answered)? {
        let row = listing::item(reader, list.item, sent)?;
        let (across, up) = (field(&row, &chart.across)?, field(&row, &chart.up)?);
        if let Value::Money(money) = up
            && *currency.get_or_insert(money.currency) != money.currency
        {
            return Some(String::new());
        }
        let (Some(label), Some(height)) = (label(reader, across)?, number(up)) else {
            continue;
        };
        points.push(Point {
            label,
            said: reader.shows(up)?,
            up: height,
            at: time(across),
        });
    }
    let named = Named {
        chart: reader.says(&chart.words)?,
        across: reader.says(&chart.across_words)?,
        up: reader.says(&chart.up_words)?,
    };
    Some(drawn(&named, points))
}

/// What a number is of, escaped; the inner `None` when it is of nothing.
#[allow(clippy::option_option)]
fn label(reader: Reader<'_>, across: &Value) -> Option<Option<String>> {
    Some(match across {
        Value::None => None,
        Value::Bool(true) => Some(escape_html(&reader.own("page_yes", &[])?)),
        Value::Bool(false) => Some(escape_html(&reader.own("page_no", &[])?)),
        Value::Instant(at) => Some(listing::local(*at, &escape_html(&reader.shows(across)?))),
        value => Some(escape_html(&reader.shows(value)?)),
    })
}

/// How far up `value` is. A chart is a picture, so the last digits of a
/// very long number may go.
#[allow(clippy::cast_precision_loss)]
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(held) | Value::Duration(held) => Some(*held as f64),
        Value::Decimal(held) => held.to_string().parse().ok(),
        Value::Money(held) => Some(held.minor as f64),
        _ => None,
    }
}

/// When `value` is, if it is a time.
#[allow(clippy::cast_precision_loss)]
fn time(value: &Value) -> Option<f64> {
    match value {
        Value::Date(days) => Some(f64::from(*days)),
        Value::Instant(at) => Some(*at as f64),
        _ => None,
    }
}

/// One number, and what it is of.
pub(super) struct Point {
    /// What it is of, escaped.
    pub label: String,
    /// The number, as it is written for its reader.
    pub said: String,
    pub up: f64,
    /// When it was, for a line.
    pub at: Option<f64>,
}

/// What the chart, what it goes along and its numbers are called.
pub(super) struct Named {
    pub chart: String,
    pub across: String,
    pub up: String,
}

/// The chart of `points`; nothing when there are none.
pub(super) fn drawn(named: &Named, mut points: Vec<Point>) -> String {
    points.retain(|point| point.up.is_finite());
    if points.is_empty() {
        return String::new();
    }
    // One point makes no line.
    let along = points.len() > 1 && points.iter().all(|point| point.at.is_some());
    // Nought is always on it, so that no difference looks larger than it is.
    let low = points.iter().fold(0.0_f64, |low, point| low.min(point.up));
    let high = points
        .iter()
        .fold(0.0_f64, |high, point| high.max(point.up));
    let scale = Scale {
        low,
        across: if high > low { high - low } else { 1.0 },
    };
    match along {
        true => line(named, points, &scale),
        false => bars(named, &points, &scale),
    }
}

struct Scale {
    low: f64,
    across: f64,
}

impl Scale {
    /// How far along the chart `value` is, of 100.
    fn of(&self, value: f64) -> f64 {
        (value - self.low) / self.across * 100.0
    }
}

fn heads(named: &Named) -> String {
    format!(
        "<caption>{}</caption><thead><tr><th scope=\"col\">{}</th><th scope=\"col\">{}</th></tr></thead>",
        escape_html(&named.chart),
        escape_html(&named.across),
        escape_html(&named.up)
    )
}

fn bars(named: &Named, points: &[Point], scale: &Scale) -> String {
    let mut out = format!("<table class=\"chart\">{}<tbody>", heads(named));
    for point in points {
        let (from, to) = (scale.of(point.up.min(0.0)), scale.of(point.up.max(0.0)));
        out.push_str(&format!(
            "<tr><th scope=\"row\">{}</th><td><svg aria-hidden=\"true\" width=\"100%\" height=\"12\"><rect x=\"{from:.2}%\" width=\"{:.2}%\" height=\"12\" rx=\"2\"/></svg><span>{}</span></td></tr>",
            point.label,
            to - from,
            escape_html(&point.said)
        ));
    }
    out.push_str("</tbody></table>");
    out
}

fn line(named: &Named, mut points: Vec<Point>, scale: &Scale) -> String {
    let at = |point: &Point| point.at.unwrap_or_default();
    points.sort_by(|a, b| at(a).total_cmp(&at(b)));
    let first = points.first().map(at).unwrap_or_default();
    let last = points.last().map(at).unwrap_or_default();
    let wide = if last > first { last - first } else { 1.0 };
    let drawn: Vec<String> = points
        .iter()
        .map(|point| {
            let along = (at(point) - first) / wide * 100.0;
            // An SVG counts down from its top.
            format!("{along:.2},{:.2}", 100.0 - scale.of(point.up))
        })
        .collect();
    let nought = 100.0 - scale.of(0.0);
    let most = points
        .iter()
        .max_by(|a, b| a.up.total_cmp(&b.up))
        .map(|point| escape_html(&point.said))
        .unwrap_or_default();
    let end = |point: Option<&Point>| point.map(|point| point.label.clone()).unwrap_or_default();
    let mut out = format!(
        "<figure class=\"chart\" role=\"group\"><figcaption>{}</figcaption><p aria-hidden=\"true\">{most}</p><svg aria-hidden=\"true\" viewBox=\"0 0 100 100\" preserveAspectRatio=\"none\"><path d=\"M0 {nought:.2}H100\"/><polyline points=\"{}\"/></svg><p aria-hidden=\"true\"><span>{}</span><span>{}</span></p><div class=\"first\"><table>{}<tbody>",
        escape_html(&named.chart),
        drawn.join(" "),
        end(points.first()),
        end(points.last()),
        heads(named)
    );
    for point in &points {
        out.push_str(&format!(
            "<tr><th scope=\"row\">{}</th><td>{}</td></tr>",
            point.label,
            escape_html(&point.said)
        ));
    }
    out.push_str("</tbody></table></div></figure>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(label: &str, up: f64, at: Option<f64>) -> Point {
        Point {
            label: label.into(),
            said: format!("{up}"),
            up,
            at,
        }
    }

    fn named() -> Named {
        Named {
            chart: "Calls <each> month".into(),
            across: "Month".into(),
            up: "Calls".into(),
        }
    }

    #[test]
    fn bars_are_a_table_from_nought() {
        let html = drawn(
            &named(),
            vec![point("May", 50.0, None), point("June", 200.0, None)],
        );
        for has in [
            "<caption>Calls &lt;each&gt; month</caption>",
            "<th scope=\"row\">May</th>",
            "x=\"0.00%\" width=\"25.00%\"",
            "x=\"0.00%\" width=\"100.00%\"",
            "<span>200</span>",
        ] {
            assert!(html.contains(has), "{has}\n{html}");
        }
    }

    #[test]
    fn a_loss_goes_the_other_way() {
        let html = drawn(
            &named(),
            vec![point("May", -50.0, None), point("June", 150.0, None)],
        );
        assert!(html.contains("x=\"0.00%\" width=\"25.00%\""), "{html}");
        assert!(html.contains("x=\"25.00%\" width=\"75.00%\""), "{html}");
    }

    #[test]
    fn a_line_is_in_the_order_of_time_and_as_far_apart() {
        let html = drawn(
            &named(),
            vec![
                point("c", 10.0, Some(10.0)),
                point("a", 0.0, Some(0.0)),
                point("b", 5.0, Some(2.0)),
            ],
        );
        assert!(
            html.contains("points=\"0.00,100.00 20.00,50.00 100.00,0.00\""),
            "{html}"
        );
        assert!(html.contains("<span>a</span><span>c</span>"), "{html}");
        // Hidden by what is around it: a table takes no width or height, and
        // Firefox still shows its caption.
        assert!(html.contains("<div class=\"first\"><table>"), "{html}");
        assert!(html.ends_with("</table></div></figure>"), "{html}");
    }

    #[test]
    fn nothing_but_noughts_and_nothing_at_all_are_drawn_safely() {
        let html = drawn(&named(), vec![point("a", 0.0, None)]);
        assert!(html.contains("width=\"0.00%\""), "{html}");
        assert_eq!(drawn(&named(), Vec::new()), "");
        assert_eq!(drawn(&named(), vec![point("a", f64::NAN, None)]), "");
    }
}
