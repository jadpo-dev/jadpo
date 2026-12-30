//! The plan's bytes read a second way, over serde's data model: the reader
//! compiled code used until chunk 9.4c, kept to hold `jadpo_std::canonical`'s
//! own to it ([`crate::decoders`]). The plan's types derive serde's
//! `Deserialize` for this alone, with the `testing` feature.

use std::fmt;

use jadpo_std::canonical::{DEPTH, Error};
use jadpo_std::{RuntimePlan, Unreadable};
use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};

/// The plan `bytes` hold, as `RuntimePlan::decode` reads it.
pub fn decode(bytes: &[u8]) -> Result<RuntimePlan, Unreadable> {
    let body = bytes
        .strip_prefix(RuntimePlan::HEADER)
        .ok_or(Unreadable::NotThisFormat)?;
    let malformed = |Refused(why)| Unreadable::Malformed(why);
    let (mut plan, rest): (RuntimePlan, _) = from_prefix(body).map_err(malformed)?;
    if !rest.is_empty() {
        let (testing, after) = from_prefix(rest).map_err(malformed)?;
        if !after.is_empty() {
            return Err(Unreadable::Malformed(Error::Trailing));
        }
        plan.testing = testing;
    }
    Ok(plan)
}

fn from_prefix<'de, T: de::Deserialize<'de>>(bytes: &'de [u8]) -> Result<(T, &'de [u8]), Refused> {
    let mut reader = Reader {
        input: bytes,
        at: 0,
        depth: 0,
    };
    let value = T::deserialize(&mut reader)?;
    Ok((value, bytes.get(reader.at..).unwrap_or_default()))
}

/// The encoding's own error, as serde's trait wants one.
#[derive(Debug)]
struct Refused(Error);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Refused {}

impl de::Error for Refused {
    fn custom<T: fmt::Display>(message: T) -> Refused {
        Refused(Error::Custom(message.to_string()))
    }
}

/// Reads a value from its canonical bytes.
#[derive(Debug)]
struct Reader<'de> {
    input: &'de [u8],
    at: usize,
    depth: u32,
}

