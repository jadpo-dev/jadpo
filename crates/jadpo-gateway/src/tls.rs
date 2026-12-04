//! The name a TLS connection asks for: the server name in its first
//! message, the ClientHello, which every client sends unencrypted before
//! anything else. The gateway reads it to choose where to connect and
//! passes the connection through untouched, so TLS stays between the
//! service and the host and the gateway holds no certificate.

use crate::Read;
use crate::grants::plain;

/// The most of a connection's start read for its ClientHello. A hello with
/// post-quantum key shares is under 2 KiB; this leaves room for more.
pub const LONGEST: usize = 32 * 1024;

/// What the start of a TLS connection, `bytes`, says of the name it asks
/// for.
pub fn server_name(bytes: &[u8]) -> Read {
    // The handshake message, put back together from its records.
    let mut message: Vec<u8> = Vec::new();
    let mut at = 0;
    loop {
        let Some(header) = bytes.get(at..at + 5) else {
            return Read::More;
        };
        if header[0] != 22 {
            return Read::Refused("it isn't TLS");
        }
        let length = usize::from(u16::from_be_bytes([header[3], header[4]]));
        if length == 0 || length > 16_384 + 2_048 {
            return Read::Refused("it isn't TLS");
        }
        let Some(fragment) = bytes.get(at + 5..at + 5 + length) else {
            return Read::More;
        };
        message.extend_from_slice(fragment);
        at += 5 + length;
        if message.len() >= 4 {
            if message[0] != 1 {
                return Read::Refused("it didn't start a TLS handshake");
            }
            let size = usize::from(message[1]) << 16
                | usize::from(message[2]) << 8
                | usize::from(message[3]);
            if size + 4 > LONGEST {
                return Read::Refused("its TLS handshake is too long");
            }
            if message.len() >= size + 4 {
                return named(&message[4..size + 4]);
            }
        }
    }
}

/// The server name in a ClientHello's body.
fn named(body: &[u8]) -> Read {
    let refused = Read::Refused("its TLS handshake can't be read");
    let mut reader = Reader { bytes: body, at: 0 };
    // The version and the random.
    if reader.skip(2 + 32).is_none() {
        return refused;
    }
    // The session, the cipher suites and the compression methods.
    let skipped = reader
        .sized(1)
        .and_then(|_| reader.sized(2))
        .and_then(|_| reader.sized(1));
    if skipped.is_none() {
        return refused;
    }
    let Some(mut extensions) = reader.sized(2).map(|bytes| Reader { bytes, at: 0 }) else {
        return Read::Refused("it names no server");
    };
    while extensions.at < extensions.bytes.len() {
        let Some(kind) = extensions.number(2) else {
            return refused;
        };
        let Some(data) = extensions.sized(2) else {
            return refused;
        };
        if kind != 0 {
            continue;
        }
        let mut list = Reader { bytes: data, at: 0 };
        let Some(names) = list.sized(2) else {
            return refused;
        };
        let mut names = Reader {
            bytes: names,
            at: 0,
        };
        while names.at < names.bytes.len() {
            let Some(kind) = names.number(1) else {
                return refused;
            };
            let Some(name) = names.sized(2) else {
                return refused;
            };
            if kind == 0 {
                return match std::str::from_utf8(name) {
                    Ok(name) => Read::Name(plain(name)),
                    Err(_) => refused,
                };
            }
        }
    }
    Read::Refused("it names no server")
}

