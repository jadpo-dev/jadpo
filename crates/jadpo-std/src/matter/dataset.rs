//! A `Matter.ThreadDataset` (area 11, "Thread networks"; chunk MT9): a
//! Thread network's active operational dataset, all a device needs to
//! join it, as border routers and OpenThread's tools write one: its
//! MeshCoP TLVs in hexadecimal, each a type, a length and a value.
//!
//! [`read`] checks a dataset as OpenThread does (`otDatasetIsValid`) and
//! gives back its bytes exactly as they were written, the order and any
//! TLV it doesn't know included, since that is what a device is sent.
//! [`generate`] makes one for a new network.
//!
//! It holds the network key, so it is a secret: [`Dataset`]'s `Debug`
//! never shows it, and a [`Problem`] says what is wrong with a text and
//! nothing the text says.

use core::fmt;

/// The most bytes a dataset has (`OT_OPERATIONAL_DATASET_MAX_LENGTH`).
pub const MAX_BYTES: usize = 254;

/// The most hexadecimal digits a dataset's text has.
pub const MAX_DIGITS: usize = MAX_BYTES * 2;

/// The bytes [`read`] writes a dataset's into, which its caller owns, and
/// so wipes.
pub type Room = [u8; MAX_BYTES];

/// A part of a dataset that Jadpo reads, a MeshCoP TLV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    ActiveTimestamp,
    Channel,
    ChannelMask,
    ExtendedPanId,
    MeshLocalPrefix,
    NetworkKey,
    NetworkName,
    PanId,
    Pskc,
    SecurityPolicy,
}

/// The parts a device can't join a network without. A dataset may leave
/// out the rest, `PSKc`, the channel mask and the security policy: a
/// device has defaults for the last two and uses none of the three to
/// join.
const REQUIRED: [Part; 7] = [
    Part::NetworkKey,
    Part::Channel,
    Part::PanId,
    Part::ExtendedPanId,
    Part::NetworkName,
    Part::MeshLocalPrefix,
    Part::ActiveTimestamp,
];

/// The TLVs a pending dataset has beside an active one's: when it was
/// made, and how long until the network changes to it.
const PENDING: [u8; 2] = [51, 52];

/// The channels a 2.4 GHz radio has, all on page 0.
const CHANNELS: core::ops::RangeInclusive<u16> = 11..=26;

/// Those channels in a channel mask, whose first bit is channel 0.
const ALL_CHANNELS: u32 = 0x001f_ffe0;

/// The channels a generated network is on: those between the Wi-Fi
/// channels most networks use, 1, 6 and 11, and below 26, on which many
/// radios may send only faintly.
const QUIET_CHANNELS: [u8; 3] = [15, 20, 25];

/// The PAN ID that means every network, so none has it.
const BROADCAST_PAN_ID: u16 = 0xffff;

impl Part {
    const ALL: [Part; 10] = [
        Part::ActiveTimestamp,
        Part::Channel,
        Part::ChannelMask,
        Part::ExtendedPanId,
        Part::MeshLocalPrefix,
        Part::NetworkKey,
        Part::NetworkName,
        Part::PanId,
        Part::Pskc,
        Part::SecurityPolicy,
    ];

    /// Its TLV's type.
    pub fn number(self) -> u8 {
        match self {
            Part::Channel => 0,
            Part::PanId => 1,
            Part::ExtendedPanId => 2,
            Part::NetworkName => 3,
            Part::Pskc => 4,
            Part::NetworkKey => 5,
            Part::MeshLocalPrefix => 7,
            Part::SecurityPolicy => 12,
            Part::ActiveTimestamp => 14,
            Part::ChannelMask => 53,
        }
    }

    fn of(number: u8) -> Option<Part> {
        Part::ALL.into_iter().find(|part| part.number() == number)
    }

