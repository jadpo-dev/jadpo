//! What a watched device reports (area 11, "What devices report" and
//! "Subscriptions"; chunk MT6), against the virtual devices in
//! `examples/virtual_device.rs`: its whole state, then only what another
//! controller changed; nothing while nothing changes; unreachable once it
//! is stopped past its longest time without a report, and its state afresh
//! when it is started again; and gone when another controller removes the
//! fabric from it.

use std::time::{Duration, Instant};

use jadpo_matter::positions::{ACROSS, AWAY, NUMBER, PEOPLE, POSITIONS};
use jadpo_matter::{Controller, Happening, Reported, Tlv, Watch};

use crate::controller::{Device, controller, has_node, paired};

const PLUG: u64 = 0x21;
const ON_OFF: u32 = 0x0006;

/// How long a device is given to be asked something.
const SOON: Duration = Duration::from_secs(60);

/// The longest the devices here go without a report.
const LONGEST: &str = "2";

fn watch(clusters: &[u32]) -> Watch {
    Watch {
        node_id: PLUG,
        clusters: clusters.to_vec(),
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 2_000,
    }
}

/// What the controller next says, or `None` when it says nothing in
/// `within`.
pub(crate) fn next(controller: &Controller, within: Duration) -> Option<Happening> {
    let happenings = controller.happenings();
    futures_lite::future::block_on(futures_lite::future::or(happenings.recv(), async {
        async_io::Timer::after(within).await;
        None
    }))
}

/// Its next report within a minute.
pub(crate) fn report(
    controller: &Controller,
) -> (Vec<Reported>, Option<jadpo_matter::Description>) {
    match next(controller, Duration::from_secs(60)) {
        Some(Happening::Reported {
            node_id,
            clusters,
            description,
            ..
        }) => {
            assert_eq!(node_id, PLUG);
            (clusters, description)
        }
        other => panic!("expected a report, got {other:?}"),
    }
}

/// Whether the one cluster `clusters` holds, the plug's switch, is on.
fn on(clusters: &[Reported]) -> bool {
    let [reported] = clusters else {
        panic!("expected the plug's switch alone, got {clusters:?}")
    };
    assert_eq!((reported.endpoint, reported.cluster), (1, ON_OFF));
    assert!(reported.version.is_some());
    match reported.attributes.iter().find(|(id, _)| *id == 0) {
        Some((_, jadpo_matter::Tlv::Bool(on))) => *on,
        other => panic!("expected `OnOff`, got {other:?}"),
    }
}

fn switch(controller: &Controller, node_id: i64, on: bool) {
    let ask = jadpo_matter::Asking::Invoke {
        endpoint: 1,
        cluster: ON_OFF,
        command: u32::from(on),
        fields: Vec::new(),
    };
    let done = futures_lite::future::block_on(controller.ask(node_id, ask, 10_000));
    assert_eq!(done, jadpo_matter::Answered::Done);
}

#[test]
fn a_watched_device_reports_its_state_and_then_what_another_controller_changed() {
    let mut plug = Device::start("plug", &["--max-interval", LONGEST]);
    let ours = controller(true);
    let paired_as = paired(&ours, &plug, PLUG);
    assert!(ours.watch(watch(&[ON_OFF])));

    let (clusters, description) = report(&ours);
    assert!(!on(&clusters));
    let said = description.expect("what the device says it is");
    assert_eq!(
        said.software_version,
        paired_as.description.software_version
    );
    let endpoints = |description: &jadpo_matter::Description| -> Vec<(u16, Vec<u32>, Vec<u32>)> {
        description
            .endpoints
            .iter()
            .map(|endpoint| {
                (
                    endpoint.number,
                    endpoint.device_types.clone(),
                    endpoint.clusters.clone(),
                )
            })
            .collect()
    };
    assert_eq!(endpoints(&said), endpoints(&paired_as.description));

    // The device still reports that it is there, which isn't news.
    assert_eq!(next(&ours, Duration::from_secs(6)), None);

    // Another app's controller, let in by a pairing window.
    plug.tell("window", "window");
    let theirs = controller(true);
    paired(&theirs, &plug, 0x99);
    switch(&theirs, 0x99, true);
    let (clusters, description) = report(&ours);
    assert!(on(&clusters));
    assert_eq!(clusters[0].attributes.len(), 1, "only what changed");
    assert_eq!(description, None);
    assert_eq!(next(&ours, Duration::from_secs(6)), None);

    // Its own switch, pressed, is reported too.
    plug.tell("off", "on");
    let (clusters, _) = report(&ours);
    assert!(!on(&clusters));

    // Watched no longer, it says nothing more.
    assert!(ours.unwatch(PLUG));
    plug.tell("on", "on");
    assert_eq!(next(&ours, Duration::from_secs(4)), None);
}

