//! HDLC-lite, how Spinel's frames are put on a serial line (RFC 1662's
//! octet stuffing, as OpenThread's co-processors do it): each frame
//! between two [`FLAG`]s, with its CRC-16 after it, and a byte that would
//! read as the line's own written as [`ESCAPE`] and the byte with one bit
//! turned.
//!
//! What comes in is a stranger's: a frame longer than [`FRAME_MAX`] or
//! with a wrong checksum is dropped and reading goes on at the next flag,
//! so no bytes make [`Decoder`] hold more than that or stop.

/// What a frame starts and ends with.
pub const FLAG: u8 = 0x7E;

/// What stands before a byte that was changed.
pub const ESCAPE: u8 = 0x7D;

/// What an escaped byte is changed by.
const TURNED: u8 = 0x20;

/// The longest frame read or written, without its checksum: OpenThread's
/// `SPINEL_FRAME_MAX_SIZE`.
pub const FRAME_MAX: usize = 1300;

/// A checksum's length.
const CHECK: usize = 2;

/// Whether `byte` is escaped: the line's own two, the two some serial
/// drivers take as flow control, and the one OpenThread keeps for a
/// vendor's use.
fn escaped(byte: u8) -> bool {
    matches!(byte, FLAG | ESCAPE | 0x11 | 0x13 | 0xF8)
}

/// CRC-16/X-25 carried on over `byte`.
fn carried(sum: u16, byte: u8) -> u16 {
    (0..8).fold(sum ^ u16::from(byte), |sum, _| {
        if sum & 1 == 1 {
            (sum >> 1) ^ 0x8408
        } else {
            sum >> 1
        }
    })
}

/// `bytes`' checksum, as it follows them.
fn check(bytes: &[u8]) -> [u8; CHECK] {
    let sum = bytes.iter().fold(0xFFFF, |sum, &byte| carried(sum, byte));
    (!sum).to_le_bytes()
}

/// The longest a frame of `length` bytes is on the line: each byte of it
/// and its checksum escaped, between two flags.
const fn longest(length: usize) -> usize {
    2 * (length + CHECK) + 2
}

/// `frame` as it goes on the line, a flag at each end: the first ends
/// whatever half a frame the other side holds. Its room is made for every
/// byte escaped, so it never moves as it grows, which would leave a copy
/// behind that whoever wipes this one can't reach.
pub fn encoded(frame: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(longest(frame.len()));
    out.push(FLAG);
    for &byte in frame.iter().chain(&check(frame)) {
        if escaped(byte) {
            out.extend([ESCAPE, byte ^ TURNED]);
        } else {
            out.push(byte);
        }
    }
    out.push(FLAG);
    out
}

/// Reads frames from a line, a byte at a time.
#[derive(Debug, Default)]
pub struct Decoder {
    held: Vec<u8>,
    /// The byte before was [`ESCAPE`].
    turned: bool,
    /// What is held is no frame: too long.
    spoiled: bool,
}

impl Decoder {
    /// Takes `byte`: the frame it ended, without its checksum, when that
    /// was right.
    pub fn take(&mut self, byte: u8) -> Option<Vec<u8>> {
        if byte == FLAG {
            return self.ended();
        }
        if byte == ESCAPE {
            self.turned = true;
            return None;
        }
        let byte = if std::mem::take(&mut self.turned) {
            byte ^ TURNED
        } else {
            byte
        };
        if self.held.len() < FRAME_MAX + CHECK {
            self.held.push(byte);
        } else {
            self.spoiled = true;
        }
        None
    }

    /// What was held as a flag came, and nothing held after it.
    fn ended(&mut self) -> Option<Vec<u8>> {
        let mut frame = std::mem::take(&mut self.held);
        let spoiled = std::mem::take(&mut self.spoiled);
        let cut = std::mem::take(&mut self.turned);
        let (body, sum) = frame.split_last_chunk::<CHECK>()?;
        if spoiled || cut || body.is_empty() || check(body) != *sum {
            return None;
        }
        frame.truncate(frame.len() - CHECK);
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(line: &[u8]) -> Vec<Vec<u8>> {
        let mut decoder = Decoder::default();
        line.iter().filter_map(|&byte| decoder.take(byte)).collect()
    }

    /// CRC-16/X-25's published check value, over "123456789".
    #[test]
    fn the_checksum_is_the_published_one() {
        assert_eq!(check(b"123456789"), 0x906E_u16.to_le_bytes());
    }

    #[test]
    fn a_frame_comes_back_as_it_went() {
        let every: Vec<u8> = (0..=255).collect();
        for frame in [&b"\x80\x01\x02"[..], &every, &[FLAG; 40], &[0; FRAME_MAX]] {
            let line = encoded(frame);
            assert_eq!(frames(&line), [frame.to_vec()]);
            let inside = &line[1..line.len() - 1];
            assert!(!inside.contains(&FLAG), "{line:02x?}");
            assert!(line.len() <= longest(frame.len()), "it outgrew its room");
        }
    }

    #[test]
    fn frames_share_a_flag_and_noise_between_them_is_dropped() {
        let mut line = b"noise".to_vec();
        line.extend(encoded(b"one"));
        line.extend(&encoded(b"two")[1..]);
        line.extend(b"\x7D\x7Eno");
        line.extend(encoded(b"three"));
        assert_eq!(
            frames(&line),
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
    }

    #[test]
    fn a_changed_or_overlong_frame_is_dropped_and_the_next_one_read() {
        let mut line = encoded(b"changed");
        line[3] ^= 1;
        line.extend(encoded(&[1; FRAME_MAX + 1]));
        line.extend([2; 10 * FRAME_MAX]);
        line.extend(encoded(b"after"));
        assert_eq!(frames(&line), [b"after".to_vec()]);
    }

    #[test]
    fn no_more_than_a_frame_is_held() {
        let mut decoder = Decoder::default();
        for _ in 0..10 * FRAME_MAX {
            assert_eq!(decoder.take(0xAA), None);
        }
        assert!(decoder.held.len() <= FRAME_MAX + CHECK);
    }
}
