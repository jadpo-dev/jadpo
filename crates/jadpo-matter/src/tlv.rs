//! A value as Matter's TLV carries it, before Jadpo types it (area 11,
//! "Commands, reads and writes"; chunk MT5): what a command's fields, a
//! write's value and a read's attributes are on the wire. The runtime
//! types it from the data model, field by field; this module only moves
//! it between that and rs-matter's TLV.
//!
//! Each integer is written at the smallest width of its signedness that
//! holds it, which rs-matter's own writer does, since a reader accepts a
//! narrower encoding than the field's type but never a wider one.

use rs_matter::tlv::{TLVElement, TLVTag, TLVValueType, TLVWrite, TlvError, TlvErrorCode};

/// How deep a value read may nest: far past any cluster Jadpo knows.
const DEEPEST: u32 = 16;

/// A value as Matter's TLV carries it, before Jadpo types it.
#[derive(Clone, Debug, PartialEq)]
pub enum Tlv {
    Null,
    Bool(bool),
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    /// A struct's fields by context tag, in order.
    Struct(Vec<(u8, Tlv)>),
    /// A list's (array's) items.
    List(Vec<Tlv>),
}

impl Tlv {
    /// The struct's field with context tag `tag`.
    pub fn field(&self, tag: u8) -> Option<&Tlv> {
        match self {
            Tlv::Struct(fields) => fields
                .iter()
                .find(|(at, _)| *at == tag)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// Writes it under `tag` onto `w`.
    pub fn write<W: TLVWrite>(&self, w: &mut W, tag: &TLVTag) -> Result<(), TlvError> {
        match self {
            Tlv::Null => w.null(tag),
            Tlv::Bool(value) => w.bool(tag, *value),
            Tlv::Signed(value) => w.i64(tag, *value),
            Tlv::Unsigned(value) => w.u64(tag, *value),
            Tlv::Float(value) => w.f64(tag, *value),
            Tlv::Text(text) => w.utf8(tag, text),
            Tlv::Bytes(bytes) => w.str(tag, bytes),
            Tlv::Struct(fields) => write_struct(w, tag, fields),
            Tlv::List(items) => {
                w.start_array(tag)?;
                for item in items {
                    item.write(w, &TLVTag::Anonymous)?;
                }
                w.end_container()
            }
        }
    }

    /// The value `element` holds: any integer width as its signedness,
    /// a struct's members by their context tags (one with another kind
    /// of tag is left out), an array or a list as its items.
    pub fn read(element: &TLVElement<'_>) -> Result<Tlv, TlvError> {
        read_at(element, 0)
    }
}

/// `fields` as a struct under `tag`, in the order given: a command's
/// request, an empty struct for one with no fields.
pub fn write_struct<W: TLVWrite>(
    w: &mut W,
    tag: &TLVTag,
    fields: &[(u8, Tlv)],
) -> Result<(), TlvError> {
    w.start_struct(tag)?;
    for (at, value) in fields {
        value.write(w, &TLVTag::Context(*at))?;
    }
    w.end_container()
}

fn read_at(element: &TLVElement<'_>, depth: u32) -> Result<Tlv, TlvError> {
    if depth > DEEPEST {
        return Err(TlvErrorCode::Malformed.into());
    }
    let control = element.control()?;
    Ok(match control.value_type {
        TLVValueType::S8 => Tlv::Signed(i64::from(element.i8()?)),
        TLVValueType::S16 => Tlv::Signed(i64::from(element.i16()?)),
        TLVValueType::S32 => Tlv::Signed(i64::from(element.i32()?)),
        TLVValueType::S64 => Tlv::Signed(element.i64()?),
        TLVValueType::U8 => Tlv::Unsigned(u64::from(element.u8()?)),
        TLVValueType::U16 => Tlv::Unsigned(u64::from(element.u16()?)),
        TLVValueType::U32 => Tlv::Unsigned(u64::from(element.u32()?)),
        TLVValueType::U64 => Tlv::Unsigned(element.u64()?),
        TLVValueType::False => Tlv::Bool(false),
        TLVValueType::True => Tlv::Bool(true),
        TLVValueType::F32 => Tlv::Float(f64::from(element.f32()?)),
        TLVValueType::F64 => Tlv::Float(element.f64()?),
        TLVValueType::Utf8l
        | TLVValueType::Utf16l
        | TLVValueType::Utf32l
        | TLVValueType::Utf64l => Tlv::Text(element.utf8()?.to_string()),
        TLVValueType::Str8l
        | TLVValueType::Str16l
        | TLVValueType::Str32l
        | TLVValueType::Str64l => Tlv::Bytes(element.str()?.to_vec()),
        TLVValueType::Null => Tlv::Null,
        TLVValueType::Struct => {
            let mut fields = Vec::new();
            for member in element.structure()?.iter() {
                let member = member?;
                if let TLVTag::Context(at) = member.tag()? {
                    fields.push((at, read_at(&member, depth + 1)?));
                }
            }
            Tlv::Struct(fields)
        }
        TLVValueType::Array | TLVValueType::List => {
            let mut items = Vec::new();
            for item in element.container()?.iter() {
                items.push(read_at(&item?, depth + 1)?);
            }
            Tlv::List(items)
        }
        TLVValueType::EndCnt => return Err(TlvErrorCode::Malformed.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rs_matter::utils::storage::WriteBuf;

    fn round_trip(value: &Tlv) -> (Tlv, Vec<u8>) {
        let mut buffer = [0u8; 512];
        let mut wb = WriteBuf::new(&mut buffer);
        value.write(&mut wb, &TLVTag::Anonymous).unwrap();
        let bytes = wb.as_slice().to_vec();
        (Tlv::read(&TLVElement::new(&bytes)).unwrap(), bytes)
    }

    #[test]
    fn every_kind_reads_back_as_written() {
        let value = Tlv::Struct(vec![
            (0, Tlv::Null),
            (1, Tlv::Bool(true)),
            (2, Tlv::Signed(-27315)),
            (3, Tlv::Unsigned(1_000_000)),
            (4, Tlv::Float(0.5)),
            (5, Tlv::Text("Desk lamp".to_string())),
            (6, Tlv::Bytes(vec![1, 2, 3])),
            (
                7,
                Tlv::List(vec![
                    Tlv::Struct(vec![(0, Tlv::Unsigned(1))]),
                    Tlv::Struct(vec![]),
                ]),
            ),
            (8, Tlv::Signed(i64::MIN)),
            (9, Tlv::Unsigned(u64::MAX)),
        ]);
        assert_eq!(round_trip(&value).0, value);
    }

    #[test]
    fn integers_go_at_their_smallest_width() {
        // A u8 field (a level) reads only what fits a U8 or narrower.
        let (_, bytes) = round_trip(&Tlv::Unsigned(128));
        assert_eq!(TLVElement::new(&bytes).u8().unwrap(), 128);
        let (_, bytes) = round_trip(&Tlv::Unsigned(2_000));
        assert_eq!(TLVElement::new(&bytes).u16().unwrap(), 2_000);
        assert!(TLVElement::new(&bytes).u8().is_err());
        // A temperature, an i16, written as one.
        let (_, bytes) = round_trip(&Tlv::Signed(2_150));
        assert_eq!(TLVElement::new(&bytes).i16().unwrap(), 2_150);
        let (_, bytes) = round_trip(&Tlv::Signed(-5));
        assert_eq!(TLVElement::new(&bytes).i8().unwrap(), -5);
    }

    #[test]
    fn a_commands_fields_are_a_struct_by_context_tag() {
        let fields = vec![(0, Tlv::Unsigned(128)), (1, Tlv::Null)];
        let mut buffer = [0u8; 64];
        let mut wb = WriteBuf::new(&mut buffer);
        write_struct(&mut wb, &TLVTag::Context(1), &fields).unwrap();
        let bytes = wb.as_slice().to_vec();
        let element = TLVElement::new(&bytes);
        assert_eq!(element.tag().unwrap(), TLVTag::Context(1));
        let read = Tlv::read(&element).unwrap();
        assert_eq!(read, Tlv::Struct(fields));
        assert_eq!(read.field(0), Some(&Tlv::Unsigned(128)));
        assert_eq!(read.field(2), None);
        // No fields is an empty struct.
        let mut buffer = [0u8; 8];
        let mut wb = WriteBuf::new(&mut buffer);
        write_struct(&mut wb, &TLVTag::Context(1), &[]).unwrap();
        assert_eq!(
            Tlv::read(&TLVElement::new(wb.as_slice())).unwrap(),
            Tlv::Struct(Vec::new())
        );
    }
}
