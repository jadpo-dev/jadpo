//! What a serial device that should be a Thread radio may say (area 11,
//! "Radios Jadpo works with"), before anything has shown that it is one:
//! its line cut into frames, each no longer than Spinel's, what they say
//! read as Jadpo's own part reads it, with no control character in any
//! text shown, and every other firmware's answer looked for. OpenThread
//! reads what comes after, in C++, which this doesn't run.

/// Holds Jadpo to that for `data`, as it came.
pub fn run(data: &[u8]) {
    jadpo_thread::probe::read_line(data);
}

/// What a radio says as it is asked what it is, and what each other
/// firmware answers to its own question.
pub fn seeds() -> Vec<Vec<u8>> {
    let said: [&[u8]; 6] = [
        // It has reset.
        &[0x80, 0x06, 0x00, 0x72],
        // Spinel's version, its own name, and what it can do.
        &[0x81, 0x06, 0x01, 0x04, 0x03],
        b"\x82\x06\x02OPENTHREAD/20261201-abc; EFR32; Dec  1 2026\0",
        &[0x83, 0x06, 0x05, 0x05, 0x22, 0x23, 0x81, 0x04, 0x33],
        // A property as long as two bytes make its number.
        &[0x84, 0x06, 0x81, 0x24, 0x7D, 0x7E, 0x11, 0x13],
        // What it failed to do.
        &[0x85, 0x06, 0x00, 0x02],
    ];
    let mut seeds: Vec<Vec<u8>> = said
        .iter()
        .map(|frame| jadpo_thread::hdlc::encoded(frame))
        .collect();
    seeds.push(seeds.concat());
    // Silicon Labs' Zigbee and multiprotocol firmware, and Texas
    // Instruments' Zigbee.
    seeds.push(vec![0xC1, 0x02, 0x0B, 0x0A, 0x52, 0x7E]);
    seeds.push(vec![0x1A, 0xC2, 0x02, 0x51, 0xA8, 0xBD, 0x7E]);
    seeds.push(vec![0x7E, 0xA6, 0x34, 0xDC, 0x7E]);
    seeds.push(vec![0x14, 0x00, 0x0D, 0x00, 0xC4, 0xC5, 0x56, 0x06, 0x00]);
    seeds.push(vec![0xFE, 0x02, 0x61, 0x01, 0x79, 0x07, 0x1C]);
    seeds
}
