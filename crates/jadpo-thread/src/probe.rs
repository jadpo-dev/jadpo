//! What a serial device is, asked before OpenThread is given it (area 11,
//! "Radios Jadpo works with"): a radio on OpenThread's co-processor
//! firmware, whose version of Spinel Jadpo speaks, or a [`Refusal`]
//! naming what was found instead.
//!
//! At each speed Spinel is asked first. A device that doesn't answer it is
//! asked, in their own words, whether it is the firmware sticks are most
//! often sold with: Silicon Labs' Zigbee firmware (EZSP, over ASH), its
//! multiprotocol firmware (CPC) or Texas Instruments' Zigbee firmware
//! (ZNP). Each question only asks or resets, and changes nothing the
//! device keeps.

use std::path::Path;
use std::time::{Duration, Instant};

use async_io::Timer;
use futures_lite::future;
use rustix::fs::Access;

use crate::hdlc;
use crate::port::{Port, SPEEDS};
use crate::spinel::{self, Property, Told};

/// How long a device has to answer one question. A radio on USB answers
/// in milliseconds, and one that has to start its stack again in a few
/// hundred.
const ANSWER: Duration = Duration::from_millis(800);

/// How long Silicon Labs' Zigbee firmware has to say it has reset, by
/// ASH's own rule (UG101, `T_RSTACK_MAX`). The other firmwares are asked
/// meanwhile, and what it says then is still known for its own.
const RESETS: Duration = Duration::from_millis(3200);

/// How often a radio is asked for its version: the first question can be
/// lost to what the line held before.
const TRIES: u8 = 2;

/// The longest text the system gives of a device that doesn't open.
const REASON_MAX: usize = 120;

/// A radio Jadpo works with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its firmware's own name and version, fit to show.
    pub firmware: String,
}

/// Why a serial device isn't used as a radio. Each says what was found,
/// and what to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There is no such device.
    Missing,
    /// This user may not read and write it.
    Forbidden,
    /// Another program has it.
    Busy,
    /// It is a file, or another kind of device.
    NotSerial,
    /// The system couldn't open it, for what it says.
    Unopened(String),
    /// Nothing answered.
    Silent,
    /// Something answered, in no protocol Jadpo knows.
    Unknown,
    /// Zigbee firmware: whose.
    Zigbee(&'static str),
    /// Firmware for several protocols at once.
    Multiprotocol,
    /// OpenThread's, but a whole Thread device's rather than a radio's.
    WholeDevice { firmware: String },
    /// OpenThread's radio, on a version of Spinel Jadpo doesn't speak.
    Version {
        firmware: String,
        major: u32,
        minor: u32,
    },
    /// It answered, then stopped before it had said what it is.
    Stopped,
}

impl Refusal {
    /// Whether the device is there and isn't a radio for Jadpo, so asking
    /// it again changes nothing until it is unplugged.
    pub fn is_other(&self) -> bool {
        matches!(
            self,
            Refusal::Zigbee(_)
                | Refusal::Multiprotocol
                | Refusal::WholeDevice { .. }
                | Refusal::Version { .. }
        )
    }

    fn unopened(error: &std::io::Error) -> Refusal {
        use std::io::ErrorKind;
        if error.raw_os_error() == Some(rustix::io::Errno::NOTTY.raw_os_error()) {
            return Refusal::NotSerial;
        }
        match error.kind() {
            ErrorKind::NotFound => Refusal::Missing,
            ErrorKind::PermissionDenied => Refusal::Forbidden,
            ErrorKind::ResourceBusy => Refusal::Busy,
            ErrorKind::IsADirectory => Refusal::NotSerial,
            _ => Refusal::Unopened(error.to_string().chars().take(REASON_MAX).collect()),
        }
    }
}

const FLASH: &str = "Flash it with OpenThread's radio co-processor firmware (`ot-rcp`)";

