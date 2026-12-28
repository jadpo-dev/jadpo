//! The one request made over the session: `MGMT_ACTIVE_GET` (Thread
//! 1.4, 8.10.2), a CoAP `POST` to `/c/ag` (RFC 7252), and what answers it.
//!
//! It asks for the whole dataset, naming no part, and doesn't petition to
//! be the network's commissioner first: a border router answers whoever
//! opened the session (OpenThread's border agent and commissioner both say
//! so), and a petition would take the role from whoever holds it.

use super::wire::Reader;

/// `POST`.
const POST: u8 = 0x02;

/// The bytes that match an answer to the request.
pub type Token = [u8; 4];

/// The request, one that is to be acknowledged.
pub fn request(id: [u8; 2], token: Token) -> Vec<u8> {
    let [high, low] = id;
    let mut out = vec![0x40 | 4, POST, high, low];
    out.extend_from_slice(&token);
    // Two `Uri-Path` options (11), "c" and "ag".
    out.extend_from_slice(&[0xb1, b'c', 0x02, b'a', b'g']);
    out
}

/// What a message from the border router is to the request.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply<'a> {
    /// Something else, or not a message at all.
    Other,
    /// It has the request, and answers later.
    Later,
    /// The answer, `2.xx`, with what it holds, and the acknowledgement it
    /// wants, if it does.
    Answer(&'a [u8], Option<[u8; 4]>),
    /// It won't answer.
    Refused,
}

/// Reads `message` as an answer to the request of `id` and `token`.
pub fn reply(message: &[u8], id: [u8; 2], token: Token) -> Reply<'_> {
    read(message, id, token).unwrap_or(Reply::Other)
}

fn read(message: &[u8], id: [u8; 2], token: Token) -> Option<Reply<'_>> {
    let mut reader = Reader::new(message);
    let first = reader.u8()?;
    let (version, kind, length) = (first >> 6, first >> 4 & 3, first & 15);
    let code = reader.u8()?;
    let own: [u8; 2] = reader.array()?;
    if version != 1 || length > 8 {
        return None;
    }
    let matched = reader.take(usize::from(length))? == token;
    match (kind, code) {
        // An acknowledgement alone, then a reset.
        (2, 0) if own == id => return Some(Reply::Later),
        (3, _) if own == id => return Some(Reply::Refused),
        (2, _) if own != id => return None,
        (3, _) | (_, 0) => return None,
        _ if !matched => return None,
        _ => {}
    }
    if code >> 5 != 2 {
        // `4.xx` and `5.xx`; `0.xx` is a request of its own.
        return (code >> 5 > 2).then_some(Reply::Refused);
    }
    let [high, low] = own;
    let acknowledge = (kind == 0).then_some([0x60, 0, high, low]);
    let held = payload(&mut reader)?;
    Some(Reply::Answer(held, acknowledge))
}

/// What follows the options. One this client must understand to read the
/// answer (RFC 7252, section 5.4.1), such as a block of several, makes it
/// unreadable.
fn payload<'a>(reader: &mut Reader<'a>) -> Option<&'a [u8]> {
    let mut number = 0u32;
    while !reader.is_empty() {
        let first = reader.u8()?;
        if first == 0xff {
            let held = reader.rest();
            return (!held.is_empty()).then_some(held);
        }
        number = number.checked_add(extended(reader, first >> 4)?)?;
        let length = extended(reader, first & 15)?;
        reader.take(usize::try_from(length).ok()?)?;
        if number % 2 == 1 {
            return None;
        }
    }
    Some(&[])
}

/// A number an option writes in four bits, or in the byte or two after.
fn extended(reader: &mut Reader<'_>, nibble: u8) -> Option<u32> {
    match nibble {
        13 => Some(u32::from(reader.u8()?) + 13),
        14 => Some(u32::from(reader.u16()?) + 269),
        15 => None,
        small => Some(u32::from(small)),
    }
}
