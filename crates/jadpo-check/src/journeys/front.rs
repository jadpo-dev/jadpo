//! What makes a page of words a front page (area 22, "A front page"): a
//! picture of the app's own at its top, and sections that have a picture
//! beside their words, a few records one of the app's routes lists, and
//! links. The pictures are files in the domain's `pictures/` folder.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project, SITE_ICON, is_picture, picture_bytes};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::general::{Link, Listing};
use super::{LOAD, Reader, pages_in, params};
use crate::routes::RouteModel;
use crate::tree;
use crate::types::Ty;

/// The most bytes a picture may be: more keeps someone on a phone waiting,
/// and every deployable holds each one.
pub const PICTURE_LIMIT: usize = 1_000_000;

/// A picture of the app's own, by the paths of its files.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub file: String,
    /// The one a narrow screen is shown in its place.
    pub phone: Option<String>,
}

/// One part of a page of words.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Section {
    /// What its words are under.
    pub name: String,
    pub picture: Option<Picture>,
    /// The route that lists its records, as `jadpo routes` prints it, and
    /// what is shown of each.
    pub list: Option<(String, Listing)>,
    pub links: Vec<Link>,
    /// Whether what it lists is one row that slides.
    pub row: bool,
}

/// What the start of a picture's file says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawing {
    pub media: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Reads what `bytes` are a picture of: a PNG, a JPEG or a WebP, which are
/// what every browser shows; `None` for anything else.
pub fn drawing(bytes: &[u8]) -> Option<Drawing> {
    let (media, width, height) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let size = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        (bytes.get(12..16)? == b"IHDR").then_some(())?;
        ("image/png", size(16)?, size(20)?)
    } else if bytes.starts_with(b"\xff\xd8") {
        let (width, height) = jpeg(bytes)?;
        ("image/jpeg", width, height)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        let (width, height) = webp(bytes)?;
        ("image/webp", width, height)
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some(Drawing {
        media,
        width,
        height,
    })
}

/// A JPEG's size, from the first of its parts that says one.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let two = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let mut at = 2;
    loop {
        (*bytes.get(at)? == 0xff).then_some(())?;
        let kind = *bytes.get(at + 1)?;
        match kind {
            // Any number of these fill the space before a part.
            0xff => at += 1,
            0x01 | 0xd0..=0xd7 => at += 2,
            0xc0..=0xcf if !matches!(kind, 0xc4 | 0xc8 | 0xcc) => {
                return Some((two(at + 7)?.into(), two(at + 5)?.into()));
            }
            // Its own picture, or its end, before any size.
            0xd9 | 0xda => return None,
            _ => at += 2 + usize::from(two(at + 2)?),
        }
    }
}

/// A WebP's size, however it is packed.
fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    let byte = |at: usize| bytes.get(at).copied().map(u32::from);
    match bytes.get(12..16)? {
        b"VP8X" => {
            let size = |at| Some((byte(at)? | byte(at + 1)? << 8 | byte(at + 2)? << 16) + 1);
            Some((size(24)?, size(27)?))
        }
        b"VP8L" if byte(20)? == 0x2f => {
            let packed = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
            Some(((packed & 0x3fff) + 1, (packed >> 14 & 0x3fff) + 1))
        }
        b"VP8 " if bytes.get(23..26)? == b"\x9d\x01\x2a" => {
            let size = |at| Some((byte(at)? | byte(at + 1)? << 8) & 0x3fff);
            Some((size(26)?, size(28)?))
        }
        _ => None,
    }
}

/// The bytes of the picture at `path`.
pub fn picture(db: &dyn Db, project: Project, path: &str) -> Option<Vec<u8>> {
    let mut records = project.records(db).iter();
    let record = records.find(|record| record.path == path)?;
    record.text.as_ref().ok().map(|text| picture_bytes(text))
}

/// The app's pictures that no page shows, by path.
pub fn unused_pictures(db: &dyn Db, project: Project) -> Vec<&String> {
    let mut pictures = project
        .records(db)
        .iter()
        .map(|record| &record.path)
        .filter(|path| is_picture(path) && *path != SITE_ICON)
        .peekable();
    if pictures.peek().is_none() {
        return Vec::new();
    }
    let used: BTreeSet<&String> = project
        .files(db)
        .iter()
        .flat_map(|file| pages_in(db, project, *file))
        .flat_map(|read| &read.pictures)
        .collect();
    pictures.filter(|path| !used.contains(path)).collect()
}

