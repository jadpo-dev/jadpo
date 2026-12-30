//! The canonical byte encoding (chunk 8.1a): one way to write a value of
//! plain data as bytes, so the same value always gives the same bytes and
//! the bytes give back an equal value. The runtime's plan is written in it
//! ([`crate::RuntimePlan::encode`]), which compiled code holds as a
//! constant and decodes once as it starts (docs/compiler-runtime.md §2.5).
//!
//! It is written on serde's data model and read by code of our own
//! (`Decode`), so a type takes part by deriving `serde::Serialize` and
//! `jadpo_std_derive::Decode`, and it says nothing about its own shape, as a
//! plan is only ever read by the build that wrote it:
//!
//! - an unsigned whole number is LEB128, seven bits a byte, lowest first,
//!   in as few bytes as it needs; a signed one is zigzagged first, so a
//!   small negative number stays short; `true` and `false` are 1 and 0;
//! - text and bytes are their length, then their bytes; a character is its
//!   code point;
//! - a list is its length, then its items; a tuple and a struct are their
//!   fields in declared order, with no names and no count;
//! - an option is 0, or 1 and its value; an enum's variant is its place
//!   among the enum's variants, then what the variant holds;
//! - a map is its length, then its entries ordered by their keys' bytes,
//!   so a map gives the same bytes whatever order it holds its entries in,
//!   and a reader refuses keys out of that order or written twice.
//!
//! A floating-point number has no canonical form here, and is refused, as
//! the canonical JSON refuses one (§2.3). So is a length serde doesn't know
//! before it writes, and a field a type leaves out. Reading refuses a
//! number written longer than it needs, bytes left over after the value,
//! and nesting deeper than [`DEPTH`], so every value has exactly one
//! encoding and reading one never runs out of stack.

use std::collections::BTreeMap;
use std::fmt;

use serde::ser::{self, Serialize};

/// How deep values may nest, containers within containers, before writing
/// or reading one is refused: far past any plan (a body nests at most 96
/// levels, area 1), and well within a thread's stack.
pub const DEPTH: u32 = 256;

/// Why a value couldn't be written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A floating-point number, which has no canonical form here.
    Float,
    /// A list or map whose length wasn't known before it was written.
    UnknownLength,
    /// A field the type leaves out of some values, which a reader couldn't
    /// tell was missing.
    Skipped,
    /// Values nested deeper than [`DEPTH`].
    TooDeep,
    /// The bytes end inside a value.
    Truncated,
    /// Bytes are left over after the value.
    Trailing,
    /// A number written in more bytes than it needs.
    Overlong,
    /// A number past what its type holds.
    OutOfRange,
    /// A map's keys out of order, or one written twice.
    Unordered,
    /// A byte that isn't what the value's type allows there: a flag other
    /// than 0 or 1, an option's tag, a code point, text that isn't UTF-8.
    Invalid(&'static str),
    /// The value's own refusal, as its type gives it.
    Custom(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Float => f.write_str("a floating-point number has no canonical form"),
            Error::UnknownLength => f.write_str("a list or map's length wasn't known first"),
            Error::Skipped => f.write_str("a field was left out"),
            Error::TooDeep => write!(f, "values nest deeper than {DEPTH} levels"),
            Error::Truncated => f.write_str("the bytes end inside a value"),
            Error::Trailing => f.write_str("bytes are left over after the value"),
            Error::Overlong => f.write_str("a number is written longer than it needs"),
            Error::OutOfRange => f.write_str("a number is past what its type holds"),
            Error::Unordered => f.write_str("a map's keys are out of order or repeated"),
            Error::Invalid(what) => write!(f, "{what} isn't valid here"),
            Error::Custom(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(message: T) -> Error {
        Error::Custom(message.to_string())
    }
}

/// `value`'s canonical bytes.
pub fn to_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut writer = Writer::default();
    value.serialize(&mut writer)?;
    Ok(writer.out)
}

/// The value `bytes` hold, all of them.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn from_bytes<T: Decode>(bytes: &[u8]) -> Result<T, Error> {
    match from_prefix(bytes)? {
        (value, []) => Ok(value),
        _ => Err(Error::Trailing),
    }
}

