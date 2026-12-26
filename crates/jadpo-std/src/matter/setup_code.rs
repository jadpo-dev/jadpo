//! A `Matter.SetupCode` (area 11, "Pairing a device"; chunk MT3): the
//! code a device or an app shows for pairing, either its manual digits
//! or the text of its QR code, read into the passcode that opens a PASE
//! session and the discriminator the device advertises.
//!
//! - **The manual code** (Matter Core 5.1.4.1): 11 digits, or 21 with
//!   the vendor and product ids, the last a Verhoeff check digit. A
//!   person may type it grouped, `3497-011-2332`, so `-` and spaces are
//!   ignored. It carries the discriminator's upper four bits only.
//! - **The QR code's text** (Matter Core 5.1.3): `MT:` and then Base-38
//!   of the payload, its version, vendor and product ids, commissioning
//!   flow, discovery capabilities, the whole twelve-bit discriminator and
//!   the passcode, least significant bit first; any optional data after
//!   it is read past.
//!
//! The passcode is a secret: [`SetupCodeParts`]'s `Debug` never shows it,
//! and no error names the text it was read from.

use core::fmt;

/// What a setup code says.
#[derive(Clone, PartialEq, Eq)]
pub struct SetupCodeParts {
    /// The passcode, 1 to 99,999,998, never one of the codes Matter
    /// forbids for being easy to guess.
    pub passcode: u32,
    pub discriminator: Discriminator,
    /// The vendor and product ids, when the code carries them: a 21-digit
    /// manual code, or a QR code whose ids aren't zero.
    pub vendor_product: Option<(u16, u16)>,
}

/// The discriminator a code names: the whole of it from a QR code, its
/// upper four bits from a manual code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Discriminator {
    /// All twelve bits.
    Long(u16),
    /// The upper four bits.
    Short(u8),
}

impl Discriminator {
    /// Whether a device advertising the twelve-bit `long` is the one this
    /// names.
    pub fn matches(self, long: u16) -> bool {
        match self {
            Discriminator::Long(own) => own == long,
            Discriminator::Short(own) => u16::from(own) == long >> 8,
        }
    }
}

impl fmt::Display for Discriminator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Discriminator::Long(long) => write!(f, "{long}"),
            Discriminator::Short(short) => write!(f, "{short} (short)"),
        }
    }
}

impl fmt::Debug for SetupCodeParts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SetupCodeParts")
            .field("passcode", &"<redacted>")
            .field("discriminator", &self.discriminator)
            .field("vendor_product", &self.vendor_product)
            .finish()
    }
}

/// The passcodes Matter forbids (Matter Core 5.1.7.1): all one digit
/// repeated, and the two runs.
const FORBIDDEN: [u32; 12] = [
    0, 11_111_111, 22_222_222, 33_333_333, 44_444_444, 55_555_555, 66_666_666, 77_777_777,
    88_888_888, 99_999_999, 12_345_678, 87_654_321,
];

/// Whether `passcode` is one a device may have.
pub fn passcode_ok(passcode: u32) -> bool {
    (1..=99_999_998).contains(&passcode) && !FORBIDDEN.contains(&passcode)
}

/// The most characters a setup code's text has: a QR code's with room for
/// its optional data, which is read past.
pub const MAX_LENGTH: usize = 512;

/// What a setup code's text says, or `None` for text that isn't one.
pub fn parse(text: &str) -> Option<SetupCodeParts> {
    if text.len() > MAX_LENGTH {
        return None;
    }
    let parts = match text.strip_prefix("MT:") {
        Some(body) => qr(body)?,
        None => manual(text)?,
    };
    passcode_ok(parts.passcode).then_some(parts)
}

/// Whether `text` is a setup code.
pub fn is_setup_code(text: &str) -> bool {
    parse(text).is_some()
}