impl<'a> Reader<'a> {
    /// `picture: "hills.webp"`, or `picture: { file: "hills.webp" phone:
    /// "hills_tall.webp" }`.
    pub(super) fn picture(&mut self, member: &ast::Member, key: Span) -> Option<Picture> {
        let Some(block) = member.block() else {
            let file = self.picture_file("picture", member, key)?;
            return Some(Picture { file, phone: None });
        };
        let (mut file, mut phone, mut whole) = (None, None, true);
        for (what, entry, at) in self.items(Some(block), "a picture", &["file", "phone"], &[]) {
            let named = self.picture_file(what, &entry, at);
            whole &= named.is_some();
            match what {
                "file" => file = named,
                _ => phone = named,
            }
        }
        if file.is_none() && whole {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`picture:` has no `file:`",
                (key, "no picture"),
                "`file:` is the picture, and `phone:` one shown in its place on a narrow screen.",
                "Add `file: \"<name>.webp\"`",
            );
        }
        Some(Picture { file: file?, phone })
    }

    /// The path of the picture `member` names.
    fn picture_file(&mut self, item: &str, member: &ast::Member, key: Span) -> Option<String> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let folder = match self.path.split('/').collect::<Vec<_>>().as_slice() {
            ["domains", domain, ..] => format!("domains/{domain}/pictures/"),
            _ => return None,
        };
        let Some(name) = value.as_ref().and_then(crate::emails::literal_text) else {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{item}:` doesn't name a picture"),
                (span, "not a file's name in quotes"),
                "A page's own picture is a file in its domain's `pictures/` folder, named as the file is.",
                format!("Write `{item}: \"<name>.webp\"`"),
            );
            return None;
        };
        let path = format!("{folder}{name}");
        let records = self.project.records(self.db);
        let Some(record) = records
            .iter()
            .find(|record| record.path == path && is_picture(&path))
        else {
            let held: Vec<&str> = records
                .iter()
                .filter(|record| is_picture(&record.path))
                .filter_map(|record| record.path.strip_prefix(&folder))
                .collect();
            let near = nearest(&name, held.iter().copied());
            let problem = Diagnostic::new(
                &rule::PAGE_PART_INVALID,
                format!("`{folder}` holds no `{name}`"),
            )
            .at(span.clone(), "no such picture")
            .reason("A page's own picture is a PNG, JPEG or WebP file in its domain's `pictures/` folder.");
            self.out.push(match near {
                Some(near) => problem
                    .next(format!("Use `\"{near}\"` instead"))
                    .edit(span, format!("\"{near}\"")),
                None => problem.next(format!(
                    "Put the picture at `{folder}<name>.webp`, and name it here"
                )),
            });
            return None;
        };
        self.pictures.push(path.clone());
        let bytes = match &record.text {
            Ok(text) => picture_bytes(text),
            Err(_) => Vec::new(),
        };
        if drawing(&bytes).is_none() {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{name}` isn't a picture a browser shows"),
                (span, "not a PNG, JPEG or WebP"),
                "What a file is comes from what is in it, whatever its name ends in.",
                "Save it again as a WebP, a JPEG or a PNG",
            );
            return None;
        }
        if bytes.len() > PICTURE_LIMIT {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{name}` is {} KB, and a page's picture is at most 1,000 KB", bytes.len() / 1000),
                (span, "too large"),
                "The whole file is sent to everyone who opens the page, and someone on a phone would wait for it.",
                "Make it smaller: 2,000 pixels wide is enough for a desktop, and a WebP is the smallest",
            );
            return None;
        }
        Some(path)
    }

    /// `sections:`: names alone, or a block that says what else each has.
    pub(super) fn sections(&mut self, member: &ast::Member) -> Vec<Section> {
        let mut out: Vec<Section> = Vec::new();
        let plain = |name: String| Section {
            name,
            picture: None,
            list: None,
            row: false,
            links: Vec::new(),
        };
        if let Some(block) = member.block() {
            for (name, entry) in tree::members(Some(block)) {
                let Some(text) = tree::name_text(&name) else {
                    continue;
                };
                let span = self.span(&name);
                if self.listed_twice(&out, &text, span.clone()) {
                    continue;
                }
                let mut section = plain(text);
                self.section(&entry, span, &mut section);
                out.push(section);
            }
            return out;
        }
        let Some(Expr::ListExpr(list)) = member.value() else {
            let span = self.span(member);
            self.report(
                &rule::PAGE_PART_INVALID,
                "`sections:` doesn't list the page's sections",
                (span, "not a list of names"),
                "Each section has a name, and its heading and text are under that name in the language files.",
                "Write `sections: [<name>]`",
            );
            return out;
        };
        for name in list.exprs() {
            let written = tree::written(name.syntax());
            let span = self.span(&name);
            if !matches!(name, Expr::NameRef(_)) {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{written}` doesn't name a section"),
                    (span, "not a name"),
                    "A section's heading and text are in the language files, under its name.",
                    "Write a name, such as `sending`",
                );
            } else if !self.listed_twice(&out, &written, span) {
                out.push(plain(written));
            }
        }
        out
    }

    fn listed_twice(&mut self, held: &[Section], name: &str, span: Span) -> bool {
        let twice = held.iter().any(|section| section.name == name);
        if twice {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("The section `{name}` is listed twice"),
                (span, "listed again"),
                "Its words would be on the page twice.",
                format!("Remove one `{name}`"),
            );
        }
        twice
    }

    /// `story: { picture: "wheel.webp" links: { } }`, or
    /// `picked: { load: GET /api/pots each: { } }`.
    fn section(&mut self, member: &ast::Member, at: Span, section: &mut Section) {
        let items = self.items(
            member.block(),
            "a section",
            &["picture", "load", "each", "layout", "links"],
            &[],
        );
        let get = |item: &str| {
            let mut items = items.iter();
            items
                .find(|(held, _, _)| *held == item)
                .map(|(_, member, span)| (member, span.clone()))
        };
        if let Some((member, key)) = get("picture") {
            section.picture = self.picture(member, key);
        }
        if let Some((member, _)) = get("links") {
            section.links = self.links(member, false, None);
        }
        if let Some((member, key)) = get("layout") {
            section.row = self.section_layout(member, key, get("load").is_some());
        }
        let name = &section.name;
        match (get("load"), get("each")) {
            (Some((load, key)), each) => {
                if get("picture").is_some() {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        format!("The section `{name}` has a list and a picture"),
                        (at, "one or the other"),
                        "A picture goes beside a few words, and a list takes the width of the page.",
                        "Put one of them in a section of its own",
                    );
                    return;
                }
                section.list = self.section_list(load, key, each);
            }
            (None, Some((_, span))) => self.report(
                &rule::PAGE_PART_INVALID,
                format!("`each:` is about a list's rows, and the section `{name}` loads none"),
                (span, "no rows"),
                "`each:` says what a row of a list opens and shows.",
                "Add `load:` with the `GET` route that lists them",
            ),
            (None, None) => {}
        }
    }

    /// Whether a section's records are in one row that slides.
    fn section_layout(&mut self, member: &ast::Member, key: Span, listed: bool) -> bool {
        let written = member.value().map(|value| tree::written(value.syntax()));
        let row = written.as_deref() == Some("Layout.row");
        if !row || !listed {
            self.report(
                &rule::PAGE_PART_INVALID,
                match row {
                    true => "`Layout.row` is for a list, and this section has none",
                    false => "`layout:` in a section is `Layout.row`",
                },
                (key, if row { "no rows to lay out" } else { "not a section's layout" }),
                "A section's records are three or four across. `Layout.row` puts them in one row, which slides sideways.",
                match row {
                    true => "Add `load:` with the `GET` route that lists them, or remove `layout:`",
                    false => "Write `layout: Layout.row`, or put `layout:` on the page itself",
                },
            );
        }
        row && listed
    }

    /// The records a section shows a few of.
    fn section_list(
        &mut self,
        load: &ast::Member,
        key: Span,
        each: Option<(&ast::Member, Span)>,
    ) -> Option<(String, Listing)> {
        let at = load
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route): (String, &'a RouteModel) = self.route(load, key, &LOAD)?;
        if let Some(needs) = params(&route.segments).first() {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `load:` its `{{{needs}}}`"),
                (at, "needs a value"),
                "A front page is the same page for everyone, so its address names no record to list things of.",
                "Name a route with no placeholder",
            );
            return None;
        }
        let item = match &route.output {
            Some(Ty::List(item)) => item.as_ref(),
            Some(Ty::Opaque(name, args)) if name == "Page" && args.len() == 1 => &args[0],
            _ => &Ty::Error,
        };
        let Ty::Named(item) = item else {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{label}` doesn't return a list"),
                (at, "nothing to show a few of"),
                "A section shows the records a route lists, as many as it returns.",
                "Name a route whose `output:` is a `List` or a `Page` of an `Output`",
            );
            return None;
        };
        let before = self.out.len();
        self.find_by(None, route, at);
        if let Some((member, _)) = &each {
            // Buttons are for the page that is about them.
            self.items(
                member.block(),
                "a list's `each:` in a section",
                &["goes_to", "chosen", "photo", "price", "show"],
                &[],
            );
        }
        if self.out.len() > before {
            return None;
        }
        Some((label, self.each(each, None, item, (&[], None, false))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pictures_size_is_read_from_its_start() {
        let read = |bytes: &[u8]| drawing(bytes).map(|held| (held.media, held.width, held.height));
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x01\0\0\0\0\x05\x08\x02\0\0\0";
        assert_eq!(read(png), Some(("image/png", 256, 5)));
        // A part before the one that says the size, then filling.
        let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xff\xc2\0\x11\x08\0\x03\x01\x02\x03";
        assert_eq!(read(jpeg), Some(("image/jpeg", 258, 3)));
        let extended = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x07\x01\0\x02\0\0";
        assert_eq!(read(extended), Some(("image/webp", 264, 3)));
        let lossless = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f\x07\x80\0\0";
        assert_eq!(read(lossless), Some(("image/webp", 8, 3)));
        let lossy = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x08\x40\x03\0";
        assert_eq!(read(lossy), Some(("image/webp", 8, 3)));
        // Cut short at any point, it is nothing rather than a fault.
        for whole in [&png[..], jpeg, extended, lossless, lossy] {
            for end in 0..whole.len().min(17) {
                assert_eq!(read(&whole[..end]), None);
            }
        }
        for other in [&b"<svg/>"[..], b"GIF89a", b""] {
            assert_eq!(read(other), None);
        }
    }
}
