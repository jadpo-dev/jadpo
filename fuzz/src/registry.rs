//! What anything holding the key of a Thread network of Jadpo's own may send
//! to its registration server (area 11, "Through a radio of Jadpo's own"):
//! updates read and kept as Jadpo keeps a device's, within its bounds, with
//! nothing in what the controller is told that isn't a device's to say.

/// Holds Jadpo to that for `data`: updates, each after its length.
pub fn run(data: &[u8]) {
    jadpo_thread::srp::fuzzed(data, |address| address.segments()[0] == 0xFD11);
}

/// Devices' registrations, with signatures of no key.
pub fn seeds() -> Vec<Vec<u8>> {
    let paired = "0A1B2C3D4E5F6071-0000000000000005._matter._tcp";
    let pairable = "0011223344556677._matterc._udp";
    let subtype = record("_L3840._sub._matterc._udp", 12, 1, &name(pairable));
    let updates = [
        update(service(paired, "_matter._tcp"), 7200),
        update(
            [service(pairable, "_matterc._udp"), vec![subtype]].concat(),
            30,
        ),
        // One service taken back, then all.
        update(
            vec![
                record("_matter._tcp", 12, 254, &name(paired)),
                record(paired, 255, 255, &[]),
            ],
            7200,
        ),
        update(Vec::new(), 0),
    ];
    let mut seeds: Vec<Vec<u8>> = updates.to_vec();
    seeds.push(updates.concat());
    // Another device says it is where that one is, then takes its place.
    let another = |lease| update_of("another", &TWICE, Vec::new(), lease);
    let device = |lease| update_of("device", &GENERATOR, Vec::new(), lease);
    seeds.push([device(7200), another(7200), device(0), another(7200)].concat());
    // One with more names than an address may have.
    let named = |number: u8| update_of(&format!("device{number}"), &GENERATOR, Vec::new(), 7200);
    seeds.push((0..6).flat_map(named).collect());
    seeds
}

fn name(text: &str) -> Vec<u8> {
    let whole = format!("{text}.default.service.arpa");
    let labels = whole.split('.').filter(|label| !label.is_empty());
    let mut out: Vec<u8> = labels
        .flat_map(|label| [&[label.len() as u8], label.as_bytes()].concat())
        .collect();
    out.push(0);
    out
}

fn record(owner: &str, kind: u16, class: u16, data: &[u8]) -> Vec<u8> {
    let mut out = name(owner);
    out.extend(kind.to_be_bytes());
    out.extend(class.to_be_bytes());
    out.extend([0; 4]);
    out.extend((data.len() as u16).to_be_bytes());
    out.extend(data);
    out
}

fn service(instance: &str, of: &str) -> Vec<Vec<u8>> {
    let place = [&[0, 0, 0, 0, 0x15, 0xA4][..], &name("device")].concat();
    vec![
        record(of, 12, 1, &name(instance)),
        record(instance, 255, 255, &[]),
        record(instance, 33, 1, &place),
        record(instance, 16, 1, b"\x08SII=5000\x07SAI=300"),
    ]
}

fn update(services: Vec<Vec<u8>>, lease: u32) -> Vec<u8> {
    update_of("device", &GENERATOR, services, lease)
}

/// One update of the host named so with `services`, after its length.
fn update_of(host: &str, key: &[u8; 64], services: Vec<Vec<u8>>, lease: u32) -> Vec<u8> {
    let address = [0xFD, 0x11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let key = [&[2, 0, 3, 13][..], key].concat();
    let mut records = vec![
        record(host, 255, 255, &[]),
        record(host, 28, 1, &address),
        record(host, 25, 1, &key),
    ];
    records.extend(services);
    let mut out = vec![0, 1, 5 << 3, 0, 0, 1, 0, 0, 0, records.len() as u8, 0, 2];
    out.extend(name(""));
    out.extend([0, 6, 0, 1]);
    out.extend(records.concat());
    out.extend([0, 0, 41, 4, 208, 0, 0, 0, 0, 0, 12, 0, 2, 0, 8]);
    out.extend(lease.to_be_bytes());
    out.extend((lease * 12).to_be_bytes());
    let mut signature = vec![0, 0, 13];
    signature.extend([0; 15]);
    signature.push(0);
    signature.extend([1; 64]);
    out.extend([0, 0, 24, 0, 255, 0, 0, 0, 0, 0, signature.len() as u8]);
    out.extend(signature);
    [&(out.len() as u16).to_be_bytes()[..], &out].concat()
}

/// The generator of P-256, which is on the curve, and twice it, which is
/// too.
const GENERATOR: [u8; 64] = [
    0x6B, 0x17, 0xD1, 0xF2, 0xE1, 0x2C, 0x42, 0x47, 0xF8, 0xBC, 0xE6, 0xE5, 0x63, 0xA4, 0x40, 0xF2,
    0x77, 0x03, 0x7D, 0x81, 0x2D, 0xEB, 0x33, 0xA0, 0xF4, 0xA1, 0x39, 0x45, 0xD8, 0x98, 0xC2, 0x96,
    0x4F, 0xE3, 0x42, 0xE2, 0xFE, 0x1A, 0x7F, 0x9B, 0x8E, 0xE7, 0xEB, 0x4A, 0x7C, 0x0F, 0x9E, 0x16,
    0x2B, 0xCE, 0x33, 0x57, 0x6B, 0x31, 0x5E, 0xCE, 0xCB, 0xB6, 0x40, 0x68, 0x37, 0xBF, 0x51, 0xF5,
];
const TWICE: [u8; 64] = [
    0x7C, 0xF2, 0x7B, 0x18, 0x8D, 0x03, 0x4F, 0x7E, 0x8A, 0x52, 0x38, 0x03, 0x04, 0xB5, 0x1A, 0xC3,
    0xC0, 0x89, 0x69, 0xE2, 0x77, 0xF2, 0x1B, 0x35, 0xA6, 0x0B, 0x48, 0xFC, 0x47, 0x66, 0x99, 0x78,
    0x07, 0x77, 0x55, 0x10, 0xDB, 0x8E, 0xD0, 0x40, 0x29, 0x3D, 0x9A, 0xC6, 0x9F, 0x74, 0x30, 0xDB,
    0xBA, 0x7D, 0xAD, 0xE6, 0x3C, 0xE9, 0x82, 0x29, 0x9E, 0x04, 0xB7, 0x9D, 0x22, 0x78, 0x73, 0xD1,
];
