//! What a Matter device sends (area 11, "What devices report"), from its
//! message to the event it becomes: read as the controller reads it, kept
//! as the runtime keeps it. A device on the app's fabric is authenticated
//! and may still send anything, so whatever its bytes are:
//!
//! - a value never nests past 16 deep, and one that reads is written and
//!   read again as it was;
//! - a report, or a read's answer, never holds more clusters or attributes
//!   than the controller keeps, each endpoint's cluster and each attribute
//!   once;
//! - what a device says it is stays within a record's bounds, with no
//!   control character;
//! - the state kept of it is read back as it was kept, holds nothing a
//!   store refuses, changes nothing when the same report comes again, and
//!   always makes an event the app's subscribers read.
//!
//! And what anything nearby may send over Bluetooth before it has proved
//! that it is a device (area 11, "Pairing a new device"): an advertisement
//! names a discriminator of twelve bits or nothing, and what comes over a
//! connection makes messages no longer than Matter's, or ends it.
//!
//! And what anything on the network may answer when it is asked where a
//! device is: an answer that reads names a port and somewhere a device can
//! be, and gives no more than is taken of one.
//!
//! And the Thread dataset someone pastes into a setting (area 11, "Thread
//! networks"): one that reads is what was pasted, byte for byte, within a
//! dataset's bounds, each part once; one that doesn't is refused in words
//! that repeat nothing of it.
//!
//! And what anything on the network may say as a border router (area 11,
//! "Through a border router on your network"): to the search for one, and
//! to the session a one-time code opens, whose keys are the same on every
//! run, so a whole session can be a seed. The session opens once at most,
//! gives nothing before it does, and says why it stopped in Jadpo's own
//! words.
//!
//! An input's first byte picks what is read ([`run`]); the rest is pieces,
//! each its length in two bytes, most significant first, then its bytes.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use jadpo_interp::{Prepared, Program};
use jadpo_matter::border_router::{Refusal, Seen, addresses_kept, coap, dtls::Client};
use jadpo_matter::{Answered, Reported, Tlv, fuzzing as controller};
use jadpo_runtime::fuzzing as runtime;
use jadpo_std::matter::{Element, data as model, dataset as thread};
use serde_json::{Map, Value as Json, json};

// The tests' own border router, whose side of a session is a seed: a module
// of whichever crate holds this one, the fuzz crate or `jadpo`'s tests.
use crate::border_router_server as server;

/// What an input's pieces are.
const REPORT: u8 = 0;
const REPORTS: u8 = 1;
const INVOKED: u8 = 2;
const WRITTEN: u8 = 3;
const READ: u8 = 4;
const VALUE: u8 = 5;
const NEARBY: u8 = 6;
const DATASET: u8 = 7;
const SESSION: u8 = 8;
const FOUND: u8 = 9;
const PLACE: u8 = 10;
const MODES: u8 = 11;

/// How deep a value read may nest.
const DEEPEST: usize = 16;

/// An app that hears every cluster Jadpo knows.
const APP: [(&str, &str); 4] = [
    (
        "app.jadpo",
        "application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [house]
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [
                Matter.OnOff.Changed,
                Matter.LevelControl.Changed,
                Matter.PowerSource.Changed,
                Matter.ElectricalPowerMeasurement.Changed,
                Matter.ElectricalEnergyMeasurement.Changed,
                Matter.PowerTopology.Changed,
                Matter.Thermostat.Changed,
                Matter.ThermostatUserInterfaceConfiguration.Changed,
                Matter.TemperatureMeasurement.Changed,
                Matter.RelativeHumidityMeasurement.Changed,
                Matter.IlluminanceMeasurement.Changed,
                Matter.OccupancySensing.Changed,
                Matter.BooleanStateConfiguration.Changed
            ]
        }
    }
}
",
    ),
    (
        "config.jadpo",
        "config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
",
    ),
    (
        "domains/house/entities/part.jadpo",
        "/// A part of a device that reported.
entity Part {
    id: Uuid
    endpoint: Matter.Endpoint

    policy: {
        create: [Access.system]
    }
}
",
    ),
    (
        "domains/house/actions/note_part.jadpo",
        "use house/entities { Part }

/// Keeps that an endpoint reported.
action note_part(endpoint: Matter.Endpoint) -> Unit {
    Part.create {
        set: {
            endpoint: endpoint
        }
    }
}
",
    ),
];

