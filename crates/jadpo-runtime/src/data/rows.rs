//! A stored file's rows, as the file helpers read them (area 19, "Data
//! formats"; area 12, "Batches"; chunk 6.4b): pure, over a window of the
//! file's bytes that a batch run read before its page's transaction
//! opened, so a page is read in as many windows as it needs and a run
//! resumes at the byte its last page committed.
//!
//! - **Encodings.** UTF-8, a byte-order mark removed, and UTF-16 with a
//!   mark, little- or big-endian ([`opening`]); never guessed. A gzip file
//!   is said to be one, since it is read only with `max_unpacked_size:`
//!   (roadmap 6.4b2). A file with no mark is in the legacy encoding the
//!   helper's `encoding:` declares, when it declares one (chunk L2b),
//!   decoded by the WHATWG Encoding Standard's index for it through
//!   encoding_rs, never replacing what it can't map. Bytes that aren't
//!   text in the file's encoding, a NUL among them, stop the run, named by
//!   their line.
//! - **CSV and TSV** ([`records`] with a delimiter): RFC 4180's records,
//!   cells in double quotes holding the delimiter, line breaks and `""`
//!   for a quote; a line break is LF, CRLF or a lone CR, kept as written
//!   inside a quoted cell. A quote that never closes stops the run, named
//!   by the line it opened on. A quote inside an unquoted cell, or text
//!   after a cell's closing quote, is kept as written (chosen in chunk
//!   6.4b, as spreadsheets read them). An empty line is a blank record:
//!   it has a row number, as a spreadsheet shows it, and is no item.
//! - **JSON Lines** ([`records`] without one): a record a line, its one
//!   cell the line's text, LF or CRLF ending it.
//!
//! - **JSON** ([`json`], chunk 6.4b3): `json.read`'s file form walks the
//!   document to the list `items_at:` names, an item a record.
//! - **gzip** ([`gzip`], chunk 6.4b3): a file unpacked as it is read, when
//!   the helper is given `max_unpacked_size:`.
//!
//! A record is whole only once what ends it has been read: the last in
//! a window that the file goes on past waits for the next window.

use jadpo_std::TextEncoding;

pub mod gzip;
pub mod json;

/// A file's text encoding, from the mark it starts with, or, with none,
/// the one its helper's `encoding:` declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// A legacy encoding `encoding:` declares (chunk L2b).
    Legacy(TextEncoding),
}

impl Encoding {
    /// As a fault names it: a legacy encoding by the WHATWG Encoding
    /// Standard's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le | Encoding::Utf16Be => "UTF-16",
            Encoding::Legacy(declared) => whatwg(declared).name(),
        }
    }
}

/// The WHATWG Encoding Standard's encoding a `TextEncoding` names, as
/// encoding_rs holds it.
pub fn whatwg(declared: TextEncoding) -> &'static encoding_rs::Encoding {
    match declared {
        TextEncoding::Windows1252 => encoding_rs::WINDOWS_1252,
        TextEncoding::Windows1250 => encoding_rs::WINDOWS_1250,
        TextEncoding::Windows1251 => encoding_rs::WINDOWS_1251,
        TextEncoding::Windows1253 => encoding_rs::WINDOWS_1253,
        TextEncoding::Windows1254 => encoding_rs::WINDOWS_1254,
        TextEncoding::Windows1255 => encoding_rs::WINDOWS_1255,
        TextEncoding::Windows1256 => encoding_rs::WINDOWS_1256,
        TextEncoding::Windows1257 => encoding_rs::WINDOWS_1257,
        TextEncoding::Windows1258 => encoding_rs::WINDOWS_1258,
        TextEncoding::Windows874 => encoding_rs::WINDOWS_874,
        TextEncoding::Iso885915 => encoding_rs::ISO_8859_15,
        TextEncoding::Macintosh => encoding_rs::MACINTOSH,
        TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
        TextEncoding::EucJp => encoding_rs::EUC_JP,
        TextEncoding::EucKr => encoding_rs::EUC_KR,
        TextEncoding::Gb18030 => encoding_rs::GB18030,
        TextEncoding::Big5 => encoding_rs::BIG5,
    }
}

/// The encoding a file is read in: its mark's, from [`opening`] (`start`
/// past the mark), or, with no mark, the one `declared`, else UTF-8. A
/// mark wins over what is declared, as the WHATWG Encoding Standard's
/// decode has a byte-order mark win over a label.
pub fn read_in(marked: Encoding, start: u64, declared: Option<TextEncoding>) -> Encoding {
    match (start, declared) {
        (0, Some(declared)) => Encoding::Legacy(declared),
        _ => marked,
    }
}