impl Refusal {
    /// What was found, starting in lower case, with nothing at its end.
    pub fn found(&self) -> String {
        match self {
            Refusal::Missing => "there is no such device".to_string(),
            Refusal::Forbidden => "this user can't read and write it".to_string(),
            Refusal::Busy => "another program is using it".to_string(),
            Refusal::NotSerial => "it isn't a serial device".to_string(),
            Refusal::Unopened(reason) => format!("it couldn't be opened: {reason}"),
            Refusal::Silent => "nothing answered".to_string(),
            Refusal::Unknown => "it answered, but not as a Thread radio".to_string(),
            Refusal::Zigbee(whose) => format!("it runs {whose} Zigbee firmware"),
            Refusal::Multiprotocol => {
                "it runs Silicon Labs' multiprotocol firmware, which shares one radio between Zigbee and Thread".to_string()
            }
            Refusal::WholeDevice { firmware } => format!(
                "it runs OpenThread as a whole Thread device (`{firmware}`), not as a radio"
            ),
            Refusal::Version {
                firmware,
                major,
                minor,
            } => format!(
                "its firmware (`{firmware}`) speaks version {major}.{minor} of Spinel, and Jadpo speaks version {}",
                spinel::MAJOR
            ),
            Refusal::Stopped => "it stopped answering as it was asked what it is".to_string(),
        }
    }

    /// What to do about it, as an order, with nothing at its end.
    pub fn fix(&self) -> String {
        match self {
            Refusal::Missing => {
                "Connect the radio, or give the setting its serial device's name".to_string()
            }
            // A program keeps the groups it was started with.
            Refusal::Forbidden if cfg!(target_os = "linux") => {
                "Give the app's user access, through the `dialout` group on most Linux systems, then start the app again".to_string()
            }
            Refusal::Forbidden => {
                "Give the app's user access to it, then start the app again".to_string()
            }
            Refusal::Busy => "Stop that program, or give Jadpo a radio of its own".to_string(),
            Refusal::NotSerial => {
                "Give the setting the name of the radio's serial device".to_string()
            }
            Refusal::Unopened(_) | Refusal::Stopped => {
                "Unplug the radio, then connect it again".to_string()
            }
            Refusal::Silent | Refusal::Unknown => {
                format!("{FLASH}, or give the setting the radio's own serial device")
            }
            Refusal::Version { .. } => format!("{FLASH} of a current release"),
            Refusal::Zigbee(_) | Refusal::Multiprotocol | Refusal::WholeDevice { .. } => {
                FLASH.to_string()
            }
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.found(), self.fix())
    }
}

/// Whether the serial device at `path` is there and this user may read and
/// write it, without opening it, which could reset the radio or take it
/// from the program that has it. What it is, only [`opened`] says.
pub fn look(path: &Path) -> Result<(), Refusal> {
    use std::os::unix::fs::FileTypeExt as _;
    let about = std::fs::metadata(path).map_err(|error| Refusal::unopened(&error))?;
    if !about.file_type().is_char_device() {
        return Err(Refusal::NotSerial);
    }
    match rustix::fs::access(path, Access::READ_OK | Access::WRITE_OK) {
        Err(rustix::io::Errno::ACCESS | rustix::io::Errno::PERM) => Err(Refusal::Forbidden),
        _ => Ok(()),
    }
}

/// Opens the serial device at `path` and asks what it is, leaving the line
/// at the speed the radio answered at.
pub async fn opened(path: &Path) -> Result<(Port, Found), Refusal> {
    let mut port = Port::open(path).map_err(|error| Refusal::unopened(&error))?;
    let mut heard = false;
    for (at, speed) in SPEEDS.into_iter().enumerate() {
        // A device with no speed to set is asked once.
        if !port.speed(speed) && at > 0 {
            break;
        }
        match asked(&mut port).await {
            Ok(Some(found)) => return Ok((port, found)),
            Ok(None) => heard |= !port.heard().is_empty(),
            Err(refusal) => return Err(refusal),
        }
    }
    Err(if heard {
        Refusal::Unknown
    } else {
        Refusal::Silent
    })
}

/// What `port` is at the speed it has: `None` when nothing it said reads.
async fn asked(port: &mut Port) -> Result<Option<Found>, Refusal> {
    let gone = |_| Refusal::Stopped;
    port.send(&spinel::reset()).await.map_err(gone)?;
    let _ = answer(port, |told| told.is_reset().then_some(())).await?;
    for request in 1..=TRIES {
        let version = give(port, request, Property::ProtocolVersion, |told| {
            told.version()
        });
        if let Some(version) = version.await? {
            return named(port, version).await.map(Some);
        }
    }
    let began = Instant::now();
    for (at, (question, _)) in OTHERS.into_iter().enumerate() {
        port.write(question).await.map_err(gone)?;
        let wait = if at + 1 == OTHERS.len() {
            RESETS.saturating_sub(began.elapsed()).max(ANSWER)
        } else {
            ANSWER
        };
        let mut waited = Timer::after(wait);
        loop {
            // Frames in Spinel's own framing are read past: what counts is
            // the bytes heard.
            let more = async { port.frame().await.map(|_| true) };
            let done = async {
                (&mut waited).await;
                Ok(false)
            };
            let more = future::or(more, done).await.map_err(gone)?;
            // Any of them, whichever was asked last: one that is slow, or
            // that says what it is unasked, is known by it all the same.
            let known = OTHERS
                .iter()
                .find_map(|(_, asked)| other(port.heard(), *asked));
            if let Some(refusal) = known {
                return Err(refusal);
            }
            if !more {
                break;
            }
        }
    }
    Ok(None)
}