/// Reads a message's fields in turn.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn skip(&mut self, count: usize) -> Option<()> {
        self.bytes.get(self.at..self.at + count)?;
        self.at += count;
        Some(())
    }

    /// A big-endian number of `size` bytes.
    fn number(&mut self, size: usize) -> Option<usize> {
        let bytes = self.bytes.get(self.at..self.at + size)?;
        self.at += size;
        Some(
            bytes
                .iter()
                .fold(0, |out, byte| out << 8 | usize::from(*byte)),
        )
    }

    /// A field led by its length in `size` bytes.
    fn sized(&mut self, size: usize) -> Option<&'a [u8]> {
        let length = self.number(size)?;
        let field = self.bytes.get(self.at..self.at + length)?;
        self.at += length;
        Some(field)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A ClientHello naming `name`, when it names one, with an extension
    /// before the name's as clients send them, in one record or, with
    /// `split`, two.
    pub(crate) fn handshake(name: Option<&str>, split: bool) -> Vec<u8> {
        let mut extensions = Vec::new();
        // Supported groups first.
        extensions.extend_from_slice(&[0x00, 0x0a, 0x00, 0x04, 0x00, 0x02, 0x00, 0x1d]);
        if let Some(name) = name {
            let name = name.as_bytes();
            let entry = name.len() + 3;
            extensions.extend_from_slice(&[0x00, 0x00]);
            extensions.extend_from_slice(&u16::try_from(entry + 2).expect("short").to_be_bytes());
            extensions.extend_from_slice(&u16::try_from(entry).expect("short").to_be_bytes());
            extensions.push(0);
            extensions.extend_from_slice(&u16::try_from(name.len()).expect("short").to_be_bytes());
            extensions.extend_from_slice(name);
        }
        let mut body = vec![0x03, 0x03];
        body.extend_from_slice(&[7; 32]);
        body.extend_from_slice(&[32]);
        body.extend_from_slice(&[9; 32]);
        body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01, 0x01, 0x00]);
        body.extend_from_slice(
            &u16::try_from(extensions.len())
                .expect("short")
                .to_be_bytes(),
        );
        body.extend_from_slice(&extensions);
        let mut message = vec![1, 0];
        message.extend_from_slice(&u16::try_from(body.len()).expect("short").to_be_bytes());
        message.extend_from_slice(&body);
        let record = |fragment: &[u8]| {
            let mut out = vec![22, 3, 1];
            out.extend_from_slice(&u16::try_from(fragment.len()).expect("short").to_be_bytes());
            out.extend_from_slice(fragment);
            out
        };
        if split {
            let (first, second) = message.split_at(20);
            let mut out = record(first);
            out.extend_from_slice(&record(second));
            out
        } else {
            record(&message)
        }
    }

    #[test]
    fn the_name_a_handshake_asks_for_is_read() {
        let opening = handshake(Some("Fonts.Example.com"), false);
        assert_eq!(
            server_name(&opening),
            Read::Name("fonts.example.com".to_string())
        );
        let split = handshake(Some("fonts.example.com"), true);
        assert_eq!(
            server_name(&split),
            Read::Name("fonts.example.com".to_string())
        );
    }

    #[test]
    fn a_handshake_cut_short_needs_more() {
        let opening = handshake(Some("fonts.example.com"), true);
        for end in [0, 3, 5, 20, opening.len() - 1] {
            assert_eq!(server_name(&opening[..end]), Read::More, "{end}");
        }
    }

    #[test]
    fn a_handshake_naming_no_server_or_not_tls_is_refused() {
        assert_eq!(
            server_name(&handshake(None, false)),
            Read::Refused("it names no server")
        );
        assert_eq!(
            server_name(b"GET / HTTP/1.1\r\n\r\n"),
            Read::Refused("it isn't TLS")
        );
        // Extensions said to run past the handshake's end.
        let mut garbled = handshake(Some("fonts.example.com"), false);
        garbled[82..84].copy_from_slice(&[0xff, 0xff]);
        assert!(matches!(server_name(&garbled), Read::Refused(_)));
        // A record that isn't a handshake, or a handshake that isn't a
        // opening.
        let mut alert = handshake(Some("fonts.example.com"), false);
        alert[5] = 2;
        assert_eq!(
            server_name(&alert),
            Read::Refused("it didn't start a TLS handshake")
        );
    }
}
