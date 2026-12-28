//! What a serial device is found to be before OpenThread is given it (area
//! 11, "Radios Jadpo works with"; chunk MT12): each firmware but
//! OpenThread's radio co-processor's refused, naming what was found.

use std::path::Path;

use async_io::block_on;
use jadpo_thread::Refusal;
use jadpo_thread::probe::{Found, look, opened};

use crate::line::{Line, Radio};

fn asked(path: &Path) -> Result<Found, Refusal> {
    block_on(opened(path)).map(|(_, found)| found)
}

/// The capabilities OpenThread's simulated radio lists: a radio alone, its
/// frames given whole.
const RADIO: [u8; 6] = [0x05, 0x22, 0x23, 0x81, 0x04, 0x33];
/// A whole Thread device's: a router, no radio alone.
const WHOLE: [u8; 4] = [0x05, 0x21, 0x81, 0x04];

fn firmware(version: [u8; 2], capabilities: &'static [u8]) -> Radio {
    Radio::speaking(move |property| match property {
        1 => Some(version.to_vec()),
        2 => Some(b"OPENTHREAD/20261201-abc; EFR32\x1b[2J; Dec  1 2026\0".to_vec()),
        5 => Some(capabilities.to_vec()),
        _ => None,
    })
}

#[test]
fn openthreads_radio_firmware_is_taken_and_named() {
    let radio = firmware([4, 3], &RADIO);
    let found = asked(&radio.path).unwrap();
    assert_eq!(
        found.firmware,
        "OPENTHREAD/20261201-abc; EFR32 [2J; Dec  1 2026"
    );
    // And again: the device is another's once Jadpo is done with it.
    assert_eq!(asked(&radio.path), Ok(found));
}

#[test]
fn one_program_at_a_time_has_the_radio() {
    let radio = firmware([4, 3], &RADIO);
    let (port, _) = block_on(opened(&radio.path)).unwrap();
    let refused = asked(&radio.path);
    // Root opens a device whoever has it.
    if !rustix::process::geteuid().is_root() {
        assert_eq!(refused, Err(Refusal::Busy));
    }
    drop(port);
    assert!(asked(&radio.path).is_ok());
}

#[test]
fn openthreads_other_firmware_is_refused_naming_it() {
    let whole = firmware([4, 3], &WHOLE);
    let said = asked(&whole.path).unwrap_err().to_string();
    assert!(
        said.starts_with(
            "it runs OpenThread as a whole Thread device (`OPENTHREAD/20261201-abc; EFR32 [2J; Dec  1 2026`), not as a radio."
        ),
        "{said}"
    );
    let older = firmware([3, 9], &RADIO);
    let said = asked(&older.path).unwrap_err().to_string();
    assert!(
        said.contains("speaks version 3.9 of Spinel, and Jadpo speaks version 4."),
        "{said}"
    );
}

/// Each other firmware answers only its own question, and what it hears
/// before that with noise.
#[test]
fn other_firmware_is_refused_naming_it() {
    let cases: [(&[u8], &[u8], Refusal, &str); 3] = [
        (
            // ASH's reset, answered with RSTACK: version 2, a software reset.
            &[0xC0, 0x38, 0xBC, 0x7E],
            &[0xC1, 0x02, 0x0B, 0x0A, 0x52, 0x7E],
            Refusal::Zigbee("Silicon Labs'"),
            "it runs Silicon Labs' Zigbee firmware. Flash it with",
        ),
        (
            // CPC's version, answered from its system endpoint.
            &[0x14, 0x00, 0x0A, 0x00, 0xC4],
            &[0x14, 0x00, 0x0D, 0x00, 0xC4, 0xC5, 0x56, 0x06, 0x00],
            Refusal::Multiprotocol,
            "it runs Silicon Labs' multiprotocol firmware",
        ),
        (
            // ZNP's ping, answered with what it can do.
            &[0xFE, 0x00, 0x21, 0x01, 0x20],
            &[0xFE, 0x02, 0x61, 0x01, 0x79, 0x07, 0x1C],
            Refusal::Zigbee("Texas Instruments'"),
            "it runs Texas Instruments' Zigbee firmware",
        ),
    ];
    for (question, answer, refusal, words) in cases {
        let mut heard = Vec::new();
        let radio = Radio::answering(move |bytes| {
            heard.extend_from_slice(bytes);
            if heard.windows(question.len()).any(|some| some == question) {
                heard.clear();
                return answer.to_vec();
            }
            Vec::new()
        });
        let refused = asked(&radio.path).unwrap_err();
        assert_eq!(refused, refusal);
        assert!(refused.is_other());
        assert!(refused.to_string().starts_with(words), "{refused}");
    }
}