    /// What Thread calls it.
    pub fn name(self) -> &'static str {
        match self {
            Part::ActiveTimestamp => "active timestamp",
            Part::Channel => "channel",
            Part::ChannelMask => "channel mask",
            Part::ExtendedPanId => "extended PAN ID",
            Part::MeshLocalPrefix => "mesh-local prefix",
            Part::NetworkKey => "network key",
            Part::NetworkName => "network name",
            Part::PanId => "PAN ID",
            Part::Pskc => "PSKc",
            Part::SecurityPolicy => "security policy",
        }
    }

    /// What a value of it is.
    fn shape(self) -> &'static str {
        match self {
            Part::ActiveTimestamp => "8 bytes",
            Part::Channel => "11 to 26, on page 0",
            Part::ChannelMask => "at least one of channels 11 to 26",
            Part::ExtendedPanId => "8 bytes, not all 0 and not all 255",
            Part::MeshLocalPrefix => "8 bytes, the first `fd`",
            Part::NetworkKey | Part::Pskc => "16 bytes",
            Part::NetworkName => "1 to 16 bytes of text",
            Part::PanId => "2 bytes, and never `ffff`",
            Part::SecurityPolicy => "3 bytes or more",
        }
    }

    /// Whether `value` is one of it. As OpenThread does, a value may be
    /// longer than what is read of it, but for the name.
    fn takes(self, value: &[u8]) -> bool {
        match self {
            Part::ActiveTimestamp => value.len() >= 8,
            Part::NetworkKey | Part::Pskc => value.len() >= 16,
            Part::SecurityPolicy => value.len() >= 3,
            Part::Channel => value.first_chunk().is_some_and(|[page, high, low]| {
                *page == 0 && CHANNELS.contains(&u16::from_be_bytes([*high, *low]))
            }),
            Part::ChannelMask => channel_mask(value).is_some_and(|mask| mask != 0),
            Part::ExtendedPanId => value
                .first_chunk::<8>()
                .is_some_and(|id| *id != [0; 8] && *id != [0xff; 8]),
            Part::MeshLocalPrefix => value.len() >= 8 && value.first() == Some(&0xfd),
            Part::NetworkName => {
                (1..=16).contains(&value.len())
                    && core::str::from_utf8(value)
                        .is_ok_and(|name| !name.chars().any(char::is_control))
            }
            Part::PanId => value
                .first_chunk()
                .is_some_and(|id| u16::from_be_bytes(*id) != BROADCAST_PAN_ID),
        }
    }
}

/// The 2.4 GHz channels a channel mask names: entries of a page, how many
/// bytes its mask has, and the mask. `None` for one that isn't whole.
fn channel_mask(mut value: &[u8]) -> Option<u32> {
    let mut channels = 0;
    while let Some(([page, length], rest)) = value.split_first_chunk() {
        let (mask, rest) = rest.split_at_checked(usize::from(*length))?;
        if *page == 0 {
            channels |= u32::from_be_bytes(mask.try_into().ok()?) & ALL_CHANNELS;
        }
        value = rest;
    }
    value.is_empty().then_some(channels)
}

/// What is wrong with a text that isn't an active dataset; its `Display`
/// completes "The value ...", and says nothing the text does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not pairs of hexadecimal digits.
    NotHexadecimal,
    TooLong,
    /// It ends inside a TLV.
    CutShort,
    /// It gives a part twice; `None` for one Jadpo doesn't read.
    Twice(Option<Part>),
    Malformed(Part),
    Missing(Part),
    /// It is a pending dataset, one the network hasn't changed to.
    Pending,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NotHexadecimal => f.write_str(
                "isn't a Thread dataset, which is written as hexadecimal digits, two for each byte, with nothing between them",
            ),
            Problem::TooLong => write!(
                f,
                "is longer than a Thread dataset, which has at most {MAX_DIGITS} hexadecimal digits"
            ),
            Problem::CutShort => f.write_str(
                "isn't a whole Thread dataset: it ends partway through one of its parts",
            ),
            Problem::Twice(Some(part)) => {
                write!(f, "isn't a Thread dataset: it gives its {} twice", part.name())
            }
            Problem::Twice(None) => {
                f.write_str("isn't a Thread dataset: it gives one of its parts twice")
            }
            Problem::Malformed(part) => write!(
                f,
                "isn't a Thread dataset: its {} isn't {}",
                part.name(),
                part.shape()
            ),
            Problem::Missing(part) => write!(
                f,
                "isn't a whole Thread dataset: it has no {}, which a device needs to join",
                part.name()
            ),
            Problem::Pending => f.write_str(
                "is a pending Thread dataset, which the network hasn't changed to yet; its active one is what a device joins with",
            ),
        }
    }
}

