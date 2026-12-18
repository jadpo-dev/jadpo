//! A webhook's reply written as XML (area 11, "Replies in XML"; chunk
//! L2d), driven by the same codecs that write it as the package's JSON, so
//! every spelling, built-in encoding and `none` left out is the same.
//!
//! - The document is the XML declaration and one root element, named by
//!   the plan; nothing else: no document type, no entity declarations, no
//!   comments, no processing instructions and no whitespace between
//!   elements.
//! - An object's or a variant's fields, in declared order, are its
//!   element's content: a single value an attribute named by the field's
//!   spelling, the field marked `Wire.xml_text` the element's text, an
//!   object a child element named by the field's spelling, an enum any of
//!   whose variants carries fields a child element named by the variant's
//!   spelling (empty for a variant without fields), and a list or a set one
//!   child element per item, named by the field's spelling (a single value
//!   its text) or by an enum's variant.
//! - Every value is escaped: in text `&`, `<` and `>`, and a carriage
//!   return as a character reference, which a reader would otherwise turn
//!   into a line feed; in an attribute also `"`, a tab and a line feed. A
//!   character XML 1.0 can't carry at all (a control character other than
//!   tab, line feed and carriage return, U+FFFE or U+FFFF) is refused,
//!   never dropped or replaced, as is a name that isn't an XML name, which
//!   the checker refuses first.
//!
//! Nothing in Jadpo reads XML: the providers whose replies are XML send
//! their webhooks as forms.

use jadpo_std::http::{Codec, CodecId, WireCoding};
use jadpo_std::provider::{WireEncoding, XML_DECLARATION, xml_name};

use super::Codecs;
use crate::Value;

/// Where a value of a codec goes inside its element.
enum Place {
    /// One value: an attribute, or a list's item's element's text.
    Single,
    /// The element's own text (`Wire.xml_text`).
    Text,
    /// An object: a child element named by its field's spelling.
    Element,
    /// An enum carrying fields: a child element named by its variant.
    Variant,
    /// A list or a set of the codec's items.
    Items(CodecId),
}