/// What a file's first bytes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Text in `encoding`, starting `start` bytes in, after its mark.
    Text { encoding: Encoding, start: u64 },
    /// gzip, by its magic number.
    Gzip,
}

/// How many of a file's first bytes [`opening`] reads.
pub const OPENING_BYTES: u64 = 3;

/// What `first`, a file's first bytes (all of them when it is shorter
/// than [`OPENING_BYTES`]), say it is.
pub fn opening(first: &[u8]) -> Opening {
    match first {
        [0x1f, 0x8b, ..] => Opening::Gzip,
        [0xef, 0xbb, 0xbf, ..] => Opening::Text {
            encoding: Encoding::Utf8,
            start: 3,
        },
        [0xff, 0xfe, ..] => Opening::Text {
            encoding: Encoding::Utf16Le,
            start: 2,
        },
        [0xfe, 0xff, ..] => Opening::Text {
            encoding: Encoding::Utf16Be,
            start: 2,
        },
        _ => Opening::Text {
            encoding: Encoding::Utf8,
            start: 0,
        },
    }
}

/// One record read: where the next begins in the file, the line it began
/// on and the line after it, and its cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub next: u64,
    pub line: u64,
    pub next_line: u64,
    pub cells: Vec<String>,
    /// An empty line: no cells at all, no quote.
    pub blank: bool,
}

/// Why reading stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It has as many records as it was asked for.
    Full,
    /// The window ended before the record in hand did, and the file goes
    /// on: read more.
    More,
    /// The file ended, every record in it read.
    End,
    /// The file can't be read on from here.
    Fault(RowFault),
}

/// What stops a run at the file's level (area 12, "Problems never stop a
/// run").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowFault {
    /// A quote opened on this line never closes.
    Unterminated { line: u64 },
    /// Bytes on this line aren't text in the file's encoding.
    NotText { line: u64, encoding: Encoding },
    /// A JSON document with no list where `items_at:` says, as it writes
    /// it (chunk 6.4b3).
    NoList(String),
    /// A JSON document read as a list that isn't one.
    NotList,
    /// What is on this line isn't JSON.
    NotJson { line: u64 },
    /// The document ends before its JSON does.
    Ended,
    /// An object on the way to the list names this member twice.
    Twice(String),
    /// The item beginning on this line is longer than a row may be.
    TooLong { line: u64 },
}

impl RowFault {
    /// Why the run stopped, as its row keeps it: never a value.
    pub fn why(&self) -> String {
        match self {
            RowFault::Unterminated { line } => {
                format!("its file has a quote opened on line {line} that never closes")
            }
            RowFault::NotText { line, encoding } => {
                format!("line {line} of its file isn't {} text", encoding.name())
            }
            RowFault::NoList(path) => format!("its file has no list at `{path}`"),
            RowFault::NotList => "its file isn't a JSON list".to_string(),
            RowFault::NotJson { line } => format!("line {line} of its file isn't JSON"),
            RowFault::Ended => "its file ends before its JSON does".to_string(),
            RowFault::Twice(name) => format!("its file names `{name}` twice"),
            RowFault::TooLong { line } => format!(
                "the item beginning on line {line} of its file is longer than {}",
                jadpo_std::files::shown_size(crate::batches::MAX_ROW_BYTES)
            ),
        }
    }
}

/// One character decoded, with its bytes.
enum Next {
    Char(char, usize),
    /// Two characters one sequence of bytes decodes to: Big5's four
    /// Hong Kong letters with a combining mark (chunk L2b). Neither is
    /// ever a delimiter, quote or line break.
    Two(char, char, usize),
    /// The window ends inside it.
    Partial,
    Invalid,
    /// The window ends here.
    Ended,
}