/// What the radio that speaks `version` says it is.
async fn named(port: &mut Port, version: (u32, u32)) -> Result<Found, Refusal> {
    let firmware = give(port, 3, Property::Firmware, |told| Some(told.text()))
        .await?
        .ok_or(Refusal::Stopped)?;
    let (major, minor) = version;
    if major != spinel::MAJOR {
        return Err(Refusal::Version {
            firmware,
            major,
            minor,
        });
    }
    let radio = give(port, 4, Property::Capabilities, |told| {
        Some(told.is_radio())
    });
    if !radio.await?.ok_or(Refusal::Stopped)? {
        return Err(Refusal::WholeDevice { firmware });
    }
    Ok(Found { firmware })
}

/// Asks for `property` and gives what `read` makes of the answer: `None`
/// when none came in time.
async fn give<T>(
    port: &mut Port,
    request: u8,
    property: Property,
    read: impl Fn(&Told<'_>) -> Option<T>,
) -> Result<Option<T>, Refusal> {
    port.send(&spinel::get(request, property))
        .await
        .map_err(|_| Refusal::Stopped)?;
    answer(port, |told| {
        (told.request == request && told.property == property as u32)
            .then(|| read(told))
            .flatten()
    })
    .await
}

/// The first thing the radio says that `read` takes, within [`ANSWER`].
async fn answer<T>(
    port: &mut Port,
    read: impl Fn(&Told<'_>) -> Option<T>,
) -> Result<Option<T>, Refusal> {
    let answered = async {
        loop {
            let frame = port.frame().await.map_err(|_| Refusal::Stopped)?;
            if let Some(read) = spinel::read(&frame).as_ref().and_then(&read) {
                return Ok(Some(read));
            }
        }
    };
    future::or(answered, async {
        Timer::after(ANSWER).await;
        Ok(None)
    })
    .await
}

/// A firmware told by its own answer to its own question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    Ash,
    Cpc,
    Znp,
}

/// What each other firmware is asked:
///
/// - ASH (Silicon Labs UG101): `XON`, since what came before at another
///   speed may have read as the byte that has it send nothing; what was half
///   sent cancelled, twice, since the first may follow an escape; then a
///   reset (`RST`), which its Zigbee co-processor answers with `RSTACK`;
/// - CPC (Silicon Labs' `cpc-daemon`): its system endpoint asked for the
///   version of the protocol it speaks;
/// - ZNP (Texas Instruments' monitor and test interface): `SYS_PING`.
const OTHERS: [(&[u8], Other); 3] = [
    (&[XON, CANCEL, CANCEL, 0xC0, 0x38, 0xBC, 0x7E], Other::Ash),
    (
        &[
            0x14, 0x00, 0x0A, 0x00, 0xC4, 0x55, 0xD3, // The header, its checksum last.
            0x02, 0x00, 0x04, 0x00, 0x01, 0x00, 0x00, 0x00, // What is asked for.
            0xB3, 0xFF, // Its checksum.
        ],
        Other::Cpc,
    ),
    (&[0xFE, 0x00, 0x21, 0x01, 0x20], Other::Znp),
];

/// The bytes ASH keeps for the line itself, beside HDLC's two: the two of
/// software flow control, which may come anywhere; one that says the frame
/// it is in is spoilt; and one that drops what came of it.
const XON: u8 = 0x11;
const XOFF: u8 = 0x13;
const SUBSTITUTE: u8 = 0x18;
const CANCEL: u8 = 0x1A;

/// The firmware whose answer to `asked`'s question is in `heard`.
fn other(heard: &[u8], asked: Other) -> Option<Refusal> {
    let refusal = match asked {
        Other::Ash => Refusal::Zigbee("Silicon Labs'"),
        Other::Cpc => Refusal::Multiprotocol,
        Other::Znp => Refusal::Zigbee("Texas Instruments'"),
    };
    if asked == Other::Ash {
        return ash(heard).then_some(refusal);
    }
    (0..heard.len())
        .filter_map(|at| heard.get(at..))
        .any(|from| answers(from, asked))
        .then_some(refusal)
}

/// Whether `heard` holds a frame only ASH's co-processor sends, ended and
/// with its checksum right: `RSTACK`, that it has reset; `ERROR`, that it
/// has given its host up and waits for a reset; or `NAK`, that what it was
/// sent didn't read.
fn ash(heard: &[u8]) -> bool {
    let mut frame: Vec<u8> = Vec::new();
    let (mut turned, mut spoilt) = (false, false);
    for &byte in heard {
        match byte {
            XON | XOFF => {}
            CANCEL => {
                frame.clear();
                (turned, spoilt) = (false, false);
            }
            SUBSTITUTE => spoilt = true,
            hdlc::FLAG => {
                if !spoilt && says(&frame) {
                    return true;
                }
                frame.clear();
                (turned, spoilt) = (false, false);
            }
            hdlc::ESCAPE => turned = true,
            _ => {
                frame.push(if turned { byte ^ 0x20 } else { byte });
                turned = false;
            }
        }
    }
    false
}

/// Whether `frame`, with nothing of the line's left in it, is one of those
/// or ends with one: noise before the first has no flag to end it.
fn says(frame: &[u8]) -> bool {
    let whole = |frame: &[u8]| match frame {
        [body @ .., high, low] => crc(0xFFFF, body).to_be_bytes() == [*high, *low],
        _ => false,
    };
    let last = frame.len().checked_sub(5).and_then(|at| frame.get(at..));
    match (frame, last) {
        // ASH's version, 2, then why.
        (_, Some(last @ [0xC1 | 0xC2, 0x02, ..])) => whole(last),
        // A NAK is short enough to be made by noise, so it stands alone.
        ([0xA0..=0xAF, _, _], _) => whole(frame),
        _ => false,
    }
}

/// Whether `from` starts with an answer of `asked`'s firmware, its
/// checksum right.
fn answers(from: &[u8], asked: Other) -> bool {
    match (asked, from) {
        (Other::Cpc, [0x14, address, short, long, control, low, high, ..]) => {
            crc(0, &[0x14, *address, *short, *long, *control]).to_le_bytes() == [*low, *high]
        }
        (Other::Znp, [0xFE, 0x02, 0x61, 0x01, a, b, sum, ..]) => 0x02 ^ 0x61 ^ 0x01 ^ a ^ b == *sum,
        _ => false,
    }
}

/// CRC-16 with CCITT's polynomial over `bytes`, from `start`: 0xFFFF for
/// ASH, 0 (CRC-16/XMODEM) for CPC.
fn crc(start: u16, bytes: &[u8]) -> u16 {
    bytes.iter().fold(start, |sum, &byte| {
        (0..8).fold(sum ^ (u16::from(byte) << 8), |sum, _| {
            if sum & 0x8000 == 0 {
                sum << 1
            } else {
                (sum << 1) ^ 0x1021
            }
        })
    })
}

/// Reads `bytes` as a stranger's line, as the fuzz target does: what a
/// radio said, and whether it is another firmware's answer.
#[doc(hidden)]
pub fn read_line(bytes: &[u8]) {
    let mut decoder = hdlc::Decoder::default();
    for frame in bytes.iter().filter_map(|&byte| decoder.take(byte)) {
        assert!(frame.len() <= hdlc::FRAME_MAX);
        if let Some(told) = spinel::read(&frame) {
            let _ = (told.is_reset(), told.version(), told.is_radio());
            let text = told.text();
            assert!(text.len() <= spinel::TEXT_MAX && !text.contains(|c: char| c.is_control()));
        }
    }
    for (_, asked) in OTHERS {
        let _ = other(bytes, asked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both checksums' published check values, over "123456789".
    #[test]
    fn the_checksums_are_the_published_ones() {
        assert_eq!(crc(0xFFFF, b"123456789"), 0x29B1);
        assert_eq!(crc(0, b"123456789"), 0x31C3);
    }

    /// Each question carries the checksum its own firmware wants.
    #[test]
    fn each_question_reads_as_its_own_firmwares() {
        for (question, asked) in OTHERS {
            match asked {
                Other::Ash => {
                    let sum = crc(0xFFFF, &question[3..4]);
                    assert_eq!(question[4..6], sum.to_be_bytes());
                }
                Other::Cpc => {
                    assert!(answers(question, Other::Cpc), "{question:02x?}");
                    let length = usize::from(question[2]) + 256 * usize::from(question[3]);
                    let (body, sum) = question[7..].split_at(length - 2);
                    assert_eq!(crc(0, body).to_le_bytes(), sum);
                    assert_eq!(usize::from(body[2]), body[4..].len());
                }
                Other::Znp => assert_eq!(question[1..4].iter().fold(0, |a, b| a ^ b), question[4]),
            }
        }
    }

    /// The answer UG101 prints for a co-processor that reset because its
    /// host asked.
    #[test]
    fn another_firmwares_answer_is_known_with_noise_around_it() {
        let rstack = [0xC1, 0x02, 0x0B, 0x0A, 0x52, 0x7E];
        let mut heard = vec![0x7E, 0x00, 0xC1, 0x1A];
        heard.extend(rstack);
        assert_eq!(
            other(&heard, Other::Ash),
            Some(Refusal::Zigbee("Silicon Labs'"))
        );
        let mut changed = heard.clone();
        changed[7] ^= 1;
        assert_eq!(other(&changed, Other::Ash), None);
        assert_eq!(
            other(&[0xFE, 2, 0x61, 1, 0x79, 7, 0x1C], Other::Znp),
            Some(Refusal::Zigbee("Texas Instruments'"))
        );
        assert_eq!(other(&[], Other::Cpc), None);
    }

    /// What a Zigbee stick with Silicon Labs' EmberZNet 7.4.5 was heard to
    /// say as its lines reset it, and the other things ASH has a
    /// co-processor say, with the bytes it may put among them.
    #[test]
    fn whatever_an_ash_co_processor_says_is_known() {
        const RSTACK: [u8; 5] = [0xC1, 0x02, 0x02, 0x9B, 0x7B];
        let ended = |body: &[u8]| [body, &crc(0xFFFF, body).to_be_bytes(), &[0x7E]].concat();
        let error = ended(&[0xC2, 0x02, 0x51]);
        let nak = ended(&[0xA6]);
        let known = |heard: &[u8]| other(heard, Other::Ash).is_some();
        assert!(known(&[&[0x1A], &RSTACK[..], &[0x7E]].concat()));
        assert!(known(&error));
        assert!(known(&nak));
        assert!(known(&[&[0x7E, 0x00, 0x1A][..], &nak].concat()));
        // Flow control among them, and one escaped, as it is where the
        // checksum or the reason is one of the line's own bytes.
        assert!(known(&[
            0xC1, 0x11, 0x02, 0x02, 0x13, 0x9B, 0x11, 0x7B, 0x7E
        ]));
        assert!(known(&[0xC1, 0x02, 0x7D, 0x22, 0x9B, 0x7B, 0x7E]));
        // Unended, spoilt, cancelled halfway, or changed.
        assert!(!known(&RSTACK));
        assert!(!known(&[0xC1, 0x02, 0x18, 0x02, 0x9B, 0x7B, 0x7E]));
        assert!(!known(&[0xC1, 0x02, 0x1A, 0x02, 0x9B, 0x7B, 0x7E]));
        assert!(!known(&[0xC1, 0x02, 0x03, 0x9B, 0x7B, 0x7E]));
        assert!(!known(&[&[0x42][..], &nak].concat()));
    }

    #[test]
    fn each_refusal_says_what_to_do() {
        for refusal in [
            Refusal::Missing,
            Refusal::Forbidden,
            Refusal::Busy,
            Refusal::NotSerial,
            Refusal::Unopened("Input/output error (os error 5)".to_string()),
            Refusal::Silent,
            Refusal::Unknown,
            Refusal::Zigbee("Silicon Labs'"),
            Refusal::Multiprotocol,
            Refusal::WholeDevice {
                firmware: "OPENTHREAD/1".to_string(),
            },
            Refusal::Version {
                firmware: "OPENTHREAD/1".to_string(),
                major: 3,
                minor: 9,
            },
            Refusal::Stopped,
        ] {
            let (found, fix) = (refusal.found(), refusal.fix());
            assert!(found.starts_with(char::is_lowercase), "{found}");
            assert!(fix.starts_with(char::is_uppercase), "{fix}");
            assert!(!found.ends_with('.') && !fix.ends_with('.'), "{refusal}");
            assert_eq!(refusal.to_string(), format!("{found}. {fix}"));
        }
        let said = Refusal::Forbidden.to_string();
        assert_eq!(said.contains("dialout"), cfg!(target_os = "linux"));
    }
}