/// The value `bytes` start with, and the bytes after it: where another
/// value follows, as a runtime plan's dev and test section follows the
/// rest of it.
pub(crate) fn from_prefix<T: Decode>(bytes: &[u8]) -> Result<(T, &[u8]), Error> {
    let (value, read) = Reader::whole(bytes)?;
    Ok((value, bytes.get(read..).unwrap_or_default()))
}

// --- writing ----------------------------------------------------------------

/// Writes values' canonical bytes.
#[derive(Debug, Default)]
struct Writer {
    out: Vec<u8>,
    depth: u32,
}

impl Writer {
    fn unsigned(&mut self, mut n: u128) {
        loop {
            let low = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                self.out.push(low);
                return;
            }
            self.out.push(low | 0x80);
        }
    }

    fn signed(&mut self, n: i128) {
        // Zigzag: 0, -1, 1, -2 … as 0, 1, 2, 3 …
        self.unsigned(((n << 1) ^ (n >> 127)) as u128);
    }

    fn length(&mut self, len: Option<usize>) -> Result<(), Error> {
        let len = len.ok_or(Error::UnknownLength)?;
        self.unsigned(len as u128);
        Ok(())
    }

    fn enter(&mut self) -> Result<(), Error> {
        if self.depth >= DEPTH {
            return Err(Error::TooDeep);
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// A writer for a part written apart (a map's key or value), as deep
    /// as this one.
    fn apart(&self) -> Writer {
        Writer {
            out: Vec::new(),
            depth: self.depth,
        }
    }
}

impl<'a> ser::Serializer for &'a mut Writer {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = MapWriter<'a>;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_bool(self, v: bool) -> Result<(), Error> {
        self.out.push(u8::from(v));
        Ok(())
    }

    fn serialize_i8(self, v: i8) -> Result<(), Error> {
        self.signed(i128::from(v));
        Ok(())
    }

    fn serialize_i16(self, v: i16) -> Result<(), Error> {
        self.signed(i128::from(v));
        Ok(())
    }

    fn serialize_i32(self, v: i32) -> Result<(), Error> {
        self.signed(i128::from(v));
        Ok(())
    }

    fn serialize_i64(self, v: i64) -> Result<(), Error> {
        self.signed(i128::from(v));
        Ok(())
    }

    fn serialize_i128(self, v: i128) -> Result<(), Error> {
        self.signed(v);
        Ok(())
    }

    fn serialize_u8(self, v: u8) -> Result<(), Error> {
        self.unsigned(u128::from(v));
        Ok(())
    }

    fn serialize_u16(self, v: u16) -> Result<(), Error> {
        self.unsigned(u128::from(v));
        Ok(())
    }

    fn serialize_u32(self, v: u32) -> Result<(), Error> {
        self.unsigned(u128::from(v));
        Ok(())
    }

    fn serialize_u64(self, v: u64) -> Result<(), Error> {
        self.unsigned(u128::from(v));
        Ok(())
    }

    fn serialize_u128(self, v: u128) -> Result<(), Error> {
        self.unsigned(v);
        Ok(())
    }

    fn serialize_f32(self, _: f32) -> Result<(), Error> {
        Err(Error::Float)
    }

    fn serialize_f64(self, _: f64) -> Result<(), Error> {
        Err(Error::Float)
    }

    fn serialize_char(self, v: char) -> Result<(), Error> {
        self.unsigned(u128::from(u32::from(v)));
        Ok(())
    }

    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.serialize_bytes(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.unsigned(v.len() as u128);
        self.out.extend_from_slice(v);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.out.push(0);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.out.push(1);
        self.enter()?;
        value.serialize(&mut *self)?;
        self.leave();
        Ok(())
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
    ) -> Result<(), Error> {
        self.unsigned(u128::from(index));
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.enter()?;
        value.serialize(&mut *self)?;
        self.leave();
        Ok(())
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.unsigned(u128::from(index));
        self.enter()?;
        value.serialize(&mut *self)?;
        self.leave();
        Ok(())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self, Error> {
        self.length(len)?;
        self.enter()?;
        Ok(self)
    }

    fn serialize_tuple(self, _: usize) -> Result<Self, Error> {
        self.enter()?;
        Ok(self)
    }

    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self, Error> {
        self.enter()?;
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, Error> {
        self.unsigned(u128::from(index));
        self.enter()?;
        Ok(self)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<MapWriter<'a>, Error> {
        len.ok_or(Error::UnknownLength)?;
        self.enter()?;
        Ok(MapWriter {
            writer: self,
            entries: Vec::new(),
            key: None,
        })
    }

    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self, Error> {
        self.enter()?;
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self, Error> {
        self.unsigned(u128::from(index));
        self.enter()?;
        Ok(self)
    }
}

impl ser::SerializeSeq for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

impl ser::SerializeTuple for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

impl ser::SerializeTupleStruct for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

impl ser::SerializeTupleVariant for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

impl ser::SerializeStruct for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn skip_field(&mut self, _: &'static str) -> Result<(), Error> {
        Err(Error::Skipped)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

impl ser::SerializeStructVariant for &mut Writer {
    type Ok = ();
    type Error = Error;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(&mut **self)
    }

    fn skip_field(&mut self, _: &'static str) -> Result<(), Error> {
        Err(Error::Skipped)
    }

    fn end(self) -> Result<(), Error> {
        self.leave();
        Ok(())
    }
}

/// A map being written: each entry's key and value written apart, then
/// ordered by the key's bytes as the map ends.
#[derive(Debug)]
struct MapWriter<'a> {
    writer: &'a mut Writer,
    entries: Vec<(Vec<u8>, Vec<u8>)>,
    /// The key written whose value comes next.
    key: Option<Vec<u8>>,
}

impl ser::SerializeMap for MapWriter<'_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        let mut apart = self.writer.apart();
        key.serialize(&mut apart)?;
        self.key = Some(apart.out);
        Ok(())
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        let key = self
            .key
            .take()
            .ok_or_else(|| Error::Custom("a map's value came before its key".into()))?;
        let mut apart = self.writer.apart();
        value.serialize(&mut apart)?;
        self.entries.push((key, apart.out));
        Ok(())
    }

    fn end(mut self) -> Result<(), Error> {
        self.entries.sort_by(|a, b| a.0.cmp(&b.0));
        if self.entries.windows(2).any(|pair| match pair {
            [a, b] => a.0 == b.0,
            _ => false,
        }) {
            return Err(Error::Unordered);
        }
        self.writer.unsigned(self.entries.len() as u128);
        for (key, value) in &self.entries {
            self.writer.out.extend_from_slice(key);
            self.writer.out.extend_from_slice(value);
        }
        self.writer.leave();
        Ok(())
    }
}

