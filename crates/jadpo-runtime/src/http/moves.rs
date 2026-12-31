//! What the HTML of an app's own component asks Jadpo to write more of
//! (area 22, "Sizes and movement"): how much of something a value is, which
//! `app.css` is given as `--share`, and a number whose digits roll.
//!
//! A page's policy lets no element have styles of its own, so a share goes
//! in an attribute the look has a rule for each digit of (`jadpo-plan`'s
//! `theme`). The compiler has read the template as a browser would, and
//! every value in it is escaped, so a tag starts at a `<` and ends at the
//! first `>` outside quotes.

/// `html` with each `data-share` worked out, and each number that rolls in
/// its digits.
pub(super) fn finished(html: String) -> String {
    let asks = html.contains("data-share=") || html.contains("data-motion=");
    if !asks {
        return html;
    }
    let mut out = String::with_capacity(html.len() + 64);
    let mut rest = html.as_str();
    while let Some(at) = rest.find('<') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        if from.starts_with("<!--") {
            let end = from.find("-->").map_or(from.len(), |end| end + 3);
            let (comment, after) = from.split_at(end);
            out.push_str(comment);
            rest = after;
            continue;
        }
        let (tag, after) = from.split_at(tag_end(from));
        rest = after;
        match value(tag, "data-share") {
            Some((start, end)) => {
                let of = value(tag, "data-of").and_then(|(start, end)| tag.get(start..end));
                out.push_str(tag.get(..start).unwrap_or_default());
                out.push_str(&share(tag.get(start..end).unwrap_or_default(), of));
                out.push_str(tag.get(end..).unwrap_or_default());
            }
            None => out.push_str(tag),
        }
        let rolls = value(tag, "data-motion").and_then(|(start, end)| tag.get(start..end));
        if rolls == Some("count") {
            let (number, after) = rest.split_at(rest.find('<').unwrap_or(rest.len()));
            out.push_str(&rolling(number));
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Where the tag `html` starts with ends.
fn tag_end(html: &str) -> usize {
    // A `<` in text, as a browser takes it.
    if !html[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
        return 1;
    }
    let mut quote = None;
    for (at, c) in html.char_indices() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return at + 1,
            _ => {}
        }
    }
    html.len()
}

/// Where the value of the attribute `name` is in `tag`.
fn value(tag: &str, name: &str) -> Option<(usize, usize)> {
    let (mut quote, mut spaced) = (None, false);
    for (at, c) in tag.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if spaced => {
                let after = tag.get(at..)?.strip_prefix(name);
                if let Some(after) = after.and_then(|after| after.trim_start().strip_prefix('=')) {
                    let after = after.trim_start();
                    let start = tag.len() - after.len();
                    return match after.chars().next()? {
                        open @ ('"' | '\'') => {
                            let end = after.get(1..)?.find(open)?;
                            Some((start + 1, start + 1 + end))
                        }
                        _ => {
                            let end = after.find(|c: char| c.is_ascii_whitespace() || c == '>')?;
                            Some((start, start + end))
                        }
                    };
                }
            }
            None => {}
        }
        spaced = quote.is_none() && c.is_ascii_whitespace();
    }
    None
}

/// What `held` is of `of`, or of 100, in hundredths: `037.5`, never less
/// than none or more than all.
fn share(held: &str, of: Option<&str>) -> String {
    let number = |text: &str| text.trim().parse::<f64>().ok();
    let of = of.map_or(Some(100.0), number).filter(|of| *of > 0.0);
    let share = number(held).zip(of).map_or(0.0, |(held, of)| held / of);
    format!("{:05.1}", (share * 100.0).clamp(0.0, 100.0))
}

/// The text of `number`, which is said and copied as it is, and beside it a
/// wheel for each digit. `number` is HTML, so what stands for one letter,
/// `&#160;`, is kept whole.
fn rolling(number: &str) -> String {
    let mut wheels = String::new();
    let mut rest = number.trim();
    while let Some(c) = rest.chars().next() {
        let end = match c {
            '&' => rest.find(';').map_or(1, |end| end + 1),
            _ => c.len_utf8(),
        };
        let (sign, after) = rest.split_at(end);
        rest = after;
        match c.is_ascii_digit() {
            true => wheels.push_str(&format!("<i data-digit=\"{c}\"></i>")),
            // A quote is text here, and would end the attribute there.
            false => wheels.push_str(&format!(
                "<i data-sign=\"{}\"></i>",
                sign.replace('"', "&quot;")
            )),
        }
    }
    format!("<span>{number}</span><span aria-hidden=\"true\">{wheels}</span>")
}

#[cfg(test)]
mod tests {
    use super::finished;

    fn is(html: &str, expected: &str) {
        assert_eq!(finished(html.to_string()), expected);
    }

    #[test]
    fn a_share_is_worked_out_of_what_there_could_be() {
        is(
            "<p>a < b</p><i class=\"bar\" data-share=\"3\" data-of=\"8\" title=\"a > b\">x</i>",
            "<p>a < b</p><i class=\"bar\" data-share=\"037.5\" data-of=\"8\" title=\"a > b\">x</i>",
        );
        is("<i data-share='7.26'></i>", "<i data-share='007.3'></i>");
        is("<i data-share=40></i>", "<i data-share=040.0></i>");
        for (held, of, share) in [
            ("9", "3", "100.0"),
            ("-1", "3", "000.0"),
            ("1", "0", "000.0"),
            ("0", "0", "000.0"),
            ("no", "3", "000.0"),
        ] {
            is(
                &format!("<i data-of=\"{of}\" data-share=\"{held}\"></i>"),
                &format!("<i data-of=\"{of}\" data-share=\"{share}\"></i>"),
            );
        }
    }

    #[test]
    fn what_only_looks_like_a_share_is_left() {
        for html in [
            "<p title=\" data-share='3'\">data-share=\"3\"</p>",
            "<!-- <i data-share=\"3\"> --><b data-motion=\"rise\">3</b>",
            "<p>data-share= <",
        ] {
            is(html, html);
        }
    }

    #[test]
    fn a_number_rolls_digit_by_digit_and_is_read_whole() {
        is(
            "<b data-motion=\"count\">&#163;1,2</b>",
            "<b data-motion=\"count\"><span>&#163;1,2</span><span aria-hidden=\"true\"><i data-sign=\"&#163;\"></i><i data-digit=\"1\"></i><i data-sign=\",\"></i><i data-digit=\"2\"></i></span></b>",
        );
    }
}