fn manual(text: &str) -> Option<SetupCodeParts> {
    let mut digits = [0u8; 21];
    let mut count = 0;
    for ch in text.chars() {
        match ch {
            '-' | ' ' => continue,
            '0'..='9' => {
                *digits.get_mut(count)? = ch as u8 - b'0';
                count += 1;
            }
            _ => return None,
        }
    }
    let digits = digits.get(..count)?;
    let long = match count {
        11 => false,
        21 => true,
        _ => return None,
    };
    if !verhoeff_ok(digits) {
        return None;
    }
    let number = |from: usize, len: usize| {
        digits.get(from..from + len).map(|part| {
            part.iter()
                .fold(0u32, |sum, digit| sum * 10 + u32::from(*digit))
        })
    };
    let first = number(0, 1)?;
    // A first digit of 8 or 9 is a later version's.
    if first > 7 || ((first >> 2) == 1) != long {
        return None;
    }
    let second = number(1, 5)?;
    let last = number(6, 4)?;
    if second > 0xFFFF {
        return None;
    }
    let short = ((first & 0b11) << 2) | (second >> 14);
    let passcode = (second & 0x3FFF) | (last << 14);
    let vendor_product = if long {
        let vendor = u16::try_from(number(10, 5)?).ok()?;
        let product = u16::try_from(number(15, 5)?).ok()?;
        Some((vendor, product))
    } else {
        None
    };
    Some(SetupCodeParts {
        passcode,
        discriminator: Discriminator::Short(u8::try_from(short).ok()?),
        vendor_product,
    })
}

const BASE38: &[u8; 38] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-.";

/// The payload's fixed part: 88 bits.
const PAYLOAD_BYTES: usize = 11;

fn qr(body: &str) -> Option<SetupCodeParts> {
    let mut bytes = Vec::with_capacity(body.len() * 3 / 5 + 2);
    let chars = body.as_bytes();
    for chunk in chars.chunks(5) {
        let out = match chunk.len() {
            5 => 3,
            4 => 2,
            2 => 1,
            _ => return None,
        };
        let mut value: u32 = 0;
        for &ch in chunk.iter().rev() {
            let digit = BASE38.iter().position(|known| *known == ch)?;
            value = value
                .checked_mul(38)?
                .checked_add(u32::try_from(digit).ok()?)?;
        }
        if value >> (8 * out) != 0 {
            return None;
        }
        for at in 0..out {
            bytes.push((value >> (8 * at)) as u8);
        }
    }
    if bytes.len() < PAYLOAD_BYTES {
        return None;
    }
    let mut reader = Bits {
        bytes: &bytes,
        at: 0,
    };
    let version = reader.take(3)?;
    let vendor = reader.take(16)? as u16;
    let product = reader.take(16)? as u16;
    let flow = reader.take(2)?;
    let capabilities = reader.take(8)?;
    let discriminator = reader.take(12)? as u16;
    let passcode = reader.take(27)?;
    let _padding = reader.take(4)?;
    // Version 0 is the only one defined; flow 3 is reserved; a code that
    // names no way to find the device is no code.
    if version != 0 || flow == 3 || capabilities == 0 {
        return None;
    }
    Some(SetupCodeParts {
        passcode,
        discriminator: Discriminator::Long(discriminator),
        vendor_product: (vendor != 0 || product != 0).then_some((vendor, product)),
    })
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `count` bits, least significant first.
    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0u32;
        for bit in 0..count {
            let at = self.at + bit;
            let byte = self.bytes.get(at / 8)?;
            value |= u32::from((byte >> (at % 8)) & 1) << bit;
        }
        self.at += count;
        Some(value)
    }
}