// --- reading ----------------------------------------------------------------

/// The most memory a list reserves before its items are read: a count the
/// bytes give is only believed this far, so bytes that aren't a plan can't
/// ask for more than they go on to fill.
const RESERVED: usize = 64 * 1024;

/// How a type is read from its canonical bytes, which
/// `#[derive(jadpo_std_derive::Decode)]` writes for a plan's types.
///
/// Reading never stops early: once the bytes are refused the reader keeps
/// why, and everything read after it is blank. So a field is one call with
/// nothing to check after it, which makes the code that reads a plan a
/// fifth of what it is with a `Result` for each: V8 compiles it at every
/// start of a Worker, which takes far longer than running it (roadmap chunk
/// 9.4c). A value read this way means nothing until the reader is asked
/// whether it refused, which only [`Reader::whole`] can do, so a blank one
/// never leaves this module.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be read from a plan's canonical bytes",
    note = "derive `jadpo_std_derive::Decode` beside `serde::Serialize`"
)]
pub(crate) trait Decode: Sized {
    fn decode(r: &mut Reader<'_>) -> Self;
}

/// The value that stands in for one the bytes didn't give. It is a constant,
/// so making one ends, however the type holds itself.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no blank value",
    note = "an enum in a plan is blank as its first variant with no fields, or its first with no `Box`, whose fields each need a blank value: derive `jadpo_std_derive::Blank` for a struct among them"
)]
pub(crate) trait Blank {
    const BLANK: Self;
}

/// Reads values from their canonical bytes. Only this module makes one.
#[derive(Debug)]
pub(crate) struct Reader<'de> {
    input: &'de [u8],
    at: usize,
    depth: u32,
    /// Why the bytes were first refused.
    refused: Option<Error>,
}

