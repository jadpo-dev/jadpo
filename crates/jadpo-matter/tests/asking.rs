//! Commands, reads and writes (area 11, "Commands, reads and writes";
//! chunk MT5), against the virtual devices in `examples/virtual_device.rs`:
//! each pairs once, then answers several calls over its operational
//! session.
//!
//! A plug turns on, off and over and reads back, and refuses what it hasn't
//! got with the status for it; a command whose answer is
//! lost answers `Lost` though the device did it, without holding up a call
//! to another device; a metering plug reads its power and energy; a
//! thermostat takes setpoints, modes and presets and refuses a setpoint
//! past its limits with a constraint error; a radiator valve takes its
//! child lock and reads its battery; a device never paired is unreachable.

use std::time::{Duration, Instant};

use futures_lite::future::block_on;
use jadpo_matter::{Answered, Asking, Controller, Tlv};

use crate::controller::{Device, controller, has_node, paired};

const ON_OFF: u32 = 0x0006;
const POWER_SOURCE: u32 = 0x002F;
const POWER: u32 = 0x0090;
const ENERGY: u32 = 0x0091;
const THERMOSTAT: u32 = 0x0201;
const CONTROLS: u32 = 0x0204;
const CONSTRAINT_ERROR: u8 = 0x87;
const UNSUPPORTED_COMMAND: u8 = 0x81;
const UNSUPPORTED_ATTRIBUTE: u8 = 0x86;
const UNSUPPORTED_WRITE: u8 = 0x88;
const UNSUPPORTED_CLUSTER: u8 = 0xC3;

/// Long enough for a call that opens a session; a lost answer takes it all.
const IN_TIME: u64 = 10_000;

fn command(cluster: u32, command: u32, fields: Vec<(u8, Tlv)>) -> Asking {
    Asking::Invoke {
        endpoint: 1,
        cluster,
        command,
        fields,
    }
}

fn write(cluster: u32, attribute: u32, value: Tlv) -> Asking {
    Asking::Write {
        endpoint: 1,
        cluster,
        attribute,
        value,
    }
}

fn read(cluster: u32) -> Asking {
    Asking::Read {
        endpoint: 1,
        cluster,
    }
}

fn ask(controller: &Controller, node_id: i64, asking: Asking) -> Answered {
    block_on(controller.ask(node_id, asking, IN_TIME))
}

/// The attribute `id` a read of `cluster` answered with.
fn attribute(controller: &Controller, node_id: i64, cluster: u32, id: u32) -> Tlv {
    match ask(controller, node_id, read(cluster)) {
        Answered::Attributes(attributes) => attributes
            .into_iter()
            .find(|(at, _)| *at == id)
            .map(|(_, value)| value)
            .unwrap_or_else(|| panic!("attribute {id:#06x} of cluster {cluster:#06x}")),
        other => panic!("a read of cluster {cluster:#06x} answered {other:?}"),
    }
}

/// `device`, paired as node `node_id`, holding the fabric.
fn joined(controller: &Controller, device: &Device, node_id: u64) {
    paired(controller, device, node_id);
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
}

#[test]
fn plugs_answer_commands_and_reads_and_a_lost_answer_is_lost_without_holding_up_another() {
    let controller = controller(true);
    let mut plug = Device::start("plug", &[]);
    let metering = Device::start("metering_plug", &[]);
    joined(&controller, &plug, 0x31);
    joined(&controller, &metering, 0x32);

    // On, off and toggle, each read back.
    assert_eq!(
        ask(&controller, 0x31, command(ON_OFF, 1, vec![])),
        Answered::Done
    );
    assert_eq!(attribute(&controller, 0x31, ON_OFF, 0), Tlv::Bool(true));
    assert_eq!(
        ask(&controller, 0x31, command(ON_OFF, 0, vec![])),
        Answered::Done
    );
    assert_eq!(attribute(&controller, 0x31, ON_OFF, 0), Tlv::Bool(false));
    // Calls to one device go in the order asked.
    let (toggled, after) = block_on(futures_lite::future::zip(
        controller.ask(0x31, command(ON_OFF, 2, vec![]), IN_TIME),
        controller.ask(0x31, read(ON_OFF), IN_TIME),
    ));
    assert_eq!(toggled, Answered::Done);
    match after {
        Answered::Attributes(attributes) => {
            assert!(attributes.contains(&(0, Tlv::Bool(true))), "{attributes:?}")
        }
        other => panic!("the read answered {other:?}"),
    }
    // What it hasn't got.
    assert_eq!(
        ask(&controller, 0x31, read(THERMOSTAT)),
        Answered::Status(UNSUPPORTED_CLUSTER)
    );
    assert_eq!(
        ask(&controller, 0x31, command(THERMOSTAT, 0, vec![])),
        Answered::Status(UNSUPPORTED_CLUSTER)
    );
    assert_eq!(
        ask(&controller, 0x31, write(ON_OFF, 0x7777, Tlv::Bool(true))),
        Answered::Status(UNSUPPORTED_ATTRIBUTE)
    );
    assert_eq!(
        ask(&controller, 0x31, write(ON_OFF, 0, Tlv::Bool(true))),
        Answered::Status(UNSUPPORTED_WRITE)
    );
    // A command the cluster lacks.
    assert_eq!(
        ask(&controller, 0x31, command(ON_OFF, 0x7F, vec![])),
        Answered::Status(UNSUPPORTED_COMMAND)
    );

    // The metering plug measures the load it switches.
    assert_eq!(
        ask(&controller, 0x32, command(ON_OFF, 1, vec![])),
        Answered::Done
    );
    assert_eq!(
        attribute(&controller, 0x32, POWER, 8),
        Tlv::Signed(1_000_000),
        "active_power, mW"
    );
    let imported = attribute(&controller, 0x32, ENERGY, 1);
    assert!(
        matches!(imported.field(0), Some(Tlv::Signed(energy)) if *energy >= 0),
        "cumulative_energy_imported's energy, mWh: {imported:?}"
    );

    // The plug's next answer is lost: the toggle is `Lost`, though it was
    // done, and a call to the metering plug meanwhile isn't held up.
    assert_eq!(plug.tell("lose 1", "losing")["losing"], 1);
    let started = Instant::now();
    let (lost, other) = block_on(futures_lite::future::zip(
        controller.ask(0x31, command(ON_OFF, 2, vec![]), 3_000),
        async {
            let answered = controller.ask(0x32, read(ON_OFF), 3_000).await;
            (answered, started.elapsed())
        },
    ));
    assert_eq!(lost, Answered::Lost);
    assert!(started.elapsed() >= Duration::from_millis(2_900));
    assert!(matches!(other.0, Answered::Attributes(_)), "{:?}", other.0);
    assert!(other.1 < Duration::from_secs(2), "waited {:?}", other.1);
    assert_eq!(attribute(&controller, 0x31, ON_OFF, 0), Tlv::Bool(false));
    // And it answers again.
    assert_eq!(
        ask(&controller, 0x31, command(ON_OFF, 2, vec![])),
        Answered::Done
    );
    assert_eq!(attribute(&controller, 0x31, ON_OFF, 0), Tlv::Bool(true));
}