thread_local! {
    static PROGRAM: Program = program();
}

fn program() -> Program {
    let mut files: Vec<(String, String)> = APP
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    for cluster in model::model::CLUSTERS {
        files.push((
            format!("domains/house/subscribers/hear_{}.jadpo", cluster.snake),
            format!(
                "use house/actions {{ note_part }}

/// Hears each device's {name}.
subscriber hear_{snake} {{
    on: Matter.{name}.Changed
    run: note_part(event.endpoint)
}}
",
                name = cluster.name,
                snake = cluster.snake,
            ),
        ));
    }
    let files = jadpo_db::FileSet::of(
        files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );
    let loaded = jadpo_db::load_files("fuzzed".into(), &files);
    // No store is written, so it has no migration, which is all it lacks.
    let refused: Vec<_> = jadpo_check::check(&loaded.db, loaded.project)
        .into_iter()
        .filter(jadpo_check::blocks_running)
        .filter(|found| found.rule.id != "migration.out_of_date")
        .collect();
    assert!(
        refused.is_empty(),
        "the app that hears every cluster: {refused:?}"
    );
    Program::new(Prepared::checked(&loaded.db, loaded.project))
}

pub fn run(data: &[u8]) {
    let Some((&mode, rest)) = data.split_first() else {
        return;
    };
    let pieces = pieces(rest);
    match mode % MODES {
        REPORT => {
            if let Some(clusters) = report(&pieces) {
                kept(&clusters);
            }
        }
        REPORTS => {
            let mut merged = Vec::new();
            for piece in &pieces {
                if let Some(clusters) = report(&[piece]) {
                    merged = controller::merged(merged, clusters);
                    bounded(&merged);
                }
            }
            kept(&merged);
        }
        INVOKED => {
            let _ = controller::invoked(&pieces);
        }
        WRITTEN => {
            for piece in &pieces {
                let _ = controller::written(piece);
            }
        }
        READ => {
            if let Answered::Attributes(attributes) = controller::read(&pieces) {
                once(attributes.iter().map(|(id, _)| *id));
                assert!(attributes.len() <= controller::ATTRIBUTES);
                let attributes = elements(&attributes);
                for cluster in model::model::CLUSTERS {
                    // A state the app reads, or none it could.
                    let _ = jadpo_runtime::commands::state(cluster, &attributes);
                }
            }
        }
        NEARBY => {
            if let Some((advertised, said)) = pieces.split_first() {
                if let Some(discriminator) = controller::advertised(advertised) {
                    assert!(discriminator <= 0xFFF, "{discriminator}");
                }
                for length in controller::nearby(said) {
                    assert!((1..=controller::MESSAGE).contains(&length), "{length}");
                }
            }
        }
        DATASET => {
            for piece in &pieces {
                // As it is pasted, and as the bytes it would write.
                if let Ok(text) = std::str::from_utf8(piece) {
                    dataset(text);
                }
                dataset(&hexadecimal(piece));
            }
        }
        SESSION => {
            session(&pieces);
        }
        FOUND => found(&pieces),
        PLACE => {
            for piece in &pieces {
                if let Some(found) = controller::Answer::read(piece, 1) {
                    assert!(found.port != 0);
                    assert!((1..=controller::ADDRESSES).contains(&found.addrs.len()));
                    assert!(found.addrs.iter().all(|ip| !ip.is_loopback()));
                    assert!(found.texts.len() <= controller::TEXTS);
                }
            }
        }
        _ => {
            for piece in &pieces {
                value(piece);
            }
        }
    }
}

/// Bytes that are the same on every run, for both sides of a session no
/// one else sees.
struct Drawn(Cell<u64>);