/// Each of these is a function of its own, called by every type's code
/// rather than repeated in it.
impl<'de> Reader<'de> {
    /// The value `input` starts with and how many bytes it takes, or why
    /// they hold none: the one way a value read leaves this module.
    fn whole<T: Decode>(input: &'de [u8]) -> Result<(T, usize), Error> {
        let mut reader = Reader {
            input,
            at: 0,
            depth: 0,
            refused: None,
        };
        let value = T::decode(&mut reader);
        match reader.refused {
            None => Ok((value, reader.at)),
            Some(why) => Err(why),
        }
    }

    /// Refuses the bytes, keeping the first reason. Nothing is left to read
    /// after it, so every number read is 0, every option none and every
    /// list and map empty.
    #[cold]
    #[inline(never)]
    pub(crate) fn refuse(&mut self, why: Error) {
        self.refused.get_or_insert(why);
        self.at = self.input.len();
    }

    #[inline(never)]
    fn byte(&mut self) -> u8 {
        match self.input.get(self.at) {
            Some(byte) => {
                self.at += 1;
                *byte
            }
            None => {
                self.refuse(Error::Truncated);
                0
            }
        }
    }

    #[inline(never)]
    fn unsigned(&mut self) -> u128 {
        let mut n: u128 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.byte();
            let low = u128::from(byte & 0x7f);
            // The nineteenth byte holds the last two of 128 bits.
            if shift == 126 && low > 0b11 {
                self.refuse(Error::OutOfRange);
                return 0;
            }
            n |= low << shift;
            if byte & 0x80 == 0 {
                // A last byte of 0 after others adds nothing: written
                // longer than it needs.
                if byte == 0 && shift > 0 {
                    self.refuse(Error::Overlong);
                    return 0;
                }
                return n;
            }
            shift += 7;
            if shift > 126 {
                self.refuse(Error::OutOfRange);
                return 0;
            }
        }
    }

    /// A whole number no more than `most`.
    #[inline(never)]
    fn up_to(&mut self, most: u64) -> u64 {
        match u64::try_from(self.unsigned()) {
            Ok(n) if n <= most => n,
            _ => {
                self.refuse(Error::OutOfRange);
                0
            }
        }
    }

    /// A signed whole number no lower than `least` and no higher than
    /// `most`.
    #[inline(never)]
    fn between(&mut self, least: i64, most: i64) -> i64 {
        match i64::try_from(self.signed()) {
            Ok(n) if (least..=most).contains(&n) => n,
            _ => {
                self.refuse(Error::OutOfRange);
                0
            }
        }
    }

    #[inline(never)]
    fn signed(&mut self) -> i128 {
        let n = self.unsigned();
        ((n >> 1) as i128) ^ -((n & 1) as i128)
    }

    /// 0 or 1, else refused as `what`.
    #[inline(never)]
    fn flag(&mut self, what: &'static str) -> bool {
        match self.byte() {
            0 => false,
            1 => true,
            _ => {
                self.refuse(Error::Invalid(what));
                false
            }
        }
    }

    /// One level deeper, until [`Reader::leave`], and which of an enum's
    /// `count` variants is there; none of them once the bytes are refused,
    /// so what reads it gives the enum's blank value and goes no deeper.
    #[inline(never)]
    pub(crate) fn variant(&mut self, count: u32) -> u32 {
        self.enter();
        let index = self.up_to(u64::from(u32::MAX)) as u32;
        if self.refused.is_some() {
            return u32::MAX;
        }
        if index >= count {
            self.no_variant(index, count);
        }
        index
    }

    #[cold]
    #[inline(never)]
    fn no_variant(&mut self, index: u32, count: u32) {
        self.refuse(Error::Custom(format!(
            "invalid value: integer `{index}`, expected variant index 0 <= i < {count}"
        )));
    }

    /// A list's or map's length, which can't be longer than the bytes
    /// left, since every item takes at least one.
    #[inline(never)]
    fn length(&mut self) -> usize {
        let len = self.up_to(usize::MAX as u64) as usize;
        if len > self.input.len().saturating_sub(self.at) {
            self.refuse(Error::Truncated);
            return 0;
        }
        len
    }

    /// Whether another of the `left` items comes next, counting it: none
    /// once the bytes are refused.
    #[inline(never)]
    fn more(&mut self, left: &mut usize) -> bool {
        if *left == 0 || self.refused.is_some() {
            return false;
        }
        *left -= 1;
        true
    }

    #[inline(never)]
    pub(crate) fn text(&mut self) -> &'de str {
        let len = self.length();
        let end = self.at.saturating_add(len);
        let bytes = self.input.get(self.at..end).unwrap_or_default();
        self.at = end;
        std::str::from_utf8(bytes).unwrap_or_else(|_| {
            self.refuse(Error::Invalid("text that isn't UTF-8"));
            ""
        })
    }

    /// One level deeper, until [`Reader::leave`].
    #[inline(never)]
    pub(crate) fn enter(&mut self) {
        if self.depth >= DEPTH {
            self.refuse(Error::TooDeep);
        }
        self.depth = self.depth.saturating_add(1);
    }

    pub(crate) fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Refuses a map's key whose bytes, from `start` to here, don't come
    /// after the `last` one's, and gives where they are.
    #[inline(never)]
    fn after(&mut self, last: Option<(usize, usize)>, start: usize) -> Option<(usize, usize)> {
        if let Some((from, to)) = last
            && self.input.get(from..to) >= self.input.get(start..self.at)
        {
            self.refuse(Error::Unordered);
        }
        Some((start, self.at))
    }
}

