//! The value table of area 19, "Matter types": each unit a device sends
//! becomes its Jadpo value and back, and a value the data model doesn't
//! name decodes as `other` (chunk MT4).

use jadpo_std_data::matter::{self, Raw, Typed, Unit, Variant, Written};

/// Decodes `raw`, checks it is `typed`, and encodes it back to `raw`.
fn both_ways(unit: Unit, raw: i128, typed: Typed) {
    assert_eq!(unit.decode(raw), Some(typed), "{unit:?} {raw}");
    assert_eq!(unit.encode(typed), Some(raw), "{unit:?} {typed:?}");
}

#[test]
fn a_thermostats_2150_is_21_5_degrees_celsius() {
    // 21.5 °C is 294.65 K, held at 3 places.
    let typed = Typed::Quantity {
        kind: "Temperature",
        mantissa: 294_650,
        scale: 3,
    };
    both_ways(Unit::CentiCelsius, 2150, typed);
    assert_eq!(
        Unit::CentiCelsius.literal(2150),
        Some(Written::Quantity("21.5degC".to_string()))
    );
}

#[test]
fn a_transition_of_10_is_one_second() {
    both_ways(Unit::Deciseconds, 10, Typed::Duration { millis: 1000 });
}

#[test]
fn a_draw_of_1500000_milliwatts_is_1_5_kilowatts() {
    let typed = Typed::Quantity {
        kind: "Power",
        mantissa: 1_500_000,
        scale: 3,
    };
    both_ways(Unit::Milliwatts, 1_500_000, typed);
}

#[test]
fn a_reading_of_1000_milliwatt_hours_is_3600_joules() {
    let typed = Typed::Quantity {
        kind: "Energy",
        mantissa: 3_600_000,
        scale: 3,
    };
    both_ways(Unit::MilliwattHours, 1000, typed);
}

#[test]
fn a_battery_at_170_half_percent_is_85_percent() {
    let typed = Unit::HalfPercent.decode(170).expect("a percentage");
    let Typed::Percentage { mantissa, scale } = typed else {
        panic!("{typed:?}");
    };
    // 85% is the fraction 0.85.
    assert_eq!(mantissa * 100 / 10i128.pow(scale), 85);
    assert_eq!(mantissa * 100 % 10i128.pow(scale), 0);
    assert_eq!(Unit::HalfPercent.encode(typed), Some(170));
}

#[test]
fn humidity_of_4550_is_45_5_percent() {
    let typed = Unit::CentiPercent.decode(4550).expect("a percentage");
    let Typed::Percentage { mantissa, scale } = typed else {
        panic!("{typed:?}");
    };
    // 45.5% is the fraction 0.455.
    assert_eq!(mantissa * 1000, 455 * 10i128.pow(scale));
    assert_eq!(Unit::CentiPercent.encode(typed), Some(4550));
}

#[test]
fn a_light_level_is_the_lux_its_logarithm_stands_for() {
    let lux = |mantissa| Typed::Quantity {
        kind: "Illuminance",
        mantissa,
        scale: 3,
    };
    // 0 is too dark to measure, 1 is 1 lux, and each 10,000 more is ten
    // times as bright.
    both_ways(Unit::LogLux, 0, lux(0));
    both_ways(Unit::LogLux, 1, lux(1_000));
    both_ways(Unit::LogLux, 10_001, lux(10_000));
    both_ways(Unit::LogLux, 40_001, lux(10_000_000));
    // What a room's sensor sends for 11 lux, to 3 places.
    both_ways(Unit::LogLux, 10_414, lux(10_998));
    // No step is 1.5 millilux from its neighbours.
    assert_eq!(Unit::LogLux.encode(lux(10_999)), None);
    assert_eq!(Unit::LogLux.encode(lux(500)), None);
    assert_eq!(Unit::LogLux.decode(65_536), None);
}

/// Every machine reads a light level the same: none falls so near the
/// middle of two thousandths that the last bit of its power decides.
#[test]
fn no_light_level_is_rounded_by_a_machines_last_bit() {
    for steps in 1..=65_535i32 {
        let level = 10f64.powf(f64::from(steps - 1) / 10_000.0) * 1_000.0;
        let from_middle = (level.fract() - 0.5).abs();
        assert!(
            from_middle > level * 8.0 * f64::EPSILON,
            "{steps}: {level} is {from_middle} from the middle"
        );
    }
}

#[test]
fn a_value_between_steps_doesnt_encode() {
    // 21.505 °C is between two hundredths of a degree.
    let between = Typed::Quantity {
        kind: "Temperature",
        mantissa: 294_655,
        scale: 3,
    };
    assert_eq!(Unit::CentiCelsius.encode(between), None);
}

#[test]
fn an_unnamed_value_decodes_as_other() {
    let thermostat = matter::cluster("Thermostat").expect("the thermostat");
    let mode = thermostat.data_type("SystemMode").expect("its system mode");
    assert_eq!(
        mode.kind.decode_enum(Raw::Int(4)),
        Some(Variant::Named("heat"))
    );
    assert_eq!(
        mode.kind.decode_enum(Raw::Int(200)),
        Some(Variant::Other(200))
    );
    assert_eq!(
        mode.kind.encode_enum(Variant::Other(200)),
        Some(Raw::Int(200))
    );
    assert_eq!(
        mode.kind.encode_enum(Variant::Named("heat")),
        Some(Raw::Int(4))
    );
}

#[test]
fn a_null_with_a_meaning_is_its_variant() {
    let on_off = matter::cluster("OnOff").expect("on/off");
    let start_up = on_off.data_type("StartUpOnOff").expect("its start-up");
    assert_eq!(
        start_up.kind.decode_enum(Raw::Null),
        Some(Variant::Named("previous"))
    );
    assert_eq!(
        start_up.kind.encode_enum(Variant::Named("previous")),
        Some(Raw::Null)
    );
}

#[test]
fn pi_heating_demand_is_kept_from_before_its_deprecation() {
    let thermostat = matter::cluster("Thermostat").expect("the thermostat");
    let demand = thermostat
        .attribute("pi_heating_demand")
        .expect("pi_heating_demand");
    assert!(demand.deprecated);
    assert!(matches!(
        demand.value,
        matter::Value::Unit {
            unit: Unit::Percent,
            ..
        }
    ));
    // The weekly schedule 1.6 removed is gone.
    assert!(thermostat.command("SetWeeklySchedule").is_none());
}

#[test]
fn the_specifications_defaults_are_written_as_jadpo_writes_them() {
    let thermostat = matter::cluster("Thermostat").expect("the thermostat");
    let limit = thermostat
        .attribute("abs_min_heat_setpoint_limit")
        .expect("its limit");
    assert_eq!(
        thermostat.default_of(limit),
        Some(Written::Quantity("7degC".to_string()))
    );
    let level = matter::cluster("LevelControl").expect("level control");
    let transition = level
        .attribute("on_off_transition_time")
        .expect("its transition");
    assert_eq!(
        level.default_of(transition),
        Some(Written::Duration("0ms".to_string()))
    );
}