impl core::error::Error for Problem {}

/// A dataset [`read`] has checked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Dataset<'r> {
    tlvs: &'r [u8],
    extended_pan_id: [u8; 8],
}

impl<'r> Dataset<'r> {
    /// Its bytes, as they were written.
    pub fn tlvs(&self) -> &'r [u8] {
        self.tlvs
    }

    /// The network's extended PAN ID, which Matter names it by.
    pub fn extended_pan_id(&self) -> [u8; 8] {
        self.extended_pan_id
    }
}

impl fmt::Debug for Dataset<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Dataset(<redacted>)")
    }
}

/// The dataset `text` writes, its bytes put in `room`.
pub fn read<'r>(text: &str, room: &'r mut Room) -> Result<Dataset<'r>, Problem> {
    if text.len() > MAX_DIGITS {
        return Err(Problem::TooLong);
    }
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if pairs.is_empty() || !rest.is_empty() {
        return Err(Problem::NotHexadecimal);
    }
    let digit = |byte: u8| char::from(byte).to_digit(16).map(|digit| digit as u8);
    let room = room.get_mut(..pairs.len()).ok_or(Problem::TooLong)?;
    for (byte, [high, low]) in room.iter_mut().zip(pairs) {
        *byte = match (digit(*high), digit(*low)) {
            (Some(high), Some(low)) => high << 4 | low,
            _ => return Err(Problem::NotHexadecimal),
        };
    }
    check(room)
}

/// What a setting's `text` breaks, if it isn't a dataset.
pub fn check_text(text: &str) -> Result<(), Problem> {
    read(text, &mut [0; MAX_BYTES]).map(|_| ())
}

/// `tlvs` as an active dataset.
fn check(tlvs: &[u8]) -> Result<Dataset<'_>, Problem> {
    let mut seen = [false; 256];
    let mut extended_pan_id = None;
    let mut rest = tlvs;
    while let Some((number, after)) = rest.split_first() {
        let (length, after) = after.split_first().ok_or(Problem::CutShort)?;
        let (value, after) = after
            .split_at_checked(usize::from(*length))
            .ok_or(Problem::CutShort)?;
        rest = after;
        let part = Part::of(*number);
        if let Some(seen) = seen.get_mut(usize::from(*number))
            && core::mem::replace(seen, true)
        {
            return Err(Problem::Twice(part));
        }
        let Some(part) = part else { continue };
        if !part.takes(value) {
            return Err(Problem::Malformed(part));
        }
        if part == Part::ExtendedPanId {
            extended_pan_id = value.first_chunk().copied();
        }
    }
    let has = |number: u8| seen.get(usize::from(number)) == Some(&true);
    if PENDING.into_iter().any(has) {
        return Err(Problem::Pending);
    }
    if let Some(part) = REQUIRED.into_iter().find(|part| !has(part.number())) {
        return Err(Problem::Missing(part));
    }
    Ok(Dataset {
        tlvs,
        extended_pan_id: extended_pan_id.ok_or(Problem::Missing(Part::ExtendedPanId))?,
    })
}