macro_rules! whole_numbers {
    ($($ty:ty)*) => {$(
        impl Decode for $ty {
            fn decode(r: &mut Reader<'_>) -> $ty {
                r.up_to(<$ty>::MAX as u64) as $ty
            }
        }
        impl Blank for $ty {
            const BLANK: $ty = 0;
        }
    )*};
}

whole_numbers!(u8 u16 u32 u64 usize);

macro_rules! signed_numbers {
    ($($ty:ty)*) => {$(
        impl Decode for $ty {
            fn decode(r: &mut Reader<'_>) -> $ty {
                r.between(i64::from(<$ty>::MIN), i64::from(<$ty>::MAX)) as $ty
            }
        }
        impl Blank for $ty {
            const BLANK: $ty = 0;
        }
    )*};
}

signed_numbers!(i8 i16 i32 i64);

impl Decode for i128 {
    fn decode(r: &mut Reader<'_>) -> i128 {
        r.signed()
    }
}

impl Blank for i128 {
    const BLANK: i128 = 0;
}

impl Decode for bool {
    fn decode(r: &mut Reader<'_>) -> bool {
        r.flag("a flag other than 0 or 1")
    }
}

impl Blank for bool {
    const BLANK: bool = false;
}

impl Decode for String {
    #[inline(never)]
    fn decode(r: &mut Reader<'_>) -> String {
        r.text().to_string()
    }
}

impl Blank for String {
    const BLANK: String = String::new();
}

impl<T: Decode> Decode for Option<T> {
    fn decode(r: &mut Reader<'_>) -> Option<T> {
        if !r.flag("an option's tag other than 0 or 1") {
            return None;
        }
        r.enter();
        let value = T::decode(r);
        r.leave();
        Some(value)
    }
}

impl<T> Blank for Option<T> {
    const BLANK: Option<T> = None;
}

impl<T: Decode> Decode for Box<T> {
    fn decode(r: &mut Reader<'_>) -> Box<T> {
        Box::new(T::decode(r))
    }
}

impl<T: Decode> Decode for Vec<T> {
    #[inline(never)]
    fn decode(r: &mut Reader<'_>) -> Vec<T> {
        let mut left = r.length();
        r.enter();
        let most = RESERVED / size_of::<T>().max(1);
        let mut items = Vec::with_capacity(left.min(most));
        while r.more(&mut left) {
            items.push(T::decode(r));
        }
        r.leave();
        items
    }
}

impl<T> Blank for Vec<T> {
    const BLANK: Vec<T> = Vec::new();
}

impl<K: Decode + Ord, V: Decode> Decode for BTreeMap<K, V> {
    #[inline(never)]
    fn decode(r: &mut Reader<'_>) -> BTreeMap<K, V> {
        match r.length() {
            // Apart, so a plan whose map is empty has no code compiled to
            // fill it.
            0 => {
                r.enter();
                r.leave();
                BTreeMap::new()
            }
            left => entries(r, left),
        }
    }
}

/// A map's `left` entries, each key's bytes after the last's.
#[inline(never)]
fn entries<K: Decode + Ord, V: Decode>(r: &mut Reader<'_>, mut left: usize) -> BTreeMap<K, V> {
    r.enter();
    let mut entries = BTreeMap::new();
    let mut last = None;
    while r.more(&mut left) {
        let start = r.at;
        let key = K::decode(r);
        last = r.after(last, start);
        entries.insert(key, V::decode(r));
    }
    r.leave();
    entries
}