impl Codecs<'_> {
    /// `value`, of codec `id`'s object type, as an XML document whose root
    /// element is `root`; the rule broken when it can't be written.
    pub fn write_xml(
        &self,
        id: CodecId,
        root: &str,
        value: &Value,
    ) -> Result<String, &'static str> {
        let mut out = String::from(XML_DECLARATION);
        self.xml_element(id, root, value, &mut out)?;
        Ok(out)
    }

    fn place(&self, id: CodecId) -> Result<Place, &'static str> {
        Ok(match self.codec(id).ok_or("type")? {
            Codec::Nullable(inner) => return self.place(*inner),
            Codec::Wired {
                coding:
                    WireCoding::Encoding {
                        encoding: WireEncoding::XmlText,
                        ..
                    },
                ..
            } => Place::Text,
            Codec::Wired {
                coding: WireCoding::Encoding { .. },
                ..
            }
            | Codec::Scalar { .. }
            | Codec::Standard { .. }
            | Codec::Float => Place::Single,
            Codec::Enum { variants, .. } if variants.iter().all(|v| v.fields.is_none()) => {
                Place::Single
            }
            Codec::Enum { .. } => Place::Variant,
            Codec::Object { .. } => Place::Element,
            Codec::List { item, .. } | Codec::Set { item, .. } => Place::Items(*item),
            _ => return Err("type"),
        })
    }

    /// A value of an object codec as the element `name`.
    fn xml_element(
        &self,
        id: CodecId,
        name: &str,
        value: &Value,
        out: &mut String,
    ) -> Result<(), &'static str> {
        match (self.codec(id), value) {
            (Some(Codec::Nullable(inner)), _) => self.xml_element(*inner, name, value, out),
            (Some(Codec::Object { fields, shape, .. }), Value::Record(record)) => {
                let shape = self.shapes.get(shape.0 as usize);
                let members = record.fields.iter().zip(fields).enumerate().map(
                    |(at, ((field, held), codec))| {
                        let spelled = shape.and_then(|shape| shape.json_name(at));
                        (spelled.unwrap_or(field).to_string(), *codec, held)
                    },
                );
                self.xml_content(name, members, out)
            }
            _ => Err("type"),
        }
    }

    /// A value of an enum codec carrying fields as the element its
    /// variant's spelling names.
    fn xml_variant(
        &self,
        id: CodecId,
        value: &Value,
        out: &mut String,
    ) -> Result<(), &'static str> {
        let (Some(Codec::Enum { variants, .. }), Value::Variant(variant)) = (self.codec(id), value)
        else {
            return match self.codec(id) {
                Some(Codec::Nullable(inner)) => self.xml_variant(*inner, value, out),
                _ => Err("type"),
            };
        };
        let found = variants
            .iter()
            .find(|v| v.name == *variant.name)
            .ok_or("variant")?;
        match &found.fields {
            None => self.xml_content(&found.wire, std::iter::empty(), out),
            Some((shape, codecs)) => {
                let shape = self.shapes.get(shape.0 as usize);
                let members = variant.fields.iter().zip(codecs).enumerate().map(
                    |(at, ((field, held), codec))| {
                        let spelled = shape.and_then(|shape| shape.json_name(at));
                        (spelled.unwrap_or(field).to_string(), *codec, held)
                    },
                );
                self.xml_content(&found.wire, members, out)
            }
        }
    }

    /// The element `name` holding `members`, each its spelling, its codec
    /// and its value.
    fn xml_content<'v>(
        &self,
        name: &str,
        members: impl Iterator<Item = (String, CodecId, &'v Value)>,
        out: &mut String,
    ) -> Result<(), &'static str> {
        if !xml_name(name) {
            return Err("xml_name");
        }
        let mut attributes = String::new();
        let mut text: Option<String> = None;
        let mut children = String::new();
        for (spelled, codec, held) in members {
            if matches!(held, Value::None | Value::Unit) {
                continue;
            }
            match self.place(codec)? {
                Place::Single => {
                    let Some(written) = self.xml_single(codec, held)? else {
                        continue;
                    };
                    if !xml_name(&spelled) {
                        return Err("xml_name");
                    }
                    attributes.push(' ');
                    attributes.push_str(&spelled);
                    attributes.push_str("=\"");
                    escape(&written, true, &mut attributes)?;
                    attributes.push('"');
                }
                Place::Text => {
                    if text.is_some() {
                        return Err("type");
                    }
                    text = self.xml_single(codec, held)?;
                }
                Place::Element => self.xml_element(codec, &spelled, held, &mut children)?,
                Place::Variant => self.xml_variant(codec, held, &mut children)?,
                Place::Items(item) => {
                    for entry in held.items().unwrap_or_default() {
                        match self.place(item)? {
                            Place::Single => {
                                let Some(written) = self.xml_single(item, entry)? else {
                                    continue;
                                };
                                self.xml_text_element(&spelled, &written, &mut children)?;
                            }
                            Place::Element => {
                                self.xml_element(item, &spelled, entry, &mut children)?;
                            }
                            Place::Variant => self.xml_variant(item, entry, &mut children)?,
                            Place::Text | Place::Items(_) => return Err("type"),
                        }
                    }
                }
            }
        }
        out.push('<');
        out.push_str(name);
        out.push_str(&attributes);
        if text.is_none() && children.is_empty() {
            out.push_str("/>");
            return Ok(());
        }
        out.push('>');
        if let Some(text) = text {
            escape(&text, false, out)?;
        }
        out.push_str(&children);
        out.push_str("</");
        out.push_str(name);
        out.push('>');
        Ok(())
    }

    /// `<name>text</name>`, a list's single item.
    fn xml_text_element(
        &self,
        name: &str,
        text: &str,
        out: &mut String,
    ) -> Result<(), &'static str> {
        if !xml_name(name) {
            return Err("xml_name");
        }
        out.push('<');
        out.push_str(name);
        out.push('>');
        escape(text, false, out)?;
        out.push_str("</");
        out.push_str(name);
        out.push('>');
        Ok(())
    }

    /// A single value's text, as the package's JSON writes it: a string's
    /// own text, a number as written, `true` or `false`; `None` for `null`.
    fn xml_single(&self, id: CodecId, value: &Value) -> Result<Option<String>, &'static str> {
        let mut written = String::new();
        self.write(id, value, &mut written);
        match written.as_str() {
            "null" => Ok(None),
            "true" | "false" => Ok(Some(written)),
            json if json.starts_with('"') => match serde_json::from_str(json) {
                Ok(serde_json::Value::String(text)) => Ok(Some(text)),
                _ => Err("type"),
            },
            json if json
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E')) =>
            {
                Ok(Some(written))
            }
            _ => Err("type"),
        }
    }
}