#[test]
fn a_thermostat_takes_setpoints_modes_and_presets() {
    let controller = controller(true);
    let thermostat = Device::start("thermostat", &[]);
    joined(&controller, &thermostat, 0x33);

    // occupied_heating_setpoint, in hundredths of a degree.
    assert_eq!(
        ask(
            &controller,
            0x33,
            write(THERMOSTAT, 0x12, Tlv::Signed(2_250))
        ),
        Answered::Done
    );
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x12),
        Tlv::Signed(2_250)
    );
    // Past its limit (30 °C).
    assert_eq!(
        ask(
            &controller,
            0x33,
            write(THERMOSTAT, 0x12, Tlv::Signed(5_000))
        ),
        Answered::Status(CONSTRAINT_ERROR)
    );
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x12),
        Tlv::Signed(2_250)
    );
    // system_mode heat.
    assert_eq!(
        ask(&controller, 0x33, write(THERMOSTAT, 0x1C, Tlv::Unsigned(4))),
        Answered::Done
    );
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x1C),
        Tlv::Unsigned(4)
    );

    // Its presets, none active at first.
    assert_eq!(attribute(&controller, 0x33, THERMOSTAT, 0x4E), Tlv::Null);
    match attribute(&controller, 0x33, THERMOSTAT, 0x50) {
        Tlv::List(presets) => {
            let handles: Vec<_> = presets
                .iter()
                .filter_map(|preset| preset.field(0))
                .collect();
            assert_eq!(
                handles,
                [&Tlv::Bytes(b"home".to_vec()), &Tlv::Bytes(b"away".to_vec())]
            );
        }
        other => panic!("presets {other:?}"),
    }
    // SetActivePresetRequest, its preset_handle field 0.
    let set_preset =
        |handle: &[u8]| command(THERMOSTAT, 0x06, vec![(0, Tlv::Bytes(handle.to_vec()))]);
    assert_eq!(ask(&controller, 0x33, set_preset(b"away")), Answered::Done);
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x4E),
        Tlv::Bytes(b"away".to_vec())
    );
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x12),
        Tlv::Signed(1_600)
    );
    assert_eq!(
        ask(&controller, 0x33, set_preset(b"gone")),
        Answered::Status(CONSTRAINT_ERROR)
    );
    assert_eq!(
        attribute(&controller, 0x33, THERMOSTAT, 0x4E),
        Tlv::Bytes(b"away".to_vec())
    );
}

#[test]
fn a_radiator_valve_takes_its_child_lock_and_reads_its_battery() {
    let controller = controller(true);
    let valve = Device::start("radiator_valve", &[]);
    joined(&controller, &valve, 0x34);

    assert_eq!(attribute(&controller, 0x34, CONTROLS, 1), Tlv::Unsigned(0));
    assert_eq!(
        ask(&controller, 0x34, write(CONTROLS, 1, Tlv::Unsigned(1))),
        Answered::Done
    );
    assert_eq!(attribute(&controller, 0x34, CONTROLS, 1), Tlv::Unsigned(1));
    // bat_percent_remaining, in half percents.
    assert_eq!(
        attribute(&controller, 0x34, POWER_SOURCE, 0x0C),
        Tlv::Unsigned(160)
    );
    // Heating alone: no cooling setpoint to write.
    assert!(matches!(
        ask(
            &controller,
            0x34,
            write(THERMOSTAT, 0x11, Tlv::Signed(2_600))
        ),
        Answered::Status(_)
    ));
}

#[test]
fn a_device_never_paired_is_unreachable() {
    let controller = controller(true);
    let started = Instant::now();
    assert_eq!(
        block_on(controller.ask(0x7777, command(ON_OFF, 1, vec![]), 2_000)),
        Answered::Unreachable
    );
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        block_on(controller.ask(-1, read(ON_OFF), 2_000)),
        Answered::Unreachable
    );
}
