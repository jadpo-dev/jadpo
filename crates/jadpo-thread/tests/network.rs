//! OpenThread run over a radio (area 11, "Through a radio of Jadpo's
//! own"; chunk MT12): processes, each with a simulated radio of its own,
//! that form and join a network, and radios that fail while they are used.
//!
//! OpenThread's state is one a process, so each radio runs in a process of
//! its own: this test binary run again, for [`a_process_with_a_radio`]
//! alone.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::Ipv6Addr;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jadpo_thread::border::Side;
use jadpo_thread::border::nd::Prefix;
use jadpo_thread::hdlc::{Decoder, encoded};
use jadpo_thread::{Config, Happened, Mesh, Radio, State, Status};
use zeroize::Zeroizing;

use crate::line;
use crate::simulated::Air;

/// Longer than forming a network takes, some seven seconds, on a machine
/// busy with other tests.
const PATIENCE: Duration = Duration::from_secs(90);

const DEVICE: &str = "JADPO_TEST_RADIO";

/// A network of its own, in hexadecimal: new for each test.
pub(crate) fn dataset() -> String {
    jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok()).unwrap()
}

#[test]
#[ignore = "run by the tests below, in a process of its own"]
fn a_process_with_a_radio() {
    let Some(device) = std::env::var_os(DEVICE) else {
        return;
    };
    let mut text = String::new();
    BufReader::new(std::io::stdin())
        .read_line(&mut text)
        .unwrap();
    let mesh = Mesh::default();
    // A border router with no interface of its own, which takes Linux.
    let border = Side::new(u32::MAX);
    let config = Config {
        device: device.into(),
        dataset: Zeroizing::new(bytes(text.trim())),
        mesh: mesh.clone(),
        border: Some(border.clone()),
    };
    let radio = Radio::start(config, |happened| {
        let line = match happened {
            Happened::Refused(refusal) => format!("refused: {refusal}"),
            Happened::Joined { firmware, role } => format!("{}: {firmware}", role.name()),
            Happened::Lost(why) => format!("lost: {why}"),
            Happened::Stopped(why) => format!("stopped: {why}"),
        };
        // Straight to the file: the test harness holds what is printed.
        let _ = writeln!(std::io::stderr(), "said {line}");
    });
    std::thread::spawn(move || {
        let mut known = Vec::new();
        loop {
            let found = mesh.registered();
            if found != known {
                let names: Vec<_> = found.iter().map(|one| one.instance.as_str()).collect();
                let _ = writeln!(std::io::stderr(), "said registered: {}", names.join(" "));
                known = found;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
    let radio = radio.unwrap();
    let stopping = AtomicBool::new(false);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            let mut known = None;
            while !stopping.load(Ordering::SeqCst) {
                let now = radio.status();
                if known.as_ref() != Some(&now) {
                    let _ = writeln!(std::io::stderr(), "said status: {}", shown(&now));
                    known = Some(now);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        threads.spawn(|| {
            let mut known = Vec::new();
            while !stopping.load(Ordering::SeqCst) {
                let range = border.network().map(|network| network.route);
                let is_found = |at: &Ipv6Addr| range == Some(Prefix::of(*at));
                let there = border.registered();
                let there = there
                    .iter()
                    .filter(|one| one.addresses.iter().any(is_found));
                let now: Vec<String> = there.map(|one| one.instance.clone()).collect();
                if now != known {
                    let _ = writeln!(std::io::stderr(), "said publishes: {}", now.join(" "));
                }
                known = now;
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        threads.spawn(|| {
            let mut known = None;
            while !stopping.load(Ordering::SeqCst) {
                let now = border.network().map(|network| network.route);
                if now != known {
                    let now = now.map_or("none".to_string(), |range| range.to_string());
                    let _ = writeln!(std::io::stderr(), "said range: {now}");
                }
                known = now;
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        // Until the test closes this process's input.
        let _ = std::io::stdin().read(&mut [0]);
        stopping.store(true, Ordering::SeqCst);
    });
    drop(radio);
    let _ = writeln!(std::io::stderr(), "said closed");
}

/// How a radio is, on one line.
fn shown(status: &Status) -> String {
    let state = match &status.state {
        State::Opening => "opening".to_string(),
        State::Refused(refusal) => format!("refused, {}", refusal.found()),
        State::Joining => "joining".to_string(),
        State::Joined(role) => format!("joined as {}", role.name()),
        State::Lost(why) => format!("lost, {why}"),
        State::Stopped { why, .. } => format!("stopped, {why}"),
    };
    let network = status.network.as_ref().map(|network| {
        format!(
            "{} {} {:04x}",
            network.name, network.channel, network.pan_id
        )
    });
    let part = |part: Option<&str>| part.unwrap_or("none").to_string();
    format!(
        "{state}; {}; {}",
        part(network.as_deref()),
        part(status.firmware.as_deref())
    )
}

/// The name, channel and PAN id in a dataset, as [`shown`] has them.
fn named(dataset: &str) -> String {
    let dataset = bytes(dataset);
    let mut rest = &dataset[..];
    let (mut name, mut channel, mut pan_id) = (String::new(), 0, 0);
    while let [part, length, after @ ..] = rest {
        let (value, after) = after.split_at(usize::from(*length));
        match (part, value) {
            (0, [_, a, b]) => channel = u16::from_be_bytes([*a, *b]),
            (1, [a, b]) => pan_id = u16::from_be_bytes([*a, *b]),
            (3, name_of) => name = String::from_utf8(name_of.to_vec()).unwrap(),
            _ => {}
        }
        rest = after;
    }
    format!("{name} {channel} {pan_id:04x}")
}

pub(crate) fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// What a new device registers.
#[cfg(feature = "testing")]
pub(crate) fn registers() -> jadpo_thread::testing::Task {
    jadpo_thread::testing::Task::Register(jadpo_thread::testing::Service {
        instance: "0011223344556677".to_string(),
        kind: "_matterc._udp".to_string(),
        subtypes: vec!["_L3840".to_string(), "_CM".to_string()],
        text: vec![("D".to_string(), "3840".to_string())],
    })
}

/// A device as others make them, registering by OpenThread's own client.
#[cfg(feature = "testing")]
#[test]
#[ignore = "run by a test below, in a process of its own"]
fn a_process_with_a_device() {
    let Some(device) = std::env::var_os(DEVICE) else {
        return;
    };
    let mut text = String::new();
    BufReader::new(std::io::stdin())
        .read_line(&mut text)
        .unwrap();
    std::thread::spawn(|| {
        let _ = std::io::stdin().read(&mut [0]);
        let _ = writeln!(std::io::stderr(), "said closed");
        std::process::exit(0);
    });
    let (send, tasks) = async_channel::unbounded();
    let _ = send.send_blocking(registers());
    let dataset = bytes(text.trim());
    let say = |said| {
        let _ = writeln!(std::io::stderr(), "said {said}");
    };
    // No program is behind it, so the port is nobody's.
    let why = jadpo_thread::testing::run(Path::new(&device), &dataset, 9, &tasks, &say);
    panic!("{why}");
}

/// Such a process, and what it says.
struct Process {
    running: Child,
    said: Receiver<String>,
    heard: Vec<String>,
}

impl Process {
    fn new(device: &Path, dataset: &str) -> Process {
        Process::of("network::a_process_with_a_radio", device, dataset)
    }

    /// The one that `run`, a test here, is.
    fn of(run: &str, device: &Path, dataset: &str) -> Process {
        let mut running = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", run, "--ignored", "--nocapture"])
            .env(DEVICE, device)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = running.stdin.as_ref().unwrap();
        writeln!(input, "{dataset}").unwrap();
        let (say, said) = channel();
        let lines = BufReader::new(running.stderr.take().unwrap()).lines();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = say.send(line);
            }
        });
        Process {
            running,
            said,
            heard: Vec::new(),
        }
    }

    /// Waits until it says something that starts with `words`: all of it.
    fn says(&mut self, words: &str) -> String {
        let start = Instant::now();
        loop {
            let left = PATIENCE.saturating_sub(start.elapsed());
            let Ok(line) = self.said.recv_timeout(left) else {
                panic!("never said `{words}`: {:#?}", self.heard);
            };
            self.heard.push(line.clone());
            if let Some(said) = line.strip_prefix("said ")
                && said.starts_with(words)
            {
                return said.to_string();
            }
        }
    }

    /// What it said that starts with `words`, before now or once it does.
    fn has_said(&mut self, words: &str) -> String {
        let said = |line: &String| {
            line.strip_prefix("said ")?
                .strip_prefix(words)
                .map(str::to_string)
        };
        match self.heard.iter().find_map(said) {
            Some(rest) => rest,
            None => self.says(words)[words.len()..].to_string(),
        }
    }

    /// Stops it as an app stops, and gives all it said.
    fn closed(mut self) -> Vec<String> {
        drop(self.running.stdin.take());
        self.says("closed");
        assert!(self.running.wait().unwrap().success());
        std::mem::take(&mut self.heard)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.running.kill();
        let _ = self.running.wait();
    }
}

/// The chunk's own: two processes form and join one network from one
/// dataset, and one with another dataset stays apart. Each is its network's
/// border router, and those of one network give it one address range (chunk
/// MT17).
#[test]
fn two_processes_form_and_join_one_network_from_one_dataset() {
    let air = Air::new(0);
    let radios = [air.radio(1), air.radio(2), air.radio(3)];
    let (network, other) = (dataset(), dataset());
    let mut first = Process::new(radios[0].path(), &network);
    let said = first.says("leader");
    assert!(said.starts_with("leader: OPENTHREAD/"), "{said}");
    let said = first.says("status: joined");
    let expected = format!("status: joined as leader; {}; OPENTHREAD/", named(&network));
    assert!(said.starts_with(&expected), "{said}, not {expected}");
    // The second finds the first's network and joins it, rather than
    // forming one of its own, and is soon a router on it.
    let mut second = Process::new(radios[1].path(), &network);
    let mut apart = Process::new(radios[2].path(), &other);
    second.says("child");
    second.says("router");
    apart.says("leader");
    let given = first.has_said("range: fd");
    assert_eq!(second.has_said("range: fd"), given);
    assert_ne!(apart.has_said("range: fd"), given);
    for (process, never) in [(first, "child"), (second, "leader"), (apart, "child")] {
        let heard = process.closed();
        let said = |words: &str| heard.iter().any(|line| line.starts_with(words));
        assert!(!said(&format!("said {never}")), "{heard:#?}");
        // The networks' keys are nowhere in what a process says.
        for dataset in [&network, &other] {
            assert!(!heard.iter().any(|line| line.contains(&dataset[..32])));
        }
    }
}

/// A network has one server for its devices to register with: a second
/// Jadpo on it steps back, and takes over when the first stops, to which
/// the device then goes by itself. Only the one it is registered with has it
/// published on the home's network, at an address of the range both give
/// (chunk MT18).
#[cfg(feature = "testing")]
#[test]
fn a_device_registers_with_one_server_and_with_the_next_when_it_stops() {
    const NAMED: &str = "registered: 0011223344556677";
    const PUBLISHES: &str = "publishes: 0011223344556677";
    let air = Air::new(2);
    let radios = [air.radio(1), air.radio(2), air.radio(3)];
    let network = dataset();
    // The device forms the network, which outlasts the first server.
    let device = "network::a_process_with_a_device";
    let mut device = Process::of(device, radios[0].path(), &network);
    device.says("attached");
    let mut first = Process::new(radios[1].path(), &network);
    first.says(NAMED);
    device.says("registered 0011223344556677");
    first.has_said(PUBLISHES);
    let mut second = Process::new(radios[2].path(), &network);
    second.says("child");
    // Longer than a server waits before it says it is there.
    std::thread::sleep(Duration::from_secs(6));
    let said: Vec<String> = second.said.try_iter().collect();
    let has = |line: &String| line.contains(NAMED) || line.contains("publishes: ");
    assert!(!said.iter().any(has), "{said:#?}");
    first.closed();
    second.says(PUBLISHES);
    device.closed();
    second.closed();
}

/// A radio that hangs, and one that restarts by itself, are each noticed,
/// and the network is taken up again as the same device.
#[test]
fn a_radio_that_is_lost_is_used_again_once_it_is_back() {
    let air = Air::new(1);
    let (first, mut second) = (air.radio(1), air.radio(2));
    let network = dataset();
    let mut leader = Process::new(first.path(), &network);
    leader.says("leader");
    let mut router = Process::new(second.path(), &network);
    router.says("router");
    second.stop();
    let said = router.says("lost");
    assert_eq!(said, "lost: it stopped answering");
    router.says("refused: nothing answered");
    // It is lost still, not refused, and what it was is known.
    let said = router.says("status: lost, nothing answered");
    let of = format!("; {}; OPENTHREAD/", named(&network));
    assert!(said.contains(&of), "{said}");
    second.start();
    router.says("router");
    // One that restarts too fast to be missed says so itself.
    second.start();
    assert_eq!(router.says("lost"), "lost: it reset by itself");
    router.says("router");
    router.closed();
    leader.closed();
}

/// A radio unplugged, and plugged in again as another device under the same
/// name, is in use again within a minute, with nothing restarted.
#[test]
fn a_radio_plugged_in_again_is_in_use_within_a_minute() {
    let air = Air::new(3);
    let folder = std::env::temp_dir().join(format!("jadpo-radio-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let name = folder.join("radio");
    let _ = std::fs::remove_file(&name);
    let radio = air.radio(1);
    std::os::unix::fs::symlink(radio.path(), &name).unwrap();
    let network = dataset();
    let mut process = Process::new(&name, &network);
    process.says("leader");
    std::fs::remove_file(&name).unwrap();
    drop(radio);
    process.says("lost");
    process.says("refused: there is no such device");
    process.says("status: lost, there is no such device");
    // Long enough that its next try is 13 seconds off, unless it looks.
    std::thread::sleep(Duration::from_secs(17));
    let radio = air.radio(1);
    std::os::unix::fs::symlink(radio.path(), &name).unwrap();
    let back = Instant::now();
    process.says("status: joining");
    let taken_up = back.elapsed();
    assert!(taken_up < Duration::from_secs(10), "{taken_up:?}");
    process.says("leader");
    let joined = back.elapsed();
    assert!(joined < Duration::from_secs(60), "{joined:?}");
    process.closed();
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A radio on other firmware is refused by a running app, naming it, and
/// asked no more.
#[test]
fn a_radio_on_other_firmware_is_refused_naming_what_it_found() {
    let zigbee = line::Radio::answering(|bytes| {
        let reset = bytes
            .windows(4)
            .any(|some| some == [0xC0, 0x38, 0xBC, 0x7E]);
        if reset {
            vec![0xC1, 0x02, 0x0B, 0x0A, 0x52, 0x7E]
        } else {
            Vec::new()
        }
    });
    let mut process = Process::new(&zigbee.path, &dataset());
    let said = process.says("refused");
    assert_eq!(
        said,
        "refused: it runs Silicon Labs' Zigbee firmware. Flash it with OpenThread's radio co-processor firmware (`ot-rcp`)"
    );
    let said = process.says("status: refused");
    assert_eq!(
        said,
        "status: refused, it runs Silicon Labs' Zigbee firmware; none; none"
    );
    process.closed();
}

/// A radio of the test's own that OpenThread takes for one, which hears
/// nobody. After its answer to each frame it sends what `more` gives for
/// that frame.
fn alone(mut more: impl FnMut(&[u8]) -> Vec<u8> + Send + 'static) -> line::Radio {
    let mut decoder = Decoder::default();
    line::Radio::answering(move |bytes| {
        let mut out = Vec::new();
        for frame in bytes.iter().filter_map(|&byte| decoder.take(byte)) {
            let value: &[u8] = match frame[..] {
                [_, 1, ..] => {
                    out.extend(encoded(&RESET));
                    continue;
                }
                [_, 2, 1, ..] => &[4, 3],
                [_, 2, 2, ..] => b"OPENTHREAD/alone\0",
                [_, 2, 5, ..] => &[0x22, 0x81, 0x04],
                // It counts and secures its frames itself.
                [_, 2, 0x8B, 0x24, ..] => &[0x20],
                [_, 2, 8, ..] => &[2; 8],
                _ => &[0; 8],
            };
            // The property asked for or set, one or two bytes long.
            let long = 1 + frame[2..]
                .iter()
                .take_while(|&&byte| byte & 0x80 != 0)
                .count();
            let property = &frame[2..(2 + long).min(frame.len())];
            out.extend(encoded(&[&[frame[0], 6][..], property, value].concat()));
            out.extend(more(&frame));
        }
        out
    })
}

/// A reset nobody asked for, or one that was.
const RESET: [u8; 4] = [0x80, 6, 0, 114];

/// The counter a radio secures its frames with never goes back under one
/// key, or the cipher would hide nothing: after a reset it goes on past
/// any it can have used, and is given after the keys, since a radio may
/// count from nothing under the keys it is given.
#[test]
fn a_radio_that_reset_counts_on_from_where_it_was() {
    let sets = Arc::new(Mutex::new(Vec::new()));
    let resets = Arc::new(AtomicBool::new(false));
    let (kept, asked) = (Arc::clone(&sets), Arc::clone(&resets));
    let radio = alone(move |frame| {
        match frame[1..] {
            [3, 0x80, 0x10, ..] => kept.lock().unwrap().push(None),
            [3, 0x81, 0x10, a, b, c, d, ..] => {
                let counter = u32::from_le_bytes([a, b, c, d]);
                kept.lock().unwrap().push(Some(counter));
            }
            _ => {}
        }
        if asked.swap(false, Ordering::SeqCst) {
            return encoded(&RESET);
        }
        Vec::new()
    });
    let mut process = Process::new(&radio.path, &dataset());
    process.says("leader");
    let before = std::mem::take(&mut *sets.lock().unwrap());
    resets.store(true, Ordering::SeqCst);
    process.says("lost: it reset by itself");
    process.says("leader");
    process.closed();
    let after = sets.lock().unwrap().clone();
    for (sets, least) in [(before, 0), (after, 1000)] {
        // The keys, then the counter.
        let keys = sets.iter().rposition(Option::is_none).unwrap();
        let counter = sets.get(keys + 1).copied().flatten();
        assert!(counter.is_some_and(|counter| counter >= least), "{sets:?}");
    }
}

/// A radio that starts as one should, then sends whatever it likes: the
/// process neither stops nor takes any of it for the network's.
#[test]
fn a_radio_that_sends_nonsense_stops_nothing() {
    let (mut seed, mut started) = (0x2545_F491_u32, false);
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed.to_le_bytes()[0]
    };
    let radio = alone(move |frame| {
        // The radio's stream, from which its frames come, is on.
        started |= frame[1..].starts_with(&[3, 0x37, 1]);
        let mut out = Vec::new();
        for _ in 0..if started { 8 } else { 0 } {
            // Received frames of any length and content, then anything.
            let length = usize::from(random()) % 200;
            let mut nonsense = match random() % 4 {
                0 => vec![0x80, 6, 0x71, random(), random() % 2],
                1 => vec![0x80, 6, 0x71, 127, 0],
                2 => vec![0x80 | (random() % 16), 6, random(), random()],
                _ => Vec::new(),
            };
            nonsense.extend((0..length).map(|_| random()));
            // A reset would only have it started again.
            if !jadpo_thread::spinel::read(&nonsense).is_some_and(|told| told.is_reset()) {
                out.extend(encoded(&nonsense));
            }
            out.extend((0..length % 7).map(|_| random()));
        }
        out
    });
    let mut process = Process::new(&radio.path, &dataset());
    // It forms its own network over it: nothing it sent was believed.
    process.says("leader: OPENTHREAD/alone");
    std::thread::sleep(Duration::from_secs(10));
    let heard = process.closed();
    assert!(
        !heard.iter().any(|line| line.contains("panicked")),
        "{heard:#?}"
    );
}