impl<const N: usize> Decode for [u8; N] {
    #[inline(never)]
    fn decode(r: &mut Reader<'_>) -> [u8; N] {
        r.enter();
        let bytes = std::array::from_fn(|_| u8::decode(r));
        r.leave();
        bytes
    }
}

impl<A: Decode, B: Decode> Decode for (A, B) {
    fn decode(r: &mut Reader<'_>) -> (A, B) {
        r.enter();
        let read = (A::decode(r), B::decode(r));
        r.leave();
        read
    }
}

impl<A: Decode, B: Decode, C: Decode> Decode for (A, B, C) {
    fn decode(r: &mut Reader<'_>) -> (A, B, C) {
        r.enter();
        let read = (A::decode(r), B::decode(r), C::decode(r));
        r.leave();
        read
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use jadpo_std_derive::Decode;
    use serde::Serialize;

    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Decode)]
    struct Plan {
        name: String,
        count: u32,
        offset: i64,
        flag: bool,
        maybe: Option<Box<Plan>>,
        kinds: Vec<Kind>,
        by_name: BTreeMap<String, u16>,
        pair: (u8, u16),
        wide: i128,
        id: Id,
        empty: Unit,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Decode)]
    struct Id(u32);

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Decode)]
    struct Unit;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Decode)]
    enum Kind {
        Plain,
        Wrapped(String),
        Pair(u8, u8),
        Named { at: u32, label: Option<String> },
    }

    fn sample() -> Plan {
        Plan {
            name: "orders".into(),
            count: 300,
            offset: -2,
            flag: true,
            maybe: Some(Box::new(Plan {
                name: "é".into(),
                count: 0,
                offset: i64::MIN,
                flag: false,
                maybe: None,
                kinds: Vec::new(),
                by_name: BTreeMap::new(),
                pair: (255, u16::MAX),
                wide: i128::MAX,
                id: Id(u32::MAX),
                empty: Unit,
            })),
            kinds: vec![
                Kind::Plain,
                Kind::Wrapped("a".into()),
                Kind::Pair(1, 2),
                Kind::Named {
                    at: 7,
                    label: Some("seven".into()),
                },
            ],
            by_name: [("b".to_string(), 2), ("a".to_string(), 1)].into(),
            pair: (3, 7),
            wide: i128::MIN,
            id: Id(9),
            empty: Unit,
        }
    }

    #[test]
    fn a_value_reads_back_equal_and_writes_the_same_bytes_again() {
        let plan = sample();
        let bytes = to_bytes(&plan).unwrap();
        let read: Plan = from_bytes(&bytes).unwrap();
        assert_eq!(read, plan);
        assert_eq!(to_bytes(&read).unwrap(), bytes);
    }

    #[test]
    fn numbers_are_as_short_as_they_can_be() {
        assert_eq!(to_bytes(&0u64).unwrap(), [0]);
        assert_eq!(to_bytes(&127u64).unwrap(), [0x7f]);
        assert_eq!(to_bytes(&128u64).unwrap(), [0x80, 0x01]);
        assert_eq!(to_bytes(&300u32).unwrap(), [0xac, 0x02]);
        // Zigzag: -1 is 1, 1 is 2, -64 is 127.
        assert_eq!(to_bytes(&-1i32).unwrap(), [1]);
        assert_eq!(to_bytes(&1i32).unwrap(), [2]);
        assert_eq!(to_bytes(&-64i64).unwrap(), [0x7f]);
        for n in [0, 1, -1, i64::MAX, i64::MIN, 1 << 40, -(1 << 40)] {
            assert_eq!(from_bytes::<i64>(&to_bytes(&n).unwrap()), Ok(n));
        }
        for n in [0, i128::MAX, i128::MIN, 1 << 126, -(1 << 126) - 5] {
            assert_eq!(from_bytes::<i128>(&to_bytes(&n).unwrap()), Ok(n));
        }
        assert_eq!(to_bytes(&u128::MAX).unwrap().len(), 19);
    }

    #[test]
    fn the_layout_is_the_one_the_module_describes() {
        // A struct is its fields in order: text as its length and bytes,
        // an option as its tag, an enum's variant by its place.
        #[derive(Serialize)]
        struct Small {
            text: &'static str,
            none: Option<u8>,
            some: Option<u8>,
            kind: Kind,
            list: Vec<bool>,
        }
        let bytes = to_bytes(&Small {
            text: "ab",
            none: None,
            some: Some(5),
            kind: Kind::Pair(4, 6),
            list: vec![true, false],
        })
        .unwrap();
        assert_eq!(bytes, [2, b'a', b'b', 0, 1, 5, 2, 4, 6, 2, 1, 0]);
    }

    #[test]
    fn a_map_gives_the_same_bytes_whatever_order_it_holds() {
        let ordered: BTreeMap<String, u32> = (0..50).map(|n| (format!("key {n}"), n)).collect();
        let hashed: HashMap<String, u32> = ordered.clone().into_iter().collect();
        let mut reversed: Vec<(String, u32)> = ordered.clone().into_iter().collect();
        reversed.reverse();
        let reversed: HashMap<String, u32> = reversed.into_iter().collect();
        let bytes = to_bytes(&ordered).unwrap();
        assert_eq!(to_bytes(&hashed).unwrap(), bytes);
        assert_eq!(to_bytes(&reversed).unwrap(), bytes);
        assert_eq!(from_bytes::<BTreeMap<String, u32>>(&bytes), Ok(ordered));
    }

    #[test]
    fn a_map_read_out_of_order_or_twice_is_refused() {
        // Two entries, keys "b" then "a".
        let unordered = [2, 1, b'b', 2, 1, b'a', 1];
        assert_eq!(
            from_bytes::<BTreeMap<String, u8>>(&unordered),
            Err(Error::Unordered)
        );
        let twice = [2, 1, b'a', 1, 1, b'a', 2];
        assert_eq!(
            from_bytes::<BTreeMap<String, u8>>(&twice),
            Err(Error::Unordered)
        );
    }

    #[test]
    fn floats_have_no_canonical_form() {
        assert_eq!(to_bytes(&1.5f64), Err(Error::Float));
        assert_eq!(to_bytes(&vec![0.5f32]), Err(Error::Float));
    }

    #[test]
    fn a_field_left_out_is_refused() {
        #[derive(Serialize)]
        struct Sometimes {
            #[serde(skip_serializing_if = "Option::is_none")]
            maybe: Option<u8>,
        }
        assert_eq!(to_bytes(&Sometimes { maybe: None }), Err(Error::Skipped));
    }

    #[test]
    fn bytes_that_are_not_one_value_are_refused() {
        let bytes = to_bytes(&sample()).unwrap();
        // Every cut short of the end runs out inside the value.
        for end in 0..bytes.len() {
            assert!(
                from_bytes::<Plan>(&bytes[..end]).is_err(),
                "read {end} bytes as a whole plan"
            );
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(from_bytes::<Plan>(&longer), Err(Error::Trailing));
        assert_eq!(from_bytes::<u32>(&[0x80, 0x00]), Err(Error::Overlong));
        assert_eq!(from_bytes::<u8>(&[0x80, 0x02]), Err(Error::OutOfRange));
        assert_eq!(from_bytes::<i128>(&[0xff; 19]), Err(Error::OutOfRange));
        // The nineteenth byte holds the last two of 128 bits, and no more.
        let mut widest = [0xff; 19];
        widest[18] = 0b11;
        assert_eq!(from_bytes::<i128>(&widest), Ok(i128::MIN));
        widest[18] = 0b111;
        assert_eq!(from_bytes::<i128>(&widest), Err(Error::OutOfRange));
        for past in [128, -129] {
            let bytes = to_bytes(&past).unwrap();
            assert_eq!(from_bytes::<i8>(&bytes), Err(Error::OutOfRange));
        }
        let bytes = to_bytes(&(i128::from(i64::MAX) + 1)).unwrap();
        assert_eq!(from_bytes::<i64>(&bytes), Err(Error::OutOfRange));
        assert_eq!(from_bytes::<i128>(&[0xff; 20]), Err(Error::OutOfRange));
        assert_eq!(
            from_bytes::<bool>(&[2]),
            Err(Error::Invalid("a flag other than 0 or 1"))
        );
        assert_eq!(
            from_bytes::<Option<u8>>(&[3]),
            Err(Error::Invalid("an option's tag other than 0 or 1"))
        );
        assert_eq!(
            from_bytes::<String>(&[1, 0xff]),
            Err(Error::Invalid("text that isn't UTF-8"))
        );
        // A list longer than the bytes left.
        assert_eq!(from_bytes::<Vec<u8>>(&[5, 1]), Err(Error::Truncated));
        // A variant the enum doesn't have.
        assert!(matches!(from_bytes::<Kind>(&[9]), Err(Error::Custom(_))));
    }

    #[test]
    fn nesting_past_the_limit_is_refused_both_ways() {
        #[derive(Debug, PartialEq, Serialize, Decode)]
        struct Nest(Option<Box<Nest>>);
        let mut deep = Nest(None);
        for _ in 0..DEPTH {
            deep = Nest(Some(Box::new(deep)));
        }
        assert_eq!(to_bytes(&deep), Err(Error::TooDeep));
        // The same depth written by hand: each level `1`, then `0`.
        let mut bytes = vec![1u8; DEPTH as usize];
        bytes.push(0);
        assert_eq!(from_bytes::<Nest>(&bytes), Err(Error::TooDeep));
        let mut shallow = Nest(None);
        for _ in 0..40 {
            shallow = Nest(Some(Box::new(shallow)));
        }
        let bytes = to_bytes(&shallow).unwrap();
        assert_eq!(from_bytes::<Nest>(&bytes), Ok(shallow));
    }

    #[test]
    fn nesting_far_past_the_limit_stops_at_it() {
        /// Holds itself with no option between, so only its enum's blank
        /// value ends it.
        #[derive(Debug, PartialEq, Serialize, Decode)]
        enum Chain {
            Link(Box<Chain>),
            Links(Vec<Chain>),
        }
        // A million levels of each kind: following them would overflow the
        // stack.
        for level in [&[0u8][..], &[1, 1]] {
            let bytes = level.repeat(1_000_000);
            assert_eq!(from_bytes::<Chain>(&bytes), Err(Error::TooDeep));
        }
        // Cut short, the last link is blank rather than one more link.
        assert_eq!(from_bytes::<Chain>(&[0, 0, 0]), Err(Error::Truncated));
        assert_eq!(<Chain as Blank>::BLANK, Chain::Links(Vec::new()));
    }

    /// Counts how many times it is read. One count serves one test.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Counted(u8);

    static COUNTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    impl Decode for Counted {
        fn decode(r: &mut Reader<'_>) -> Counted {
            COUNTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let read = r.byte();
            if read == 9 {
                r.refuse(Error::Invalid("a nine"));
            }
            Counted(read)
        }
    }

    #[test]
    fn a_list_and_a_map_stop_at_the_first_refusal() {
        let read = || COUNTED.swap(0, std::sync::atomic::Ordering::Relaxed);
        // A thousand items, the third refused.
        let mut bytes = vec![0xe8, 0x07, 1, 2, 9];
        bytes.resize(1002, 3);
        assert_eq!(
            from_bytes::<Vec<Counted>>(&bytes),
            Err(Error::Invalid("a nine"))
        );
        assert_eq!(read(), 3);
        // A map of three entries, whose second key is refused.
        assert_eq!(
            from_bytes::<BTreeMap<Counted, u8>>(&[3, 1, 0, 9, 0, 10, 0]),
            Err(Error::Invalid("a nine"))
        );
        assert_eq!(read(), 2);
        // A count past the bytes left is refused before anything is read
        // or reserved.
        let mut most = to_bytes(&u64::MAX).unwrap();
        most.push(1);
        assert_eq!(from_bytes::<Vec<Counted>>(&most), Err(Error::Truncated));
        assert_eq!(
            from_bytes::<BTreeMap<Counted, u8>>(&most),
            Err(Error::Truncated)
        );
        assert_eq!(read(), 0);
    }

    #[test]
    fn the_first_refusal_is_the_one_given() {
        // A flag of 2, then text that isn't UTF-8, then nothing.
        assert_eq!(
            from_bytes::<(bool, String, u32)>(&[2, 1, 0xff]),
            Err(Error::Invalid("a flag other than 0 or 1"))
        );
        assert_eq!(
            from_bytes::<(u8, String, bool)>(&[2, 1, 0xff, 2]),
            Err(Error::Invalid("text that isn't UTF-8"))
        );
    }
}