const VERHOEFF_D: [[u8; 10]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
    [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
    [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
    [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
    [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
    [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
    [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
    [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
    [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
];

const VERHOEFF_P: [[u8; 10]; 8] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
    [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
    [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
    [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
    [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
    [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
    [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
];

/// Whether `digits`, its check digit last, passes Verhoeff's check.
fn verhoeff_ok(digits: &[u8]) -> bool {
    let mut check = 0u8;
    for (at, digit) in digits.iter().rev().enumerate() {
        let permuted = VERHOEFF_P
            .get(at % 8)
            .and_then(|row| row.get(usize::from(*digit)));
        let next = permuted.and_then(|permuted| {
            VERHOEFF_D
                .get(usize::from(check))
                .and_then(|row| row.get(usize::from(*permuted)))
        });
        let Some(next) = next else {
            return false;
        };
        check = *next;
    }
    check == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    // The CSA's example device: passcode 20202021, discriminator 3840,
    // vendor 0xFFF1 and product 0x8000, as its label prints them
    // (connectedhomeip's `SetupPayload` tests).
    const PASSCODE: u32 = 20_202_021;

    #[test]
    fn the_examples_manual_code_reads() {
        let parts = parse("34970112332").unwrap();
        assert_eq!(parts.passcode, PASSCODE);
        assert_eq!(parts.discriminator, Discriminator::Short(15));
        assert!(parts.discriminator.matches(3840));
        assert!(!parts.discriminator.matches(3001 & 0x0FF));
        assert_eq!(parts.vendor_product, None);
        // Grouped as a person types it.
        assert_eq!(parse("3497-011-2332"), Some(parts));
    }

    #[test]
    fn the_examples_qr_code_reads() {
        let parts = parse("MT:Y.K9042C00KA0648G00").unwrap();
        assert_eq!(parts.passcode, PASSCODE);
        assert_eq!(parts.discriminator, Discriminator::Long(3840));
        assert_eq!(parts.vendor_product, Some((0xFFF1, 0x8000)));
    }

    #[test]
    fn rs_matters_own_codes_read() {
        // What rs-matter 0.5.1 prints for the test rig's virtual device
        // with discriminator 3001 and the default passcode.
        let manual = parse("24970112330").unwrap();
        assert_eq!(manual.passcode, PASSCODE);
        assert!(manual.discriminator.matches(3001));
        let qr = parse("MT:-24J0IRV01T70648G00").unwrap();
        assert_eq!(qr.passcode, PASSCODE);
        assert_eq!(qr.discriminator, Discriminator::Long(3001));
        assert_eq!(qr.vendor_product, Some((0xFFF1, 0x8001)));
    }

    #[test]
    fn a_long_manual_code_carries_its_ids() {
        let parts = parse("749701123365521327694").unwrap();
        assert_eq!(parts.passcode, PASSCODE);
        assert_eq!(parts.vendor_product, Some((65521, 32769)));
    }

    #[test]
    fn a_mistyped_digit_fails_the_check() {
        assert!(parse("34970112333").is_none());
        assert!(parse("34970112323").is_none());
        assert!(parse("3497011233").is_none());
        assert!(parse("349701123320").is_none());
        assert!(parse("3497O112332").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn a_qr_code_that_doesnt_decode_isnt_one() {
        assert!(parse("MT:").is_none());
        assert!(parse("MT:Y.K9042C00KA0648G0").is_none());
        assert!(parse("MT:y.K9042C00KA0648G00").is_none());
        assert!(parse("MT:Y.K9042C00KA0648G00!").is_none());
        assert!(parse(&format!("MT:{}", "0".repeat(600))).is_none());
    }

    #[test]
    fn a_forbidden_passcode_is_refused() {
        assert!(!passcode_ok(11_111_111));
        assert!(!passcode_ok(12_345_678));
        assert!(!passcode_ok(0));
        assert!(!passcode_ok(99_999_999));
        assert!(!passcode_ok(100_000_000));
        assert!(passcode_ok(PASSCODE));
    }

    #[test]
    fn debug_never_shows_the_passcode() {
        let shown = format!("{:?}", parse("34970112332").unwrap());
        assert!(!shown.contains("20202021"), "{shown}");
        assert!(shown.contains("redacted"));
    }
}