impl Drawn {
    fn fill(&self, bytes: &mut [u8]) -> bool {
        for byte in bytes {
            // SplitMix64, a byte of each.
            let next = self.0.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
            self.0.set(next);
            let mixed = (next ^ (next >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            *byte = mixed.to_be_bytes()[0];
        }
        true
    }
}

/// What the client draws from, and the request it makes.
const CLIENT: u64 = 1;
const REQUEST: ([u8; 2], coap::Token) = ([0, 1], [2, 3, 4, 5]);

/// A code that opens nothing: both sides of it are here.
fn opens_nothing() -> Vec<u8> {
    let mut code = vec![0; 16];
    Drawn(Cell::new(0)).fill(&mut code);
    code
}

/// What a border router sends, a datagram a piece, to a client that asks
/// for the dataset once the session is open; whether it gave one.
fn session(datagrams: &[&[u8]]) -> bool {
    let drawn = Drawn(Cell::new(CLIENT));
    let random = |bytes: &mut [u8]| drawn.fill(bytes);
    let mut client = Client::new(&opens_nothing(), &random).expect("a client");
    let (mut open, mut given) = (false, false);
    for datagram in datagrams {
        // Also as what a sealed record could hold.
        let _ = answered(datagram);
        match client.receive(datagram) {
            Ok(heard) => {
                assert!(!(open && heard.opened), "opened twice");
                assert!(!(open && heard.answer), "a handshake once it was open");
                open |= heard.opened;
                assert!(open || heard.data.is_empty(), "heard before it opened");
                given |= heard.data.iter().any(|said| answered(said).is_some());
                assert!(client.flight().is_ok());
                assert_eq!(client.send(&[0]).is_ok(), open);
                if heard.ended {
                    break;
                }
            }
            Err(why) => {
                assert!(!open, "{why:?} once it was open");
                assert!(
                    matches!(why, Refusal::Code | Refusal::Ended | Refusal::Unreadable(_)),
                    "{why:?}"
                );
                break;
            }
        }
    }
    given
}

/// The dataset an answer holds, within the message it came in.
fn answered(message: &[u8]) -> Option<&[u8]> {
    match coap::reply(message, REQUEST.0, REQUEST.1) {
        coap::Reply::Answer(held, _) => {
            assert!(message.ends_with(held));
            Some(held)
        }
        _ => None,
    }
}

/// What answers the search for border routers, a message a piece.
fn found(messages: &[&[u8]]) {
    let (routers, addresses) = addresses_kept();
    let mut seen = Seen::default();
    for message in messages {
        seen.read(message);
        assert!(seen.missing() <= routers);
        assert!(seen.questions().len() <= 1400, "a question past a packet");
        let mut of: BTreeMap<String, usize> = BTreeMap::new();
        for (name, _) in seen.addresses(1) {
            assert!((1..=63).contains(&name.chars().count()), "{name:?}");
            assert!(!name.chars().any(char::is_control), "{name:?}");
            *of.entry(name).or_default() += 1;
        }
        assert!(of.len() <= routers);
        // Two may show one name once it is cleaned, so all are counted.
        assert!(of.values().sum::<usize>() <= routers * 2 * addresses);
    }
    // And to the search for every one, with its network's name.
    let mut seen = Seen::of_networks();
    for message in messages {
        seen.read(message);
        assert!(seen.missing() <= routers);
        assert!(seen.questions().len() <= 1400, "a question past a packet");
        let found = seen.border_routers();
        assert!(found.len() <= routers);
        for one in found {
            let network = one.network.as_deref().unwrap_or("none");
            for (text, longest) in [(one.name.as_str(), 63), (network, 16)] {
                assert!((1..=longest).contains(&text.chars().count()), "{text:?}");
                assert!(!text.chars().any(char::is_control), "{text:?}");
            }
        }
    }
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A Thread dataset, as a setting holds it.
fn dataset(text: &str) {
    let mut room = [0; thread::MAX_BYTES];
    match thread::read(text, &mut room) {
        Ok(read) => {
            let tlvs = read.tlvs();
            assert!(tlvs.len() <= thread::MAX_BYTES);
            assert_eq!(hexadecimal(tlvs), text.to_ascii_lowercase());
            let mut parts = Vec::new();
            let mut rest = tlvs;
            while let [part, length, after @ ..] = rest {
                parts.push(*part);
                rest = after.get(usize::from(*length)..).expect("a whole part");
            }
            assert!(rest.is_empty(), "bytes past the last part");
            once(parts.into_iter());
            let id = hexadecimal(&read.extended_pan_id());
            assert!(hexadecimal(tlvs).contains(&format!("0208{id}")));
            assert_eq!(format!("{read:?}").find(&id), None);
            assert_eq!(thread::check_text(text), Ok(()));
        }
        Err(problem) => {
            assert_eq!(thread::check_text(text), Err(problem));
            let said = problem.to_string();
            assert!(said.len() < 200, "{said}");
        }
    }
}

/// The pieces of an input, the last cut where the input ends.
fn pieces(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while let Some((length, after)) = rest.split_first_chunk::<2>() {
        let length = usize::from(u16::from_be_bytes(*length)).min(after.len());
        let (piece, next) = after.split_at(length);
        out.push(piece);
        rest = next;
    }
    out
}

/// A report's clusters, within what the controller keeps, and what it says
/// the device is, within what a record keeps.
fn report(pieces: &[&[u8]]) -> Option<Vec<Reported>> {
    let watched: Vec<u32> = model::model::CLUSTERS.iter().map(|c| c.id).collect();
    let (clusters, _, description) = controller::report(&watched, pieces)?;
    bounded(&clusters);
    if let Some(said) = description {
        described(&said);
    }
    Some(clusters)
}

fn bounded(clusters: &[Reported]) {
    assert!(clusters.len() <= controller::CLUSTERS);
    once(clusters.iter().map(|one| (one.endpoint, one.cluster)));
    for cluster in clusters {
        assert!(cluster.attributes.len() <= controller::ATTRIBUTES);
        once(cluster.attributes.iter().map(|(id, _)| *id));
    }
}

fn once<T: Ord>(all: impl Iterator<Item = T>) {
    let mut seen = BTreeSet::new();
    for one in all {
        assert!(seen.insert(one), "the same thing twice");
    }
}

/// A description's bounds, and that a record of it says what it says.
fn described(said: &jadpo_matter::Description) {
    for text in [
        &said.vendor_name,
        &said.product_name,
        &said.serial_number,
        &said.unique_id,
        &said.software_version,
    ]
    .into_iter()
    .flatten()
    {
        assert!((1..=64).contains(&text.chars().count()), "{text:?}");
        assert!(!text.chars().any(char::is_control), "{text:?}");
    }
    assert!(said.endpoints.len() <= 64);
    once(said.endpoints.iter().map(|endpoint| endpoint.number));
    for endpoint in &said.endpoints {
        assert!(endpoint.device_types.len() <= 64);
        assert!(endpoint.clusters.len() <= 64);
    }
    let said = jadpo_runtime::fabric::Description {
        vendor_name: said.vendor_name.clone(),
        product_name: said.product_name.clone(),
        serial_number: said.serial_number.clone(),
        unique_id: said.unique_id.clone(),
        software_version: said.software_version.clone(),
        endpoints: said
            .endpoints
            .iter()
            .map(|endpoint| jadpo_runtime::fabric::ReportEndpoint {
                number: endpoint.number,
                device_types: endpoint.device_types.clone(),
                clusters: endpoint.clusters.clone(),
                features: endpoint.features.clone(),
            })
            .collect(),
    };
    let record = runtime::redescribed(&json!({ "id": DEVICE }), &said);
    assert!(!runtime::differs(&record, &said), "{record}");
}

/// The device a record is of.
const DEVICE: &str = "00000000-0000-4000-8000-000000000001";

/// Each cluster of a report as the runtime keeps it: after nothing, after
/// what a device starts with, and after itself.
fn kept(clusters: &[Reported]) {
    for reported in clusters {
        let Some(cluster) = model::model::CLUSTERS
            .iter()
            .find(|known| known.id == reported.cluster)
        else {
            continue;
        };
        let attributes = elements(&reported.attributes);
        let start = runtime::merged(cluster, Map::new(), &runtime::defaults(cluster)).0;
        for before in [Map::new(), start] {
            let (state, changed, refused) = runtime::merged(cluster, before, &attributes);
            assert!(changed.len() + refused.len() <= attributes.len());
            storable(&Json::Object(state.clone()));
            for value in state.values() {
                let read = runtime::from_json(value).expect("what is kept reads");
                assert_eq!(&runtime::as_json(&read), value);
            }
            PROGRAM.with(
                |program| match runtime::event(program, cluster, &state, &changed) {
                    Ok(event) => assert!(event.is_some(), "no one hears {}", cluster.name),
                    Err(why) => assert_eq!(why, "a report past 64 KB", "{state:?}"),
                },
            );
            let (again, changed, _) = runtime::merged(cluster, state.clone(), &attributes);
            assert_eq!(again, state);
            assert!(changed.is_empty(), "the same report changed {changed:?}");
        }
    }
}

/// PostgreSQL's `jsonb` holds no NUL.
fn storable(state: &Json) {
    match state {
        Json::String(text) => assert!(!text.contains('\0'), "{text:?}"),
        Json::Array(items) => items.iter().for_each(storable),
        Json::Object(fields) => {
            for (name, value) in fields {
                assert!(!name.contains('\0'));
                storable(value);
            }
        }
        _ => {}
    }
}

/// A value: how deep it nests, and that it reads as it was written.
fn value(bytes: &[u8]) {
    let Some(read) = controller::tlv(bytes) else {
        return;
    };
    assert!(depth(&read) <= DEEPEST + 1);
    let written = controller::bytes(&read).expect("what reads can be written");
    let again = controller::tlv(&written).expect("what was written reads");
    assert!(same(&read, &again), "{read:?}\n{again:?}");
    let element = element(&read);
    let json = runtime::as_json(&element);
    if let Some(back) = runtime::from_json(&json) {
        assert_eq!(runtime::as_json(&back), json);
    }
}

fn depth(value: &Tlv) -> usize {
    1 + match value {
        Tlv::Struct(fields) => fields.iter().map(|(_, value)| depth(value)).max(),
        Tlv::List(items) => items.iter().map(depth).max(),
        _ => None,
    }
    .unwrap_or_default()
}

/// Whether two values are the same, a number that isn't one like itself.
fn same(a: &Tlv, b: &Tlv) -> bool {
    match (a, b) {
        (Tlv::Float(a), Tlv::Float(b)) => a.to_bits() == b.to_bits(),
        (Tlv::Struct(a), Tlv::Struct(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((at, a), (bt, b))| at == bt && same(a, b))
        }
        (Tlv::List(a), Tlv::List(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (a, b) => a == b,
    }
}

fn elements(attributes: &[(u32, Tlv)]) -> Vec<(u32, Element)> {
    attributes
        .iter()
        .map(|(id, value)| (*id, element(value)))
        .collect()
}

/// A value as the native host hands it to the runtime.
fn element(value: &Tlv) -> Element {
    match value {
        Tlv::Null => Element::Null,
        Tlv::Bool(flag) => Element::Bool(*flag),
        Tlv::Signed(number) => Element::Signed(*number),
        Tlv::Unsigned(number) => Element::Unsigned(*number),
        Tlv::Float(number) => Element::Float(*number),
        Tlv::Text(text) => Element::Text(text.clone()),
        Tlv::Bytes(bytes) => Element::Bytes(bytes.clone()),
        Tlv::Struct(fields) => Element::Struct(
            fields
                .iter()
                .map(|(tag, value)| (*tag, element(value)))
                .collect(),
        ),
        Tlv::List(items) => Element::List(items.iter().map(element).collect()),
    }
}

fn tlv(element: &Element) -> Tlv {
    match element {
        Element::Null => Tlv::Null,
        Element::Bool(flag) => Tlv::Bool(*flag),
        Element::Signed(number) => Tlv::Signed(*number),
        Element::Unsigned(number) => Tlv::Unsigned(*number),
        Element::Float(number) => Tlv::Float(*number),
        Element::Text(text) => Tlv::Text(text.clone()),
        Element::Bytes(bytes) => Tlv::Bytes(bytes.clone()),
        Element::Struct(fields) => {
            Tlv::Struct(fields.iter().map(|(tag, v)| (*tag, tlv(v))).collect())
        }
        Element::List(items) => Tlv::List(items.iter().map(tlv).collect()),
    }
}

/// Seed inputs: what a device says it is; each cluster's attributes as a
/// device starts with them, reported and read; answers to a command and a
/// write; values of each kind; a new device's advertisement with what it
/// says over Bluetooth; a Thread network's dataset, as text and as bytes;
/// and a border router's answer to the search with its side of a whole
/// session.
pub fn seeds() -> Vec<Vec<u8>> {
    let list = |numbers: &[u64]| Tlv::List(numbers.iter().map(|n| Tlv::Unsigned(*n)).collect());
    let mut servers: Vec<u64> = vec![0x1D];
    servers.extend(model::model::CLUSTERS.iter().map(|c| u64::from(c.id)));
    let identity = [
        (0, 0x1D, 3, list(&[1])),
        (0, 0x28, 1, Tlv::Text("Example".into())),
        (0, 0x28, 3, Tlv::Text("Plug".into())),
        (0, 0x28, 10, Tlv::Text("1.0".into())),
        (0, 0x28, 15, Tlv::Text("A1".into())),
        (0, 0x28, 18, Tlv::Text("0f".into())),
        (
            1,
            0x1D,
            0,
            Tlv::List(vec![Tlv::Struct(vec![
                (0, Tlv::Unsigned(0x010A)),
                (1, Tlv::Unsigned(3)),
            ])]),
        ),
        (1, 0x1D, 1, list(&servers)),
    ];
    let clusters: Vec<Vec<(u16, u32, u32, Tlv)>> = model::model::CLUSTERS
        .iter()
        .map(|cluster| {
            runtime::defaults(cluster)
                .iter()
                .map(|(id, value)| (1, cluster.id, *id, tlv(value)))
                .collect()
        })
        .collect();
    let message = |attributes: &[(u16, u32, u32, Tlv)], more| {
        controller::report_message(7, attributes, more).expect("a report's message")
    };
    let mut out = Vec::new();
    let mut whole = vec![message(&identity, true)];
    for (at, cluster) in clusters.iter().enumerate() {
        whole.push(message(cluster, at + 1 < clusters.len()));
        let one = message(cluster, false);
        out.push(input(REPORT, std::slice::from_ref(&one)));
        out.push(input(READ, std::slice::from_ref(&one)));
    }
    out.push(input(REPORT, &whole));
    out.push(input(REPORTS, &whole));
    let answers = [
        controller::invoke_answer(0),
        controller::invoke_answer(0x81),
        controller::write_answer(0),
        controller::write_answer(0x87),
    ]
    .map(|answer| answer.expect("an answer's message"));
    for (mode, answer) in [INVOKED, INVOKED, WRITTEN, WRITTEN]
        .into_iter()
        .zip(answers)
    {
        out.push(input(mode, &[answer]));
    }
    let mut nested = Tlv::Null;
    for _ in 0..DEEPEST {
        nested = Tlv::List(vec![nested]);
    }
    for value in [
        nested,
        Tlv::Struct(vec![
            (0, Tlv::Signed(-1)),
            (1, Tlv::Unsigned(u64::MAX)),
            (2, Tlv::Float(0.5)),
            (3, Tlv::Text("Heizkörper".into())),
            (4, Tlv::Bytes(vec![0, 255])),
            (5, Tlv::Bool(true)),
        ]),
    ] {
        let bytes = controller::bytes(&value).expect("a value's bytes");
        out.push(input(VALUE, &[bytes]));
    }
    for messages in [vec![vec![7; 40]], vec![vec![1; 400], vec![2; 3]]] {
        let mut pieces = vec![vec![0, 0x01, 0x0F, 0xF1, 0xFF, 0x01, 0x80, 0]];
        let frames = controller::nearby_frames(&messages);
        assert!(!frames.is_empty(), "a device's messages have frames");
        pieces.extend(frames);
        out.push(input(NEARBY, &pieces));
    }
    out.push(input(PLACE, &[answer()]));
    // The same network on every run, of no network there is.
    let made = thread::generate(&|bytes| {
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::try_from(at % 251).unwrap_or_default().wrapping_add(17);
        }
        true
    })
    .expect("a dataset");
    let digits: Vec<u8> = made.bytes().collect();
    let bytes = digits
        .chunks(2)
        .map(|two| {
            let two = std::str::from_utf8(two).expect("digits");
            u8::from_str_radix(two, 16).expect("a byte")
        })
        .collect::<Vec<u8>>();
    let sent = whole_session(&bytes);
    let datagrams: Vec<&[u8]> = sent.iter().map(Vec::as_slice).collect();
    assert!(session(&datagrams), "the session's seed gives no dataset");
    out.push(input(SESSION, &sent));
    out.push(input(FOUND, &answers_to_the_search()));
    out.push(input(DATASET, &[bytes]));
    out.push(input(DATASET, &[digits]));
    out.push(input(DATASET, &[made.to_uppercase().into_bytes()]));
    out
}

/// What a border router sends the client of [`session`] from its first
/// message to its dataset and its goodbye.
fn whole_session(dataset: &[u8]) -> Vec<Vec<u8>> {
    let drawn = Drawn(Cell::new(CLIENT));
    let random = |bytes: &mut [u8]| drawn.fill(bytes);
    let mut client = Client::new(&opens_nothing(), &random).expect("a client");
    let mut router = server::Server::new(&opens_nothing(), dataset, server::Way::Well);
    let mut sent = Vec::new();
    let mut waiting = vec![client.flight().expect("a hello")];
    while let Some(next) = waiting.pop() {
        for datagram in router.receive(&next) {
            let heard = client.receive(&datagram).expect("a session that opens");
            if heard.answer {
                waiting.push(client.flight().expect("an answer"));
            }
            if heard.opened {
                let ask = coap::request(REQUEST.0, REQUEST.1);
                waiting.push(client.send(&ask).expect("a request"));
            }
            for said in &heard.data {
                assert_eq!(answered(said), Some(dataset));
                sent.push(said.to_vec());
            }
            sent.push(datagram);
        }
    }
    assert!(router.open, "the session never opened");
    sent
}

/// An mDNS answer that names two border routers, one with its port and
/// addresses, a second message with the rest, and a third that names one
/// with its network.
fn answers_to_the_search() -> Vec<Vec<u8>> {
    const SERVICE: &[u8] = b"\x0a_meshcop-e\x04_udp\x05local\x00";
    const NETWORKS: &[u8] = b"\x08_meshcop\x04_udp\x05local\x00";
    const HOST: &[u8] = b"\x03hub\x05local\x00";
    let instance = |called: &[u8]| {
        let length = u8::try_from(called.len()).expect("a label");
        [&[length], called, SERVICE].concat()
    };
    let (one, two) = (instance(b"Hall hub"), instance(b"Study hub"));
    let any = [&b"\x08Hall hub"[..], NETWORKS].concat();
    let port = |port: u16| [&[0, 0, 0, 0], &port.to_be_bytes()[..], HOST].concat();
    // Each its name, type and data, in class `IN` for two minutes.
    let message = |records: &[(&[u8], u16, Vec<u8>)]| {
        let count = u16::try_from(records.len()).expect("a few records");
        let mut out = vec![0, 0, 0x84, 0, 0, 0];
        out.extend_from_slice(&count.to_be_bytes());
        out.extend_from_slice(&[0; 4]);
        for (name, kind, data) in records {
            out.extend_from_slice(name);
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(&[0, 1, 0, 0, 0, 120]);
            let length = u16::try_from(data.len()).expect("a short record");
            out.extend_from_slice(&length.to_be_bytes());
            out.extend_from_slice(data);
        }
        out
    };
    vec![
        message(&[
            (SERVICE, 12, one.clone()),
            (SERVICE, 12, two.clone()),
            (&one, 33, port(49191)),
            (HOST, 1, vec![192, 0, 2, 7]),
        ]),
        message(&[
            (&two, 33, port(49192)),
            (HOST, 28, [&[0xfe, 0x80][..], &[0; 13], &[1]].concat()),
        ]),
        message(&[
            (NETWORKS, 12, any.clone()),
            (&any, 16, b"\x04rv=1\x0ann=Example".to_vec()),
        ]),
    ]
}

/// What a device answers when it is asked for by its name: its port, its
/// settings and an address in each family, the names whole.
fn answer() -> Vec<u8> {
    const NAME: &[u8] = b"\x210000000000000001-0000000000000002\x07_matter\x04_tcp\x05local\0";
    const HOST: &[u8] = b"\x04plug\x05local\0";
    let records: [(&[u8], u8, Vec<u8>); 4] = [
        (NAME, 33, [&[0, 0, 0, 0, 0x15, 0xA4], HOST].concat()),
        (NAME, 16, b"\x07SII=500\x07SAI=300\x03T=1".to_vec()),
        (HOST, 28, [&[0xFE, 0x80][..], &[0; 13], &[7]].concat()),
        (HOST, 1, vec![192, 0, 2, 7]),
    ];
    let mut out = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
    for (name, kind, data) in records {
        out.extend(name);
        out.extend([0, kind, 0, 1, 0, 0, 0, 10, 0]);
        out.push(u8::try_from(data.len()).expect("a short record"));
        out.extend(data);
    }
    assert!(controller::Answer::read(&out, 1).is_some(), "it reads");
    out
}

fn input(mode: u8, pieces: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![mode];
    for piece in pieces {
        let length = u16::try_from(piece.len()).expect("a piece under 64 KB");
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(piece);
    }
    out
}