fn next(bytes: &[u8], at: usize, encoding: Encoding) -> Next {
    let Some(rest) = bytes.get(at..) else {
        return Next::Ended;
    };
    if rest.is_empty() {
        return Next::Ended;
    }
    let decoded = match encoding {
        Encoding::Utf8 => {
            let Some(&lead) = rest.first() else {
                return Next::Ended;
            };
            let width = match lead {
                0x00..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Next::Invalid,
            };
            let Some(held) = rest.get(..width) else {
                // A lead byte whose continuation the window hasn't reached,
                // unless what it has already isn't one.
                let partial_ok = rest.iter().skip(1).all(|byte| (0x80..=0xbf).contains(byte));
                return if partial_ok {
                    Next::Partial
                } else {
                    Next::Invalid
                };
            };
            match std::str::from_utf8(held)
                .ok()
                .and_then(|text| text.chars().next())
            {
                Some(c) => Next::Char(c, width),
                None => return Next::Invalid,
            }
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let unit = |pair: &[u8]| -> Option<u16> {
                let [a, b] = <[u8; 2]>::try_from(pair).ok()?;
                Some(match encoding {
                    Encoding::Utf16Le => u16::from_le_bytes([a, b]),
                    _ => u16::from_be_bytes([a, b]),
                })
            };
            let Some(first) = rest.get(..2).and_then(unit) else {
                return Next::Partial;
            };
            if (0xd800..0xdc00).contains(&first) {
                let Some(second) = rest.get(2..4).and_then(unit) else {
                    return Next::Partial;
                };
                match char::decode_utf16([first, second]).next() {
                    Some(Ok(c)) => Next::Char(c, 4),
                    _ => return Next::Invalid,
                }
            } else {
                match char::decode_utf16([first]).next() {
                    Some(Ok(c)) => Next::Char(c, 2),
                    _ => return Next::Invalid,
                }
            }
        }
        Encoding::Legacy(declared) => legacy(rest, whatwg(declared)),
    };
    match decoded {
        // A NUL is no text's.
        Next::Char('\0', _) | Next::Two('\0', _, _) | Next::Two(_, '\0', _) => Next::Invalid,
        other => other,
    }
}

/// The most bytes one character takes in a legacy encoding: gb18030's
/// four.
const LEGACY_WIDEST: usize = 4;

/// One character of `rest` in `encoding`, a byte at a time through a
/// decoder that never replaces: what it can't map is invalid, and a
/// sequence the window cuts waits for the next. Every encoding
/// [`whatwg`] gives is stateless, so a character decodes alone.
fn legacy(rest: &[u8], encoding: &'static encoding_rs::Encoding) -> Next {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    // Two characters at most, of four UTF-8 bytes each.
    let mut out = [0u8; 8];
    for width in 1..=rest.len().min(LEGACY_WIDEST) {
        let Some(byte) = rest.get(width - 1..width) else {
            return Next::Partial;
        };
        let (result, _, written) =
            decoder.decode_to_utf8_without_replacement(byte, &mut out, false);
        match result {
            encoding_rs::DecoderResult::InputEmpty if written == 0 => continue,
            encoding_rs::DecoderResult::InputEmpty => {
                let text = out
                    .get(..written)
                    .and_then(|held| std::str::from_utf8(held).ok());
                let mut chars = text.into_iter().flat_map(str::chars);
                return match (chars.next(), chars.next(), chars.next()) {
                    (Some(c), None, _) => Next::Char(c, width),
                    (Some(c), Some(d), None) => Next::Two(c, d, width),
                    _ => Next::Invalid,
                };
            }
            encoding_rs::DecoderResult::Malformed(..) | encoding_rs::DecoderResult::OutputFull => {
                return Next::Invalid;
            }
        }
    }
    if rest.len() < LEGACY_WIDEST {
        Next::Partial
    } else {
        Next::Invalid
    }
}

/// At most `most` records from `bytes`, the file's bytes from offset
/// `from`, the first beginning on line `line`; `delimiter` the byte
/// between a CSV or TSV row's cells, or `None` for JSON Lines' lines.
/// `ends` says the window reaches the file's end. With the records read,
/// why it stopped.
pub fn records(
    bytes: &[u8],
    from: u64,
    line: u64,
    encoding: Encoding,
    delimiter: Option<u8>,
    ends: bool,
    most: usize,
) -> (Vec<Record>, Stop) {
    let mut out = Vec::new();
    let mut at = 0usize;
    let mut line = line;
    loop {
        if out.len() >= most {
            return (out, Stop::Full);
        }
        if at >= bytes.len() {
            return (out, if ends { Stop::End } else { Stop::More });
        }
        match record(bytes, at, line, encoding, delimiter, ends) {
            Read::Record {
                end,
                next_line,
                cells,
                blank,
            } => {
                out.push(Record {
                    next: from + end as u64,
                    line,
                    next_line,
                    cells,
                    blank,
                });
                at = end;
                line = next_line;
            }
            Read::More => return (out, Stop::More),
            Read::Fault(fault) => return (out, Stop::Fault(fault)),
        }
    }
}

