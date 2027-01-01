//! What a device may not do to the controller (area 11, "What a device
//! can't do"; docs/security.md), against the virtual devices' hostile modes
//! in `examples/virtual_device.rs`: nothing a device or anything else on the
//! network sends unsigned removes a device, holds the controller up or
//! keeps a pairing going.

use std::time::{Duration, Instant};

use jadpo_matter::controller::Refusal;
use jadpo_matter::{Answered, Asking, Happening, Removal, Watch};

use crate::controller::{Device, controller, ended, has_node, paired, request};
use crate::reports::{next, report, tempfile};

/// A device says how many rounds its passcode's key takes before it has
/// shown that it knows the passcode, so one past what Matter allows is
/// refused without a round of it.
#[test]
fn a_device_asking_for_more_key_derivation_than_matter_allows_is_refused() {
    let controller = controller(true);
    for rounds in ["999", "100001", "4294967295"] {
        let device = Device::start("plug", &["--iterations", rounds]);
        assert!(controller.pair(request(2, device.code())));
        match ended(&controller, Duration::from_secs(90)) {
            (
                _,
                Happening::Failed {
                    refusal, detail, ..
                },
            ) => {
                assert_eq!(refusal, Refusal::Refused, "{rounds}: {detail}");
                assert!(detail.contains("key derivation"), "{rounds}: {detail}");
            }
            (_, other) => panic!("{rounds}: expected refused, got {other:?}"),
        }
    }
    // As many as Matter allows are derived, and the controller goes on.
    let device = Device::start("plug", &[]);
    paired(&controller, &device, 3);
}

/// Anything on the network can say it is busy, for as long as it likes: a
/// device sharing its discriminator pairs all the same, and a pairing with
/// none but it ends, having asked it a few times.
#[test]
fn a_device_that_is_always_busy_holds_no_pairing_up() {
    let controller = controller(true);
    let busy = Device::start("plug", &["--busy", "1000"]);
    let meant = Device::start_at("plug", busy.discriminator(), &[]);
    paired(&controller, &meant, 2);
    drop(meant);
    busy.asked();

    let began = Instant::now();
    assert!(controller.pair(request(3, busy.code())));
    match ended(&controller, Duration::from_secs(200)) {
        (
            _,
            Happening::Failed {
                refusal, detail, ..
            },
        ) => {
            assert_eq!(refusal, Refusal::Refused, "{detail}");
            assert!(detail.contains("busy pairing"), "{detail}");
        }
        (_, other) => panic!("expected refused, got {other:?}"),
    }
    // Longer than a device holds a pairing that went quiet.
    assert!(began.elapsed() > Duration::from_secs(60));
    // Fewer in all than the 20 a device closes its window after.
    assert!((2..20).contains(&busy.asked()));
}

/// Anything on the network can answer for a device's address, and say that
/// it holds none of the fabric, which nothing signs. The device doesn't
/// answer, then: it is neither removed nor taken to have left.
#[test]
fn a_device_disowned_by_an_unsigned_answer_is_unreachable_and_never_left() {
    let folder = tempfile();
    let kept = folder.join("device");
    let kept = kept.to_str().expect("a path that is text");
    let ours = controller(true);
    let plug = Device::start("plug", &["--max-interval", "2", "--keep", kept]);
    paired(&ours, &plug, 0x21);
    plug.fabrics_until(has_node(0x21), Duration::from_secs(10));
    let watch = Watch {
        node_id: 0x21,
        clusters: vec![0x0006],
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 2_000,
    };
    assert!(ours.watch(watch));
    report(&ours);
    drop(plug);

    let plug = Device::start(
        "plug",
        &["--max-interval", "2", "--keep", kept, "--disowns"],
    );
    plug.fabrics_until(has_node(0x21), Duration::from_secs(10));
    assert_eq!(
        next(&ours, Duration::from_secs(120)),
        Some(Happening::Unreachable { node_id: 0x21 })
    );
    let until = Instant::now() + Duration::from_secs(60);
    while !ours.handle().disowned(0x21) {
        assert!(Instant::now() < until, "it is known to have said so");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        futures_lite::future::block_on(ours.remove(0x21)),
        Removal::Unreachable
    );
    assert_eq!(next(&ours, Duration::from_secs(8)), None);

    // Answered for by itself again, it reports its state as before.
    drop(plug);
    let plug = Device::start("plug", &["--max-interval", "2", "--keep", kept]);
    plug.fabrics_until(has_node(0x21), Duration::from_secs(10));
    assert!(matches!(
        next(&ours, Duration::from_secs(120)),
        Some(Happening::Reported { .. })
    ));
    assert!(!ours.handle().disowned(0x21));
    let _ = std::fs::remove_dir_all(&folder);
}