impl<'de> Reader<'de> {
    fn byte(&mut self) -> Result<u8, Refused> {
        let byte = *self.input.get(self.at).ok_or(Refused(Error::Truncated))?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, len: usize) -> Result<&'de [u8], Refused> {
        let end = self.at.checked_add(len).ok_or(Refused(Error::Truncated))?;
        let bytes = self
            .input
            .get(self.at..end)
            .ok_or(Refused(Error::Truncated))?;
        self.at = end;
        Ok(bytes)
    }

    fn left(&self) -> usize {
        self.input.len().saturating_sub(self.at)
    }

    fn unsigned(&mut self) -> Result<u128, Refused> {
        let mut n: u128 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.byte()?;
            let low = u128::from(byte & 0x7f);
            // The nineteenth byte holds the last two of 128 bits.
            if shift == 126 && low > 0b11 {
                return Err(Refused(Error::OutOfRange));
            }
            n |= low << shift;
            if byte & 0x80 == 0 {
                // A last byte of 0 after others adds nothing: written
                // longer than it needs.
                if byte == 0 && shift > 0 {
                    return Err(Refused(Error::Overlong));
                }
                return Ok(n);
            }
            shift += 7;
            if shift > 126 {
                return Err(Refused(Error::OutOfRange));
            }
        }
    }

    fn signed(&mut self) -> Result<i128, Refused> {
        let n = self.unsigned()?;
        Ok(((n >> 1) as i128) ^ -((n & 1) as i128))
    }

    fn whole<T: TryFrom<u128>>(&mut self) -> Result<T, Refused> {
        T::try_from(self.unsigned()?).map_err(|_| Refused(Error::OutOfRange))
    }

    fn whole_signed<T: TryFrom<i128>>(&mut self) -> Result<T, Refused> {
        T::try_from(self.signed()?).map_err(|_| Refused(Error::OutOfRange))
    }

    /// A list's or map's length, which can't be longer than the bytes
    /// left, since every item takes at least one.
    fn length(&mut self) -> Result<usize, Refused> {
        let len: usize = self.whole()?;
        if len > self.left() {
            return Err(Refused(Error::Truncated));
        }
        Ok(len)
    }

    fn bytes(&mut self) -> Result<&'de [u8], Refused> {
        let len = self.length()?;
        self.take(len)
    }

    fn text(&mut self) -> Result<&'de str, Refused> {
        std::str::from_utf8(self.bytes()?)
            .map_err(|_| Refused(Error::Invalid("text that isn't UTF-8")))
    }

    fn enter(&mut self) -> Result<(), Refused> {
        if self.depth >= DEPTH {
            return Err(Refused(Error::TooDeep));
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// `visit` run one level deeper.
    fn nested<T>(
        &mut self,
        visit: impl FnOnce(&mut Self) -> Result<T, Refused>,
    ) -> Result<T, Refused> {
        self.enter()?;
        let value = visit(self)?;
        self.leave();
        Ok(value)
    }
}

impl<'de> de::Deserializer<'de> for &mut Reader<'de> {
    type Error = Refused;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Refused> {
        Err(Refused(Error::Custom(
            "the bytes don't say what they hold".to_string(),
        )))
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Refused> {
        Err(Refused(Error::Custom(
            "the bytes don't say what they hold".to_string(),
        )))
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match self.byte()? {
            0 => visitor.visit_bool(false),
            1 => visitor.visit_bool(true),
            _ => Err(Refused(Error::Invalid("a flag other than 0 or 1"))),
        }
    }

    fn deserialize_i8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_i8(self.whole_signed()?)
    }

    fn deserialize_i16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_i16(self.whole_signed()?)
    }

    fn deserialize_i32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_i32(self.whole_signed()?)
    }

    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_i64(self.whole_signed()?)
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_i128(self.signed()?)
    }

    fn deserialize_u8<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u8(self.whole()?)
    }

    fn deserialize_u16<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u16(self.whole()?)
    }

    fn deserialize_u32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u32(self.whole()?)
    }

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u64(self.whole()?)
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u128(self.unsigned()?)
    }

    fn deserialize_f32<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Refused> {
        Err(Refused(Error::Float))
    }

    fn deserialize_f64<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Refused> {
        Err(Refused(Error::Float))
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let point: u32 = self.whole()?;
        visitor.visit_char(char::from_u32(point).ok_or(Refused(Error::Invalid("a code point")))?)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_borrowed_str(self.text()?)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_borrowed_str(self.text()?)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_borrowed_bytes(self.bytes()?)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_borrowed_bytes(self.bytes()?)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        match self.byte()? {
            0 => visitor.visit_none(),
            1 => self.nested(|reader| visitor.visit_some(reader)),
            _ => Err(Refused(Error::Invalid("an option's tag other than 0 or 1"))),
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| visitor.visit_newtype_struct(reader))
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let left = self.length()?;
        self.nested(|reader| visitor.visit_seq(Items { reader, left }))
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| visitor.visit_seq(Items { reader, left: len }))
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| visitor.visit_seq(Items { reader, left: len }))
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        let left = self.length()?;
        self.nested(|reader| {
            visitor.visit_map(Entries {
                reader,
                left,
                last: None,
            })
        })
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| {
            visitor.visit_seq(Items {
                reader,
                left: fields.len(),
            })
        })
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| visitor.visit_enum(reader))
    }

    fn deserialize_identifier<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Refused> {
        visitor.visit_u32(self.whole()?)
    }
}

/// A list's items, a tuple's or a struct's fields, `left` of them still to
/// read.
struct Items<'a, 'de> {
    reader: &'a mut Reader<'de>,
    left: usize,
}

impl<'de> de::SeqAccess<'de> for Items<'_, 'de> {
    type Error = Refused;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Refused> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        seed.deserialize(&mut *self.reader).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

/// A map's entries, `left` of them still to read, each key's bytes after
/// the last's.
struct Entries<'a, 'de> {
    reader: &'a mut Reader<'de>,
    left: usize,
    /// Where the last key's bytes were.
    last: Option<(usize, usize)>,
}

impl<'de> de::MapAccess<'de> for Entries<'_, 'de> {
    type Error = Refused;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Refused> {
        if self.left == 0 {
            return Ok(None);
        }
        self.left -= 1;
        let start = self.reader.at;
        let key = seed.deserialize(&mut *self.reader)?;
        let end = self.reader.at;
        if let Some((last_start, last_end)) = self.last {
            let before = self.reader.input.get(last_start..last_end);
            let this = self.reader.input.get(start..end);
            if before >= this {
                return Err(Refused(Error::Unordered));
            }
        }
        self.last = Some((start, end));
        Ok(Some(key))
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Refused> {
        seed.deserialize(&mut *self.reader)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left)
    }
}

impl<'de> de::EnumAccess<'de> for &mut Reader<'de> {
    type Error = Refused;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Refused> {
        let index: u32 = self.whole()?;
        let value = seed.deserialize(index.into_deserializer())?;
        Ok((value, self))
    }
}

impl<'de> de::VariantAccess<'de> for &mut Reader<'de> {
    type Error = Refused;

    fn unit_variant(self) -> Result<(), Refused> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Refused> {
        self.nested(|reader| seed.deserialize(reader))
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Refused> {
        self.nested(|reader| visitor.visit_seq(Items { reader, left: len }))
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Refused> {
        self.nested(|reader| {
            visitor.visit_seq(Items {
                reader,
                left: fields.len(),
            })
        })
    }
}
