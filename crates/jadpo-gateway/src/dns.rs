//! The gateway's DNS: a granted name's address is the gateway's own, so a
//! service connects to the gateway for it; any other name doesn't exist.
//! It answers only what a stub resolver asks, one question over UDP, and
//! never asks anyone else, so a name nobody granted is never looked up
//! beyond the machine.

use std::net::Ipv4Addr;

use crate::grants::plain;

/// A record's type: an IPv4 address.
const A: u16 = 1;
/// The Internet class.
const IN: u16 = 1;
/// How long an answer may be kept, in seconds: short, since the gateway's
/// address changes when it is started again.
const TTL: u32 = 30;
/// A name is at most 255 bytes on the wire.
const LONGEST_NAME: usize = 255;

const FORMAT_ERROR: u16 = 1;
const NO_SUCH_NAME: u16 = 3;
const NOT_IMPLEMENTED: u16 = 4;

/// The answer to `query` from a gateway at `address`, with `granted`
/// saying whether a name, lower-case and without its final dot, is
/// granted: its address for a granted name's `A` record, no records for
/// its other types, and no such name for any other name. `None` for a
/// packet that isn't a query, which is dropped.
pub fn answer(query: &[u8], granted: &dyn Fn(&str) -> bool, address: Ipv4Addr) -> Option<Vec<u8>> {
    let id = query.get(0..2)?;
    let flags = u16::from_be_bytes([*query.get(2)?, *query.get(3)?]);
    if flags & 0x8000 != 0 {
        // An answer, not a question.
        return None;
    }
    let opcode = (flags >> 11) & 0xF;
    let asked = u16::from_be_bytes([*query.get(4)?, *query.get(5)?]);
    // Authoritative, with the question's opcode and "recursion desired".
    let reply = |code: u16, question: Option<&[u8]>, record: Option<[u8; 4]>| {
        let mut out = Vec::with_capacity(64);
        out.extend_from_slice(id);
        let flags = 0x8000 | (opcode << 11) | 0x0400 | (flags & 0x0100) | code;
        out.extend_from_slice(&flags.to_be_bytes());
        out.extend_from_slice(&u16::from(question.is_some()).to_be_bytes());
        out.extend_from_slice(&u16::from(record.is_some()).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        if let Some(question) = question {
            out.extend_from_slice(question);
        }
        if let Some(record) = record {
            // The name, by a pointer to the question's.
            out.extend_from_slice(&[0xC0, 12]);
            out.extend_from_slice(&A.to_be_bytes());
            out.extend_from_slice(&IN.to_be_bytes());
            out.extend_from_slice(&TTL.to_be_bytes());
            out.extend_from_slice(&4u16.to_be_bytes());
            out.extend_from_slice(&record);
        }
        out
    };
    if opcode != 0 {
        return Some(reply(NOT_IMPLEMENTED, None, None));
    }
    if asked != 1 {
        return Some(reply(FORMAT_ERROR, None, None));
    }
    let Some(question) = Question::read(query) else {
        return Some(reply(FORMAT_ERROR, None, None));
    };
    let echoed = query.get(12..question.end)?;
    if !granted(&question.name) {
        return Some(reply(NO_SUCH_NAME, Some(echoed), None));
    }
    let record = (question.kind == A && question.class == IN).then(|| address.octets());
    Some(reply(0, Some(echoed), record))
}

/// A query's one question.
#[derive(Debug, PartialEq, Eq)]
struct Question {
    /// Its name, lower-case and without a final dot.
    name: String,
    kind: u16,
    class: u16,
    /// Where it ends in the query.
    end: usize,
}

impl Question {
    fn read(query: &[u8]) -> Option<Question> {
        let mut at = 12;
        let mut labels: Vec<String> = Vec::new();
        let mut length = 0;
        loop {
            let size = usize::from(*query.get(at)?);
            at += 1;
            if size == 0 {
                break;
            }
            // A question's name is never compressed, and a label is at
            // most 63 bytes.
            if size > 63 {
                return None;
            }
            length += size + 1;
            if length > LONGEST_NAME {
                return None;
            }
            let label = query.get(at..at + size)?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            at += size;
        }
        let kind = u16::from_be_bytes([*query.get(at)?, *query.get(at + 1)?]);
        let class = u16::from_be_bytes([*query.get(at + 2)?, *query.get(at + 3)?]);
        Some(Question {
            name: plain(&labels.join(".")),
            kind,
            class,
            end: at + 4,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A query for `name` of `kind`, as a stub resolver sends one.
    pub(crate) fn query(id: u16, name: &str, kind: u16) -> Vec<u8> {
        let mut out = id.to_be_bytes().to_vec();
        // Recursion desired, one question, and an EDNS record after it.
        out.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 1]);
        for label in name.split('.') {
            out.push(u8::try_from(label.len()).expect("a label"));
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&IN.to_be_bytes());
        out.extend_from_slice(&[0, 0, 41, 4, 208, 0, 0, 0, 0, 0, 0]);
        out
    }

    /// An answer's code, how many records it holds and the first one's
    /// address.
    pub(crate) fn read(answer: &[u8]) -> (u16, u16, Option<Ipv4Addr>) {
        let code = u16::from_be_bytes([answer[2], answer[3]]) & 0xF;
        let records = u16::from_be_bytes([answer[6], answer[7]]);
        let address = (records > 0).then(|| {
            let end = answer.len();
            Ipv4Addr::new(
                answer[end - 4],
                answer[end - 3],
                answer[end - 2],
                answer[end - 1],
            )
        });
        (code, records, address)
    }

    const GATEWAY: Ipv4Addr = Ipv4Addr::new(172, 18, 0, 2);

    fn granted(name: &str) -> bool {
        name == "fonts.example.com"
    }

    #[test]
    fn a_granted_name_is_the_gateway() {
        let answer = answer(&query(7, "fonts.example.com", A), &granted, GATEWAY).expect("answer");
        assert_eq!(&answer[0..2], &7u16.to_be_bytes());
        assert_eq!(read(&answer), (0, 1, Some(GATEWAY)));
        // Answered with authority, recursion desired kept.
        assert_eq!(answer[2] & 0x84, 0x84);
        assert_eq!(answer[2] & 0x01, 0x01);
        // Mixed case, as a resolver that randomises it asks, is the same
        // name, and the question goes back as it came.
        let mixed = query(8, "Fonts.Example.com", A);
        let answer = super::answer(&mixed, &granted, GATEWAY).expect("answer");
        assert_eq!(read(&answer), (0, 1, Some(GATEWAY)));
        assert_eq!(&answer[12..12 + 23], &mixed[12..12 + 23]);
    }

    #[test]
    fn a_granted_name_has_no_other_records() {
        let answer = answer(&query(9, "fonts.example.com", 28), &granted, GATEWAY).expect("answer");
        assert_eq!(read(&answer), (0, 0, None));
    }

    #[test]
    fn any_other_name_does_not_exist() {
        for name in [
            "example.org",
            "example.com",
            "evil.fonts.example.com",
            "com",
        ] {
            let answer = answer(&query(10, name, A), &granted, GATEWAY).expect("answer");
            assert_eq!(read(&answer), (NO_SUCH_NAME, 0, None), "{name}");
        }
    }

    #[test]
    fn what_isnt_a_plain_query_gets_no_address() {
        let mut response = query(11, "fonts.example.com", A);
        response[2] |= 0x80;
        assert_eq!(answer(&response, &granted, GATEWAY), None);
        assert_eq!(answer(&[0, 1, 2], &granted, GATEWAY), None);
        let mut update = query(12, "fonts.example.com", A);
        update[2] |= 5 << 3;
        assert_eq!(
            read(&answer(&update, &granted, GATEWAY).expect("answer")).0,
            NOT_IMPLEMENTED
        );
        let mut two = query(13, "fonts.example.com", A);
        two[5] = 2;
        assert_eq!(
            read(&answer(&two, &granted, GATEWAY).expect("answer")).0,
            FORMAT_ERROR
        );
        let mut pointed = query(14, "fonts.example.com", A);
        pointed[12] = 0xC0;
        assert_eq!(
            read(&answer(&pointed, &granted, GATEWAY).expect("answer")).0,
            FORMAT_ERROR
        );
        let cut = &query(15, "fonts.example.com", A)[..20];
        assert_eq!(
            read(&answer(cut, &granted, GATEWAY).expect("answer")).0,
            FORMAT_ERROR
        );
    }
}