/// A report has no end but the one the device gives it. One that goes on is
/// given up, and meanwhile the other devices are heard and answer.
#[test]
fn a_device_reporting_without_end_is_dropped_and_holds_no_other_up() {
    let ours = controller(true);
    let mut endless = Device::start("thermostat", &["--endless", "--max-interval", "2"]);
    paired(&ours, &endless, 0x31);
    let mut plug = Device::start("plug", &["--max-interval", "2"]);
    paired(&ours, &plug, 0x21);
    let watch = |node_id, cluster| Watch {
        node_id,
        clusters: vec![cluster],
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 2_000,
    };
    assert!(ours.watch(watch(0x31, 0x0201)));
    assert!(ours.watch(watch(0x21, 0x0006)));
    let (clusters, _) = report(&ours);
    assert_eq!(clusters.len(), 1);

    for pressed in ["on", "off", "on"] {
        let began = Instant::now();
        plug.tell(pressed, "on");
        let (clusters, _) = report(&ours);
        assert_eq!(clusters.len(), 1, "{clusters:?}");
        assert!(began.elapsed() < Duration::from_secs(20));
    }
    // A read of it has no end either, and is no answer once its time is up.
    let began = Instant::now();
    let read = futures_lite::future::block_on(ours.ask(
        0x31,
        Asking::Read {
            endpoint: 1,
            cluster: 0x0201,
        },
        10_000,
    ));
    assert_eq!(read, Answered::Lost);
    assert!(began.elapsed() < Duration::from_secs(20));
    // It is told of nothing the endless one said.
    assert_eq!(next(&ours, Duration::from_secs(5)), None);
    // The device counts what it sends in 16 bits and fails past them, so
    // one still running was cut off long before.
    assert!(endless.running());
}

/// A pairing the runtime can't keep is undone before the device joins.
#[test]
fn a_pairing_that_isnt_kept_is_undone_before_it_completes() {
    let controller = controller(true);
    let device = Device::start("plug", &[]);
    assert!(controller.pair(request(5, device.code())));
    let failed = loop {
        match next(&controller, Duration::from_secs(90)) {
            Some(Happening::Step { step, pairing, .. }) => {
                if step == jadpo_matter::Step::Completing {
                    device.fabrics_until(has_node(5), Duration::from_secs(10));
                    controller.handle().keeps(pairing, false);
                }
            }
            other => break other,
        }
    };
    assert!(
        matches!(
            failed,
            Some(Happening::Failed {
                refusal: Refusal::Interrupted,
                holds: false,
                ..
            })
        ),
        "{failed:?}"
    );
    device.fabrics_until(<[serde_json::Value]>::is_empty, Duration::from_secs(10));
}

/// A call no one waits for any more is never sent.
#[test]
fn a_call_dropped_before_its_turn_is_never_sent() {
    let controller = controller(true);
    let mut plug = Device::start("plug", &[]);
    paired(&controller, &plug, 0x21);
    let toggle = || Asking::Invoke {
        endpoint: 1,
        cluster: 0x0006,
        command: 2,
        fields: Vec::new(),
    };
    let read = || {
        let asking = Asking::Read {
            endpoint: 1,
            cluster: 0x0006,
        };
        match futures_lite::future::block_on(controller.ask(0x21, asking, 10_000)) {
            Answered::Attributes(attributes) => attributes
                .into_iter()
                .find_map(|(id, value)| (id == 0).then_some(value)),
            other => panic!("the read answered {other:?}"),
        }
    };
    assert_eq!(read(), Some(jadpo_matter::Tlv::Bool(false)));
    // The first holds the device for its three seconds; the second's caller
    // gives up while it waits.
    plug.tell("lose 1", "losing");
    let lost = futures_lite::future::block_on(futures_lite::future::zip(
        controller.ask(0x21, toggle(), 3_000),
        futures_lite::future::or(
            async { Some(controller.ask(0x21, toggle(), 20_000).await) },
            async {
                async_io::Timer::after(Duration::from_millis(500)).await;
                None
            },
        ),
    ));
    assert_eq!(lost, (Answered::Lost, None));
    assert_eq!(read(), Some(jadpo_matter::Tlv::Bool(true)), "toggled once");
    // One whose time is up before its turn isn't sent either.
    plug.tell("lose 1", "losing");
    let late = futures_lite::future::block_on(futures_lite::future::zip(
        controller.ask(0x21, toggle(), 3_000),
        controller.ask(0x21, toggle(), 1_000),
    ));
    assert_eq!(late, (Answered::Lost, Answered::Unreachable));
    assert_eq!(read(), Some(jadpo_matter::Tlv::Bool(false)));
}