/// Zigbee sticks don't all answer the reset at once, or with its answer:
/// one is slow to start again, one has given its host up over what it
/// was asked before, and one says only that this didn't read.
#[test]
fn a_zigbee_stick_is_known_however_it_answers() {
    const RST: [u8; 4] = [0xC0, 0x38, 0xBC, 0x7E];
    // Heard from a stick with Silicon Labs' EmberZNet 7.4.5.
    const RSTACK: [u8; 7] = [0x1A, 0xC1, 0x02, 0x02, 0x9B, 0x7B, 0x7E];
    const ERROR: [u8; 6] = [0xC2, 0x02, 0x51, 0xA8, 0xBD, 0x7E];
    const NAK: [u8; 4] = [0xA6, 0x34, 0xDC, 0x7E];
    let reset = |bytes: &[u8]| bytes.windows(RST.len()).any(|some| some == RST);

    // Slower than any one question is waited for. The first reset is at a
    // speed that isn't its own, so it never reads that one.
    let mut resets = 0;
    let slow = Radio::answering(move |bytes| {
        resets += u32::from(reset(bytes));
        if !reset(bytes) || resets != 2 {
            return Vec::new();
        }
        std::thread::sleep(std::time::Duration::from_millis(2_500));
        RSTACK.to_vec()
    });
    let given_up = Radio::answering(|_| ERROR.to_vec());
    let unread = Radio::answering(|_| NAK.to_vec());
    // Halfway through an escape, and told to send nothing: it hears the
    // reset only once both are undone.
    let (mut escaped, mut held, mut frame) = (true, true, Vec::new());
    let left = Radio::answering(move |bytes| {
        for &byte in bytes {
            match byte {
                0x11 => held = false,
                _ if escaped => {
                    frame.push(byte ^ 0x20);
                    escaped = false;
                }
                0x1A => frame.clear(),
                _ => frame.push(byte),
            }
        }
        if !held && frame == RST {
            frame.clear();
            return RSTACK.to_vec();
        }
        (escaped, held) = (true, true);
        frame.clear();
        Vec::new()
    });
    for (stick, how) in [
        (slow, "slow"),
        (given_up, "ERROR"),
        (unread, "NAK"),
        (left, "left halfway"),
    ] {
        assert_eq!(
            asked(&stick.path),
            Err(Refusal::Zigbee("Silicon Labs'")),
            "{how}"
        );
    }
}

#[test]
fn a_device_that_says_nothing_or_nonsense_is_refused() {
    let silent = Radio::answering(|_| Vec::new());
    assert_eq!(asked(&silent.path), Err(Refusal::Silent));
    let nonsense = Radio::answering(|_| b"\x1b[2JOK\r\n~~}~".to_vec());
    let refused = asked(&nonsense.path).unwrap_err();
    assert_eq!(refused, Refusal::Unknown);
    assert!(!refused.to_string().contains('\u{1b}'), "{refused}");
}

#[test]
fn a_device_that_isnt_there_or_isnt_a_serial_device_is_refused() {
    let missing = Path::new("/dev/jadpo-no-such-radio");
    assert_eq!(asked(missing), Err(Refusal::Missing));
    let folder = std::env::temp_dir();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    for other in [Path::new("/dev/null"), &folder, &file] {
        assert_eq!(asked(other), Err(Refusal::NotSerial), "{other:?}");
    }
    // As a server that isn't using the radio looks, without opening it.
    assert_eq!(look(missing), Err(Refusal::Missing));
    assert_eq!(look(&file), Err(Refusal::NotSerial));
    let radio = firmware([4, 3], &RADIO);
    assert_eq!(look(&radio.path), Ok(()));
    let (_port, _) = block_on(opened(&radio.path)).unwrap();
    assert_eq!(look(&radio.path), Ok(()), "one in use is there");
    if !rustix::process::geteuid().is_root() {
        use std::os::unix::fs::PermissionsExt as _;
        let none = std::fs::Permissions::from_mode(0o000);
        std::fs::set_permissions(&radio.path, none).unwrap();
        assert_eq!(look(&radio.path), Err(Refusal::Forbidden));
        assert_eq!(asked(&radio.path), Err(Refusal::Forbidden));
    }
}

/// A radio unplugged while it is asked.
#[test]
fn a_device_that_goes_as_it_is_asked_is_refused() {
    let line = Line::new();
    let path = line.path.clone();
    let asking = std::thread::spawn(move || asked(&path));
    std::thread::sleep(std::time::Duration::from_millis(200));
    drop(line);
    let refused = asking.join().unwrap().unwrap_err();
    assert!(
        matches!(refused, Refusal::Stopped | Refusal::Silent),
        "{refused:?}"
    );
}