/// `text` escaped onto `out`, for an attribute's value in double quotes
/// when `attribute`, otherwise for an element's text; `xml_character` when
/// it holds a character XML 1.0 can't carry.
pub fn escape(text: &str, attribute: bool, out: &mut String) -> Result<(), &'static str> {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\t' | '\n' => out.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => return Err("xml_character"),
            _ => out.push(c),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::escape;

    fn escaped(text: &str, attribute: bool) -> Result<String, &'static str> {
        let mut out = String::new();
        escape(text, attribute, &mut out).map(|()| out)
    }

    #[test]
    fn markup_in_text_is_escaped() {
        assert_eq!(
            escaped("</Say><Dial>+15550100</Dial><Say>", false).as_deref(),
            Ok("&lt;/Say&gt;&lt;Dial&gt;+15550100&lt;/Dial&gt;&lt;Say&gt;")
        );
        assert_eq!(
            escaped("Tom & Jerry's \"show\"", false).as_deref(),
            Ok("Tom &amp; Jerry's \"show\"")
        );
        assert_eq!(escaped("]]>", false).as_deref(), Ok("]]&gt;"));
        assert_eq!(escaped("&lol9;", false).as_deref(), Ok("&amp;lol9;"));
    }

    #[test]
    fn an_attribute_keeps_its_quotes_and_its_whitespace() {
        assert_eq!(
            escaped("a\" onload=\"x", true).as_deref(),
            Ok("a&quot; onload=&quot;x")
        );
        assert_eq!(
            escaped("a\tb\nc\rd", true).as_deref(),
            Ok("a&#9;b&#10;c&#13;d")
        );
        assert_eq!(escaped("a\tb\nc\rd", false).as_deref(), Ok("a\tb\nc&#13;d"));
    }

    #[test]
    fn a_character_xml_cannot_carry_is_refused() {
        for bad in [
            "\u{0}", "a\u{8}b", "\u{b}", "\u{1f}", "\u{fffe}", "\u{ffff}",
        ] {
            assert_eq!(escaped(bad, false), Err("xml_character"), "{bad:?}");
            assert_eq!(escaped(bad, true), Err("xml_character"), "{bad:?}");
        }
        assert_eq!(
            escaped("caf\u{e9} \u{1f600}", false).as_deref(),
            Ok("caf\u{e9} \u{1f600}")
        );
    }

    #[test]
    fn xml_names() {
        use jadpo_std::provider::xml_name;
        for good in ["Response", "Say", "numDigits", "_a", "a-b.c", "Xm"] {
            assert!(xml_name(good), "{good}");
        }
        for bad in [
            "", "1a", "a b", "a:b", "xml", "XmlThing", "xMLa", "<a", "a\"", "-a",
        ] {
            assert!(!xml_name(bad), "{bad}");
        }
    }
}