/// A new network's dataset, in hexadecimal: its key, `PSKc`, ids and
/// mesh-local prefix from `random`, which fills what it is given or says
/// that it can't, a channel of [`QUIET_CHANNELS`], a name that ends in its
/// PAN ID, and Thread's own defaults for the rest. `None` when `random`
/// gives nothing.
pub fn generate(random: &dyn Fn(&mut [u8]) -> bool) -> Option<String> {
    fn drawn<const N: usize>(random: &dyn Fn(&mut [u8]) -> bool) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        random(&mut bytes).then_some(bytes)
    }
    let pan_id = u16::from_be_bytes(drawn(random)?) % BROADCAST_PAN_ID;
    let [pick] = drawn(random)?;
    let channel = *QUIET_CHANNELS.get(usize::from(pick) % QUIET_CHANNELS.len())?;
    let mut prefix: [u8; 8] = drawn(random)?;
    prefix[0] = 0xfd;
    // A network that has only just begun: one second, no fraction.
    let begun = (1u64 << 16).to_be_bytes();
    // Its key changes every 672 hours, and its flags are OpenThread's own.
    let policy = [0x02, 0xa0, 0xf7, 0xf8];
    let [first, second, third, fourth] = ALL_CHANNELS.to_be_bytes();
    let name = format!("jadpo-{pan_id:04x}");
    let parts: [(Part, &[u8]); 10] = [
        (Part::ActiveTimestamp, &begun),
        (Part::Channel, &[0, 0, channel]),
        (Part::ChannelMask, &[0, 4, first, second, third, fourth]),
        (Part::ExtendedPanId, &drawn::<8>(random)?),
        (Part::MeshLocalPrefix, &prefix),
        (Part::NetworkKey, &drawn::<16>(random)?),
        (Part::NetworkName, name.as_bytes()),
        (Part::PanId, &pan_id.to_be_bytes()),
        (Part::Pskc, &drawn::<16>(random)?),
        (Part::SecurityPolicy, &policy),
    ];
    let mut text = String::with_capacity(MAX_DIGITS);
    for (part, value) in parts {
        let length = u8::try_from(value.len()).ok()?;
        for byte in [part.number(), length].iter().chain(value) {
            text.push(char::from_digit(u32::from(byte >> 4), 16)?);
            text.push(char::from_digit(u32::from(byte & 0xf), 16)?);
        }
    }
    // A generator that gives all 0 or all 255 makes no network.
    check_text(&text).is_ok().then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes no other run has.
    fn random(bytes: &mut [u8]) -> bool {
        getrandom::fill(bytes).is_ok()
    }

    fn generated() -> String {
        generate(&random).expect("a dataset")
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn bytes(text: &str) -> Vec<u8> {
        read(text, &mut [0; MAX_BYTES])
            .expect("a dataset")
            .tlvs()
            .to_vec()
    }

    /// A dataset's TLVs, each with its type and value.
    fn parts(text: &str) -> Vec<(u8, Vec<u8>)> {
        let bytes = bytes(text);
        let mut rest = bytes.as_slice();
        let mut parts = Vec::new();
        while let [number, length, after @ ..] = rest {
            let (value, after) = after.split_at(usize::from(*length));
            parts.push((*number, value.to_vec()));
            rest = after;
        }
        parts
    }

    fn written(parts: &[(u8, Vec<u8>)]) -> String {
        parts
            .iter()
            .map(|(number, value)| format!("{number:02x}{:02x}{}", value.len(), hex(value)))
            .collect()
    }

    /// A generated dataset whose `part` is `value`.
    fn with(part: Part, value: &[u8]) -> String {
        let mut parts = parts(&generated());
        for (number, known) in &mut parts {
            if *number == part.number() {
                *known = value.to_vec();
            }
        }
        written(&parts)
    }

    #[test]
    fn a_generated_dataset_has_every_part_and_reads_back() {
        for _ in 0..200 {
            let text = generated();
            let parts = parts(&text);
            assert_eq!(parts.len(), Part::ALL.len());
            let value = |part: Part| {
                let found = parts.iter().find(|(number, _)| *number == part.number());
                found.expect("the part").1.clone()
            };
            let channel = value(Part::Channel);
            assert!(QUIET_CHANNELS.contains(&channel[2]), "{channel:?}");
            assert_eq!(value(Part::MeshLocalPrefix)[0], 0xfd);
            assert_eq!(
                value(Part::NetworkName),
                format!("jadpo-{}", hex(&value(Part::PanId))).into_bytes()
            );
            let mut room = [0; MAX_BYTES];
            let dataset = read(&text, &mut room).expect("it reads");
            assert_eq!(
                dataset.extended_pan_id().to_vec(),
                value(Part::ExtendedPanId)
            );
            assert_eq!(hex(dataset.tlvs()), text);
        }
    }

    #[test]
    fn no_two_generated_datasets_share_a_key() {
        let (one, other) = (parts(&generated()), parts(&generated()));
        for part in [Part::NetworkKey, Part::Pskc, Part::ExtendedPanId] {
            let of = |parts: &[(u8, Vec<u8>)]| {
                let found = parts.iter().find(|(number, _)| *number == part.number());
                found.expect("the part").1.clone()
            };
            assert_ne!(of(&one), of(&other), "{}", part.name());
        }
    }

    #[test]
    fn a_machine_without_randomness_makes_no_dataset() {
        assert_eq!(generate(&|_| false), None);
        for stuck in [0, 0xff] {
            let same = |bytes: &mut [u8]| {
                bytes.fill(stuck);
                true
            };
            assert_eq!(generate(&same), None);
        }
    }

    /// Order, case and parts Jadpo doesn't know: a network's dataset is
    /// its own, and a device is sent the bytes its owner copied.
    #[test]
    fn a_dataset_is_written_back_byte_for_byte() {
        let mut parts = parts(&generated());
        parts.reverse();
        // A wake-up channel, a part newer than this reader, and an empty
        // one of a type nobody has given a meaning.
        parts.insert(3, (74, vec![0, 0, 25]));
        parts.push((200, Vec::new()));
        let text = written(&parts);
        assert_eq!(hex(&bytes(&text)), text);
        assert_eq!(bytes(&text.to_uppercase()), bytes(&text));
    }

    #[test]
    fn a_missing_part_is_named() {
        for part in Part::ALL {
            let mut parts = parts(&generated());
            parts.retain(|(number, _)| *number != part.number());
            let read = check_text(&written(&parts));
            if REQUIRED.contains(&part) {
                assert_eq!(read, Err(Problem::Missing(part)));
            } else {
                assert_eq!(read, Ok(()), "{}", part.name());
            }
        }
    }

    #[test]
    fn a_part_given_twice_is_refused() {
        for part in Part::ALL {
            let mut parts = parts(&generated());
            let again = parts.iter().find(|(number, _)| *number == part.number());
            parts.push(again.expect("the part").clone());
            assert_eq!(
                check_text(&written(&parts)),
                Err(Problem::Twice(Some(part)))
            );
        }
        let mut parts = parts(&generated());
        parts.extend([(200, vec![1]), (200, vec![2])]);
        assert_eq!(check_text(&written(&parts)), Err(Problem::Twice(None)));
    }

    #[test]
    fn a_malformed_part_is_named() {
        let malformed: [(Part, &[&[u8]]); 8] = [
            (Part::ActiveTimestamp, &[&[], &[0; 7]]),
            (
                Part::Channel,
                &[&[0, 0], &[0, 0, 10], &[0, 0, 27], &[0, 1, 15], &[2, 0, 15]],
            ),
            (
                Part::ChannelMask,
                &[
                    &[],
                    &[0],
                    &[0, 4, 0, 0x1f, 0xff],
                    &[0, 3, 0, 0x1f, 0xff],
                    &[0, 4, 0, 0, 0, 0],
                    &[0, 4, 0xff, 0xe0, 0, 0x1f],
                    &[2, 4, 0, 0x1f, 0xff, 0xe0],
                    &[0, 4, 0, 0x1f, 0xff, 0xe0, 2],
                ],
            ),
            (Part::ExtendedPanId, &[&[1; 7], &[0; 8], &[0xff; 8]]),
            (Part::MeshLocalPrefix, &[&[0xfd; 7], &[0xfc; 8], &[0x20; 8]]),
            (
                Part::NetworkName,
                &[&[], &[b'n'; 17], &[0xc3], b"new\nline", &[b'n', 0]],
            ),
            (Part::PanId, &[&[1], &[0xff, 0xff]]),
            (Part::SecurityPolicy, &[&[], &[2, 0xa0]]),
        ];
        for (part, values) in malformed {
            for value in values {
                assert_eq!(
                    check_text(&with(part, value)),
                    Err(Problem::Malformed(part)),
                    "{value:?}"
                );
            }
        }
    }

    #[test]
    fn a_key_of_another_length_is_malformed() {
        let mut key = [0; 17];
        assert!(random(&mut key));
        for part in [Part::NetworkKey, Part::Pskc] {
            assert_eq!(check_text(&with(part, &key[..16])), Ok(()));
        }
        for (part, length) in [
            (Part::NetworkKey, 0),
            (Part::NetworkKey, 15),
            (Part::Pskc, 15),
        ] {
            assert_eq!(
                check_text(&with(part, &key[..length])),
                Err(Problem::Malformed(part)),
                "{length}"
            );
        }
    }

    #[test]
    fn a_channel_mask_may_name_other_pages_too() {
        let mask = [2, 2, 0xff, 0xff, 0, 4, 0, 0x10, 0, 0];
        assert_eq!(check_text(&with(Part::ChannelMask, &mask)), Ok(()));
    }

    /// A dataset cut anywhere never reads as one, but where what is gone
    /// is a part a device can do without.
    #[test]
    fn a_dataset_cut_short_is_refused() {
        let text = generated();
        for end in 0..text.len() {
            match check_text(&text[..end]) {
                // The security policy, 6 bytes, and the PSKc's 18.
                Ok(()) => assert!([12, 48].contains(&(text.len() - end)), "{end}"),
                Err(problem) => assert_eq!(
                    problem == Problem::NotHexadecimal,
                    end == 0 || end % 2 == 1,
                    "{end}: {problem:?}"
                ),
            }
        }
        let inside_the_key = text.len() - 100;
        assert_eq!(check_text(&text[..inside_the_key]), Err(Problem::CutShort));
    }

    #[test]
    fn a_text_that_isnt_hexadecimal_or_is_too_long_is_refused() {
        let text = generated();
        for wrong in [
            String::new(),
            format!("0x{text}"),
            format!("{text} "),
            format!("{} {}", &text[..4], &text[4..]),
            format!("{text}é"),
            "g".repeat(200),
            "+1".repeat(100),
        ] {
            assert_eq!(check_text(&wrong), Err(Problem::NotHexadecimal));
        }
        // As long as a dataset is, and a byte longer.
        let room = MAX_BYTES - text.len() / 2 - 2;
        let mut parts = parts(&text);
        parts.push((200, vec![7; room]));
        assert_eq!(check_text(&written(&parts)), Ok(()));
        parts.pop();
        parts.push((200, vec![7; room + 1]));
        assert_eq!(check_text(&written(&parts)), Err(Problem::TooLong));
        assert_eq!(check_text(&"0".repeat(1 << 20)), Err(Problem::TooLong));
    }

    #[test]
    fn a_pending_dataset_isnt_what_a_device_joins_with() {
        let mut parts = parts(&generated());
        parts.push((51, vec![0, 0, 0, 0, 0, 2, 0, 0]));
        parts.push((52, vec![0, 0, 0x75, 0x30]));
        assert_eq!(check_text(&written(&parts)), Err(Problem::Pending));
    }

    #[test]
    fn nothing_shows_what_a_dataset_says() {
        let text = generated();
        let mut room = [0; MAX_BYTES];
        let dataset = read(&text, &mut room).expect("it reads");
        assert_eq!(format!("{dataset:?}"), "Dataset(<redacted>)");
    }
}