#[test]
fn a_stopped_device_is_unreachable_and_reports_its_state_when_it_returns() {
    let folder = tempfile();
    let kept = folder.join("device");
    let kept = kept.to_str().expect("a path that is text");
    let plug = Device::start("plug", &["--max-interval", LONGEST, "--keep", kept]);
    let ours = controller(true);
    paired(&ours, &plug, PLUG);
    ours.watch(watch(&[ON_OFF]));
    let (clusters, _) = report(&ours);
    assert!(!on(&clusters));

    drop(plug);
    let stopped = Instant::now();
    assert_eq!(
        next(&ours, Duration::from_secs(120)),
        Some(Happening::Unreachable { node_id: PLUG })
    );
    assert!(
        stopped.elapsed() >= Duration::from_secs(2),
        "it had until its longest time without a report"
    );
    // Said once, however often it is tried again.
    assert_eq!(next(&ours, Duration::from_secs(8)), None);

    // Started again, switched on and with other software, it is the same
    // device with the same fabric.
    let plug = Device::start(
        "plug",
        &[
            "--max-interval",
            LONGEST,
            "--keep",
            kept,
            "--switch",
            "on",
            "--software",
            "1.1",
        ],
    );
    plug.fabrics_until(has_node(PLUG), Duration::from_secs(10));
    let happened = next(&ours, Duration::from_secs(120));
    let Some(Happening::Reported {
        clusters,
        description,
        ..
    }) = happened
    else {
        panic!("expected its state, got {happened:?}")
    };
    assert!(on(&clusters));
    assert!(clusters[0].attributes.len() > 1, "its whole state");
    let said = description.expect("what the device says it is");
    assert_eq!(said.software_version.as_deref(), Some("1.1"));
    assert_eq!(next(&ours, Duration::from_secs(6)), None);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_device_another_controller_removes_the_fabric_from_has_left() {
    let mut plug = Device::start("plug", &["--max-interval", LONGEST]);
    let ours = controller(true);
    paired(&ours, &plug, PLUG);
    ours.watch(watch(&[]));
    let (clusters, description) = report(&ours);
    assert!(clusters.is_empty());
    assert!(description.is_some());

    plug.tell("window", "window");
    let theirs = controller(true);
    paired(&theirs, &plug, 0x99);
    plug.tell("window", "window");
    let another = controller(true);
    paired(&another, &plug, 0x77);
    let fabrics = plug.fabrics_until(
        |fabrics| {
            [PLUG, 0x99, 0x77]
                .iter()
                .all(|node| has_node(*node)(fabrics))
        },
        Duration::from_secs(10),
    );
    let index = |node: u64| {
        fabrics
            .iter()
            .find(|fabric| fabric["node_id"] == format!("{node:016X}"))
            .and_then(|fabric| fabric["index"].as_u64())
            .expect("the index of a fabric on the device")
    };
    // RemoveFabric, as another app sends it when a person removes one
    // there.
    let remove = |controller: &Controller, node: i64, index: u64| {
        let ask = jadpo_matter::Asking::Invoke {
            endpoint: 0,
            cluster: 0x003E,
            command: 0x0A,
            fields: vec![(0, jadpo_matter::Tlv::Unsigned(index))],
        };
        let _ = futures_lite::future::block_on(controller.ask(node, ask, 10_000));
    };

    // One that leaves its own fabric leaves this one alone, though the
    // device may say so here too.
    remove(&another, 0x77, index(0x77));
    plug.fabrics_until(|fabrics| !has_node(0x77)(fabrics), Duration::from_secs(10));
    assert_eq!(next(&ours, Duration::from_secs(6)), None);

    remove(&theirs, 0x99, index(PLUG));
    plug.fabrics_until(|fabrics| !has_node(PLUG)(fabrics), Duration::from_secs(10));
    assert_eq!(
        next(&ours, Duration::from_secs(60)),
        Some(Happening::Left { node_id: PLUG })
    );
}

/// A device says it is leaving before it answers the removal, which its
/// subscription's task hears while the removal still waits.
#[test]
fn a_watched_device_is_removed_and_answers() {
    let plug = Device::start("plug", &[]);
    let ours = controller(true);
    paired(&ours, &plug, PLUG);
    assert!(ours.watch(watch(&[ON_OFF])));
    report(&ours);
    let removed = futures_lite::future::block_on(ours.remove(PLUG));
    assert_eq!(removed, jadpo_matter::Removal::Removed);
    plug.fabrics_until(<[serde_json::Value]>::is_empty, Duration::from_secs(10));
}

/// A folder of this test's own.
pub(crate) fn tempfile() -> std::path::PathBuf {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("randomness");
    let folder = std::env::temp_dir().join(format!(
        "jadpo-matter-reports-{:016x}",
        u64::from_le_bytes(bytes)
    ));
    std::fs::create_dir_all(&folder).expect("a folder for the device");
    folder
}

/// The people a report of positions lists.
fn people(clusters: &[Reported]) -> Vec<(u64, i64, i64)> {
    let [reported] = clusters else {
        panic!("expected positions alone, got {clusters:?}")
    };
    assert_eq!((reported.endpoint, reported.cluster), (1, POSITIONS));
    let [(PEOPLE, Tlv::List(people))] = reported.attributes.as_slice() else {
        panic!("expected a list of people, got {reported:?}")
    };
    people
        .iter()
        .map(
            |person| match [NUMBER, ACROSS, AWAY].map(|field| person.field(field)) {
                [
                    Some(Tlv::Unsigned(number)),
                    Some(Tlv::Signed(across)),
                    Some(Tlv::Signed(away)),
                ] => (*number, *across, *away),
                other => panic!("expected a person, got {other:?}"),
            },
        )
        .collect()
}

/// A sensor watched for where people are is asked to say it, and says it
/// again once it has been started again; what it said before it was asked
/// this time isn't news.
#[test]
fn a_sensor_watched_for_positions_is_asked_for_them_and_says_who_is_where() {
    let folder = tempfile();
    let kept = folder.join("device");
    let kept = kept.to_str().expect("a path that is text");
    let flags = ["--max-interval", LONGEST, "--keep", kept];
    let mut sensor = Device::start("presence_sensor", &flags);
    let ours = controller(true);
    let said = paired(&ours, &sensor, PLUG).description;
    let positions: Vec<(u16, u32)> = said
        .endpoints
        .iter()
        .flat_map(|endpoint| endpoint.clusters.iter().map(|id| (endpoint.number, *id)))
        .filter(|(_, id)| jadpo_matter::positions::is_source(*id))
        .collect();
    assert_eq!(positions.len(), 1, "{said:?}");
    assert!(ours.watch(Watch {
        positions: positions.clone(),
        ..watch(&[])
    }));
    let (clusters, _) = report(&ours);
    assert_eq!(clusters, Vec::new(), "nobody has been placed yet");
    assert!(sensor.said("locating", SOON).is_some(), "it is asked");

    sensor.tell("people 4,-231,667 0,141,108", "people");
    let (clusters, _) = report(&ours);
    assert_eq!(people(&clusters), [(0, 141, 108), (4, -231, 667)]);
    sensor.tell("people", "people");
    let (clusters, _) = report(&ours);
    assert_eq!(people(&clusters), []);

    drop(sensor);
    assert_eq!(
        next(&ours, Duration::from_secs(120)),
        Some(Happening::Unreachable { node_id: PLUG })
    );
    let mut sensor = Device::start("presence_sensor", &flags);
    report(&ours);
    assert!(sensor.said("locating", SOON).is_some(), "it is asked");
    sensor.tell("people 1,5,-6", "people");
    let (clusters, _) = report(&ours);
    assert_eq!(people(&clusters), [(1, 5, -6)]);
}