enum Read {
    Record {
        end: usize,
        next_line: u64,
        cells: Vec<String>,
        blank: bool,
    },
    More,
    Fault(RowFault),
}

/// One record from `at`, which begins on `line`.
fn record(
    bytes: &[u8],
    mut at: usize,
    line: u64,
    encoding: Encoding,
    delimiter: Option<u8>,
    ends: bool,
) -> Read {
    let mut cells: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoting = false;
    let mut quoted = false;
    let mut opened_on = line;
    let mut on = line;
    let not_text = |on: u64| Read::Fault(RowFault::NotText { line: on, encoding });
    loop {
        let (c, width) = match next(bytes, at, encoding) {
            Next::Char(c, width) => (c, width),
            // Neither is a delimiter, a quote or a line break.
            Next::Two(c, d, width) => {
                cell.push(c);
                cell.push(d);
                at += width;
                continue;
            }
            Next::Invalid => return not_text(on),
            Next::Partial if ends => return not_text(on),
            Next::Partial => return Read::More,
            Next::Ended if !ends => return Read::More,
            Next::Ended if quoting => {
                return Read::Fault(RowFault::Unterminated { line: opened_on });
            }
            Next::Ended => {
                let blank = cells.is_empty() && cell.is_empty() && !quoted;
                cells.push(cell);
                return Read::Record {
                    end: at,
                    next_line: on,
                    cells,
                    blank,
                };
            }
        };
        if quoting {
            if c == '"' {
                match next(bytes, at + width, encoding) {
                    Next::Char('"', second) => {
                        cell.push('"');
                        at += width + second;
                    }
                    Next::Partial | Next::Ended if !ends => return Read::More,
                    _ => {
                        quoting = false;
                        at += width;
                    }
                }
                continue;
            }
            if c == '\n' {
                on += 1;
            }
            cell.push(c);
            at += width;
            continue;
        }
        let ending = |on: u64, end: usize, mut cells: Vec<String>, cell: String| {
            let blank = cells.is_empty() && cell.is_empty() && !quoted;
            cells.push(cell);
            Read::Record {
                end,
                next_line: on + 1,
                cells,
                blank,
            }
        };
        match c {
            '\n' => return ending(on, at + width, cells, cell),
            '\r' => match next(bytes, at + width, encoding) {
                Next::Char('\n', second) => {
                    return ending(on, at + width + second, cells, cell);
                }
                Next::Partial | Next::Ended if !ends => return Read::More,
                _ => return ending(on, at + width, cells, cell),
            },
            '"' if delimiter.is_some() && cell.is_empty() && !quoted => {
                quoting = true;
                quoted = true;
                opened_on = on;
                at += width;
            }
            c if delimiter.is_some_and(|d| c.is_ascii() && c as u32 == u32::from(d)) => {
                cells.push(std::mem::take(&mut cell));
                quoted = false;
                at += width;
            }
            c => {
                cell.push(c);
                at += width;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn csv(text: &[u8], ends: bool, most: usize) -> (Vec<Record>, Stop) {
        records(text, 0, 1, Encoding::Utf8, Some(b','), ends, most)
    }

    fn cells(records: &[Record]) -> Vec<Vec<&str>> {
        records
            .iter()
            .map(|record| record.cells.iter().map(String::as_str).collect())
            .collect()
    }

    #[test]
    fn quoted_cells_hold_the_delimiter_line_breaks_and_quotes() {
        let text = b"a,\"b, c\",\"d\r\ne\"\r\n\"say \"\"hi\"\"\",,f\n\nlast";
        let (read, stop) = csv(text, true, 10);
        assert_eq!(stop, Stop::End);
        assert_eq!(
            cells(&read),
            [
                vec!["a", "b, c", "d\r\ne"],
                vec!["say \"hi\"", "", "f"],
                vec![""],
                vec!["last"],
            ]
        );
        assert_eq!(
            read.iter()
                .map(|r| (r.line, r.next_line, r.blank))
                .collect::<Vec<_>>(),
            [(1, 3, false), (3, 4, false), (4, 5, true), (5, 5, false)]
        );
        assert_eq!(read.last().map(|r| r.next), Some(text.len() as u64));
        // A quoted empty cell is no blank line.
        let (quoted, _) = csv(b"\"\"\n", true, 10);
        assert!(!quoted[0].blank);
    }

    #[test]
    fn a_record_the_window_cuts_waits_for_the_next() {
        let text = b"a,b\nc,\"d\ne\"\nf";
        for cut in 0..text.len() {
            let (read, stop) = csv(&text[..cut], false, 10);
            let whole = read.last().map_or(0, |r| r.next as usize);
            assert!(whole <= cut, "{cut}");
            assert_eq!(stop, Stop::More, "{cut}");
            // What it read is what the whole file reads, up to there.
            let (all, _) = csv(text, true, 10);
            assert_eq!(cells(&read), cells(&all[..read.len()]), "{cut}");
        }
        // CRLF split across windows.
        let (read, stop) = csv(b"a\r", false, 10);
        assert!(read.is_empty() && stop == Stop::More);
        let (read, stop) = csv(b"a,b\nc", true, 1);
        assert_eq!((read.len(), stop), (1, Stop::Full));
    }

    #[test]
    fn a_quote_that_never_closes_and_bytes_that_arent_text_stop_the_run() {
        let (read, stop) = csv(b"a\n\"b\nc\nd", true, 10);
        assert_eq!(cells(&read), [vec!["a"]]);
        assert_eq!(stop, Stop::Fault(RowFault::Unterminated { line: 2 }));
        let (read, stop) = csv(b"a\nb\xff\n", true, 10);
        assert_eq!(read.len(), 1);
        assert_eq!(
            stop,
            Stop::Fault(RowFault::NotText {
                line: 2,
                encoding: Encoding::Utf8
            })
        );
        assert_eq!(
            csv(b"a\0b\n", true, 10).1,
            Stop::Fault(RowFault::NotText {
                line: 1,
                encoding: Encoding::Utf8
            })
        );
        // A character the window cuts is waited for; one the file cuts
        // isn't text.
        let cafe = "café\n".as_bytes();
        assert_eq!(csv(&cafe[..4], false, 10).1, Stop::More);
        assert!(matches!(csv(&cafe[..4], true, 10).1, Stop::Fault(_)));
        assert_eq!(
            RowFault::Unterminated { line: 3 }.why(),
            "its file has a quote opened on line 3 that never closes"
        );
    }

    #[test]
    fn utf16_with_its_mark_and_json_lines_are_read() {
        let text = "a,b\r\nc,☕\r\n";
        let mut little = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            little.extend_from_slice(&unit.to_le_bytes());
        }
        let Opening::Text { encoding, start } = opening(&little) else {
            panic!("text");
        };
        assert_eq!((encoding, start), (Encoding::Utf16Le, 2));
        let (read, stop) = records(&little[2..], 2, 1, encoding, Some(b','), true, 10);
        assert_eq!(stop, Stop::End);
        assert_eq!(cells(&read), [vec!["a", "b"], vec!["c", "☕"]]);
        assert_eq!(read[0].next, 2 + 10);
        assert_eq!(opening(&[0x1f, 0x8b, 0x08]), Opening::Gzip);
        assert_eq!(
            opening(b"\xef\xbb\xbfa"),
            Opening::Text {
                encoding: Encoding::Utf8,
                start: 3
            }
        );
        let (lines, stop) = records(
            b"{\"a\": \"x,\\\"y\"}\r\n\n[1]",
            0,
            1,
            Encoding::Utf8,
            None,
            true,
            10,
        );
        assert_eq!(stop, Stop::End);
        assert_eq!(
            cells(&lines),
            [vec!["{\"a\": \"x,\\\"y\"}"], vec![""], vec!["[1]"]]
        );
        assert!(lines[1].blank);
        assert_eq!(lines[2].line, 3);
    }

    fn legacy(declared: TextEncoding, text: &[u8], ends: bool) -> (Vec<Record>, Stop) {
        records(text, 0, 1, Encoding::Legacy(declared), Some(b','), ends, 10)
    }

    /// A declared legacy encoding is decoded by the WHATWG Encoding
    /// Standard's index for it (chunk L2b): windows-1252's euro sign and
    /// accents, Shift_JIS's two-byte kanji, gb18030's four-byte form and
    /// Big5's letter with its combining mark, each as the standard's
    /// index-*.txt and its decoders' steps give them.
    #[test]
    fn a_declared_legacy_encoding_is_read_by_the_standards_index() {
        let (read, stop) = legacy(
            TextEncoding::Windows1252,
            b"Product,Price\r\nCr\xe8me br\xfbl\xe9e,\x803.50\r\n\"\x93Pain\x94, frais\",2\r\n",
            true,
        );
        assert_eq!(stop, Stop::End);
        assert_eq!(
            cells(&read),
            [
                vec!["Product", "Price"],
                vec!["Crème brûlée", "€3.50"],
                vec!["“Pain”, frais", "2"],
            ]
        );
        // A byte offset a run resumes from is the file's, one byte a
        // character.
        assert_eq!(read[1].next, 15 + 20);
        // 0x81 is windows-1252's U+0081 in the standard's index.
        assert_eq!(
            cells(&legacy(TextEncoding::Windows1252, b"a\x81", true).0),
            [vec!["a\u{81}"]]
        );
        let (read, _) = legacy(TextEncoding::ShiftJis, b"\x93\xfa\x96\x7b,\xb1\n", true);
        assert_eq!(cells(&read), [vec!["日本", "ｱ"]]);
        let (read, _) = legacy(TextEncoding::Gb18030, b"\x81\x30\x84\x36,\xa2\xe3\n", true);
        assert_eq!(cells(&read), [vec!["¥", "€"]]);
        let (read, _) = legacy(TextEncoding::Big5, b"\x88\x62\"x\",\"\x88\x62\"\n", true);
        assert_eq!(cells(&read), [vec!["Ê\u{304}\"x\"", "Ê\u{304}"]]);
        assert_eq!(Encoding::Legacy(TextEncoding::ShiftJis).name(), "Shift_JIS");
    }

    /// A character a window cuts waits for the next window; one the file
    /// cuts, a byte the encoding doesn't map, a lead byte whose trail
    /// isn't one, and a NUL aren't text, named by their line and the
    /// encoding's name (chunk L2b).
    #[test]
    fn bytes_a_declared_encoding_doesnt_map_stop_the_run() {
        let text = b"a,\x93\xfa\n\x96\x7b,b\n";
        let (all, _) = legacy(TextEncoding::ShiftJis, text, true);
        for cut in 0..text.len() {
            let (read, stop) = legacy(TextEncoding::ShiftJis, &text[..cut], false);
            assert_eq!(stop, Stop::More, "{cut}");
            assert_eq!(cells(&read), cells(&all[..read.len()]), "{cut}");
        }
        let not_text = |line: u64, declared: TextEncoding| {
            Stop::Fault(RowFault::NotText {
                line,
                encoding: Encoding::Legacy(declared),
            })
        };
        assert_eq!(
            legacy(TextEncoding::ShiftJis, b"a\n\x93", true).1,
            not_text(2, TextEncoding::ShiftJis)
        );
        // 0xAA has no code point in windows-1253's index.
        assert_eq!(
            legacy(TextEncoding::Windows1253, b"a\nb\n\xaa\n", true).1,
            not_text(3, TextEncoding::Windows1253)
        );
        // Shift_JIS's 0xA0 is no character, and 0x82 needs a trail byte,
        // which a comma isn't.
        assert_eq!(
            legacy(TextEncoding::ShiftJis, b"\xa0", true).1,
            not_text(1, TextEncoding::ShiftJis)
        );
        assert_eq!(
            legacy(TextEncoding::ShiftJis, b"\x82,", true).1,
            not_text(1, TextEncoding::ShiftJis)
        );
        assert_eq!(
            legacy(TextEncoding::Windows1252, b"a\0", true).1,
            not_text(1, TextEncoding::Windows1252)
        );
        assert_eq!(
            RowFault::NotText {
                line: 3,
                encoding: Encoding::Legacy(TextEncoding::Windows1253)
            }
            .why(),
            "line 3 of its file isn't windows-1253 text"
        );
    }

    /// With no byte-order mark a file is in the encoding declared; a mark,
    /// UTF-8's or UTF-16's, wins over it, as the standard's decode has it.
    #[test]
    fn a_byte_order_mark_wins_over_the_declared_encoding() {
        let declared = Some(TextEncoding::Windows1252);
        let Opening::Text { encoding, start } = opening(b"a,b") else {
            panic!("text");
        };
        assert_eq!(
            read_in(encoding, start, declared),
            Encoding::Legacy(TextEncoding::Windows1252)
        );
        assert_eq!(read_in(encoding, start, None), Encoding::Utf8);
        for (first, marked) in [
            (&b"\xef\xbb\xbfa"[..], Encoding::Utf8),
            (&b"\xff\xfea\0"[..], Encoding::Utf16Le),
            (&b"\xfe\xff\0a"[..], Encoding::Utf16Be),
        ] {
            let Opening::Text { encoding, start } = opening(first) else {
                panic!("text");
            };
            assert_eq!(read_in(encoding, start, declared), marked);
        }
    }
}
