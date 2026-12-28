//! Spinel, how a host asks a radio co-processor what it is (OpenThread's
//! `src/lib/spinel`): a header byte, a command, a property and its value,
//! the two numbers packed seven bits a byte. Only what [`crate::probe`]
//! asks before OpenThread has the radio is here, and what tells
//! [`crate::link`] that the radio reset; OpenThread's own side of Spinel
//! drives it from then on.
//!
//! Everything read is a stranger's: a frame that doesn't read is `None`,
//! and no text is given on with characters a terminal would act on.

/// The major version of Spinel that OpenThread's co-processors speak
/// (`SPINEL_PROTOCOL_VERSION_THREAD_MAJOR`), and the only one Jadpo does.
pub const MAJOR: u32 = 4;

/// The status a radio gives for a reset: from the first to before the
/// second (`SPINEL_STATUS_RESET__BEGIN` and `__END`).
const RESET: std::ops::Range<u32> = 112..128;

const COMMAND_RESET: u8 = 1;
const COMMAND_GET: u8 = 2;
const COMMAND_IS: u32 = 6;

/// The kind of reset asked for: the radio's stack, its USB connection kept
/// (`SPINEL_RESET_STACK`).
const RESET_STACK: u8 = 2;

/// What marks a header byte: the top two bits, `10`.
const HEADER: u8 = 0x80;

/// A property a radio is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    LastStatus = 0,
    ProtocolVersion = 1,
    /// Its firmware's name and version, as text.
    Firmware = 2,
    Capabilities = 5,
}

/// The capabilities a radio co-processor has: it is a radio alone
/// (`SPINEL_CAP_CONFIG_RADIO`), whose host sends and receives whole
/// frames through it (`SPINEL_CAP_MAC_RAW`).
const CONFIG_RADIO: u32 = 34;
const MAC_RAW: u32 = 513;

/// One frame a radio sent, giving a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told<'a> {
    /// The number of the request it answers; 0 when it answers none.
    pub request: u8,
    pub property: u32,
    pub value: &'a [u8],
}

/// The number at the start of `bytes`, packed seven bits a byte with the
/// lowest first, and what follows it: at most three bytes, as Spinel's
/// numbers are.
pub fn number(bytes: &[u8]) -> Option<(u32, &[u8])> {
    let mut value = 0;
    for (at, &byte) in bytes.iter().enumerate().take(3) {
        value |= u32::from(byte & 0x7F) << (7 * at);
        if byte & 0x80 == 0 {
            return Some((value, bytes.get(at + 1..)?));
        }
    }
    None
}

/// The property's value `frame` gives, unless it is another command or no
/// Spinel at all.
pub fn read(frame: &[u8]) -> Option<Told<'_>> {
    let (&header, rest) = frame.split_first()?;
    if header & 0xC0 != HEADER {
        return None;
    }
    let (command, rest) = number(rest)?;
    let (property, value) = number(rest)?;
    (command == COMMAND_IS).then_some(Told {
        request: header & 0x0F,
        property,
        value,
    })
}

/// Asks a radio to reset its stack.
pub fn reset() -> [u8; 3] {
    [HEADER, COMMAND_RESET, RESET_STACK]
}

/// Asks a radio for `property`, as request `request`, 1 to 15.
pub fn get(request: u8, property: Property) -> [u8; 3] {
    [HEADER | (request & 0x0F), COMMAND_GET, property as u8]
}

impl Told<'_> {
    /// Whether it says that the radio has just reset.
    pub fn is_reset(&self) -> bool {
        self.property == Property::LastStatus as u32
            && number(self.value).is_some_and(|(status, _)| RESET.contains(&status))
    }

    /// The protocol version it gives, major and minor.
    pub fn version(&self) -> Option<(u32, u32)> {
        let (major, rest) = number(self.value)?;
        let (minor, _) = number(rest)?;
        Some((major, minor))
    }

    /// Whether the capabilities it lists are a radio co-processor's.
    pub fn is_radio(&self) -> bool {
        let (mut radio, mut raw) = (false, false);
        let mut rest = self.value;
        while let Some((capability, after)) = number(rest) {
            radio |= capability == CONFIG_RADIO;
            raw |= capability == MAC_RAW;
            rest = after;
        }
        radio && raw
    }

    /// The text it gives, up to its first zero byte.
    pub fn text(&self) -> String {
        shown(self.value.split(|&byte| byte == 0).next().unwrap_or(&[]))
    }
}

/// The most characters of a radio's own words that are shown.
pub const TEXT_MAX: usize = 120;

/// A radio's own words `bytes`, fit to show: printable ASCII only, any
/// other byte a space, at most [`TEXT_MAX`] characters.
pub fn shown(bytes: &[u8]) -> String {
    let text: String = bytes
        .iter()
        .take(TEXT_MAX)
        .map(|&byte| match byte {
            b' '..=b'~' => char::from(byte),
            _ => ' ',
        })
        .collect();
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_spinel_packs_them() {
        assert_eq!(number(&[0x22]), Some((34, &[][..])));
        assert_eq!(number(&[0x81, 0x04, 9]), Some((513, &[9][..])));
        assert_eq!(number(&[0xFF, 0xFF, 0x7F]), Some((2_097_151, &[][..])));
        for unread in [&[][..], &[0x81], &[0x80, 0x80, 0x80, 0x01]] {
            assert_eq!(number(unread), None, "{unread:02x?}");
        }
    }

    #[test]
    fn a_radio_is_told_from_another_co_processor_by_its_capabilities() {
        let told = |value| Told {
            request: 1,
            property: Property::Capabilities as u32,
            value,
        };
        assert!(told(&[0x05, 0x22, 0x81, 0x04]).is_radio());
        // A whole Thread device, which runs its own network.
        assert!(!told(&[0x05, 0x21, 0x81, 0x04]).is_radio());
        assert!(!told(&[0x22]).is_radio());
        assert!(!told(&[0x81]).is_radio());
    }

    #[test]
    fn a_reset_is_heard_and_nothing_else_is_taken_for_one() {
        assert!(read(&[0x80, 6, 0, 114]).unwrap().is_reset());
        assert!(!read(&[0x80, 6, 0, 0]).unwrap().is_reset());
        assert!(!read(&[0x80, 6, 1, 114]).unwrap().is_reset());
        // Another command, another protocol's header, and half a frame.
        for unread in [&[0x80, 2, 0][..], &[0x00, 6, 0, 114], &[0x80, 6], &[]] {
            assert_eq!(read(unread), None, "{unread:02x?}");
        }
    }

    #[test]
    fn a_radios_words_are_shown_without_control_characters() {
        let told = Told {
            request: 1,
            property: Property::Firmware as u32,
            value: b"OPENTHREAD/1\x1b[31m; X\r\n\0secret",
        };
        assert_eq!(told.text(), "OPENTHREAD/1 [31m; X");
        assert_eq!(shown(&[b'a'; 1000]).len(), TEXT_MAX);
        assert_eq!(shown("é\u{202E}".as_bytes()), "");
    }
}
