//! The generator of Matter's types (area 19, "Matter types"; chunk MT4),
//! and the check that what is committed is what it writes.
//!
//! It reads the Matter 1.6 data model the pinned rs-matter 0.5.1 generates
//! its clusters from: `matter/clusters-1.6.0.0.matter`, the clusters Jadpo
//! knows copied whole from rs-matter-codegen 0.5.1's
//! `controller-clusters-V1.6.0.0.matter`, which ZAP writes from
//! connectedhomeip's data model. The IDL says each value's type, whether it
//! may be null or missing and whether it is written; what it leaves out
//! the specification says, and [`SPEC`] holds it: each whole number's
//! unit, the defaults, the items Matter 1.6 removed or deprecated that the
//! IDL still carries, and the items Jadpo doesn't reach.
//!
//! It writes `src/matter/model.rs`, the tables the compiler and runtime
//! read, and one Jadpo file per cluster in `src/matter/jadpo/`, plus the
//! controller's own types, which the compiler holds as the built-in
//! `Matter` package. `JADPO_BLESS=1 cargo test -p jadpo-std-data --test
//! integration matter_model::` writes them; without it the test fails when either
//! differs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

/// What the specification says that the IDL doesn't (Matter Application
/// Cluster Specification 1.6), each line naming a cluster and an item by
/// the IDL's own name, so a line that names nothing fails the generator.
mod spec {
    use jadpo_std_data::matter::Unit;

    /// Each whole number's unit, by `cluster`, `item` (an attribute, or a
    /// `Struct.field` or `Command.field`).
    pub const UNITS: &[(&str, &str, Unit)] = &[
        ("OnOff", "onTime", Unit::Deciseconds),
        ("OnOff", "offWaitTime", Unit::Deciseconds),
        ("OnOff", "OnWithTimedOff.onTime", Unit::Deciseconds),
        ("OnOff", "OnWithTimedOff.offWaitTime", Unit::Deciseconds),
        ("LevelControl", "remainingTime", Unit::Deciseconds),
        ("LevelControl", "onOffTransitionTime", Unit::Deciseconds),
        ("LevelControl", "onTransitionTime", Unit::Deciseconds),
        ("LevelControl", "offTransitionTime", Unit::Deciseconds),
        (
            "LevelControl",
            "MoveToLevel.transitionTime",
            Unit::Deciseconds,
        ),
        (
            "LevelControl",
            "MoveToLevelWithOnOff.transitionTime",
            Unit::Deciseconds,
        ),
        ("LevelControl", "Step.transitionTime", Unit::Deciseconds),
        (
            "LevelControl",
            "StepWithOnOff.transitionTime",
            Unit::Deciseconds,
        ),
        ("PowerSource", "wiredAssessedInputVoltage", Unit::Millivolts),
        ("PowerSource", "wiredAssessedInputFrequency", Unit::Hertz),
        ("PowerSource", "wiredAssessedCurrent", Unit::Milliamperes),
        ("PowerSource", "wiredNominalVoltage", Unit::Millivolts),
        ("PowerSource", "wiredMaximumCurrent", Unit::Milliamperes),
        ("PowerSource", "batVoltage", Unit::Millivolts),
        ("PowerSource", "batPercentRemaining", Unit::HalfPercent),
        ("PowerSource", "batTimeRemaining", Unit::Seconds),
        ("PowerSource", "batTimeToFullCharge", Unit::Seconds),
        ("PowerSource", "batChargingCurrent", Unit::Milliamperes),
        ("ElectricalPowerMeasurement", "frequency", Unit::Millihertz),
        ("Thermostat", "PICoolingDemand", Unit::Percent),
        ("Thermostat", "PIHeatingDemand", Unit::Percent),
        (
            "Thermostat",
            "localTemperatureCalibration",
            Unit::DeciKelvin,
        ),
        ("Thermostat", "minSetpointDeadBand", Unit::DeciKelvin),
        (
            "Thermostat",
            "temperatureSetpointHoldDuration",
            Unit::Minutes,
        ),
        ("Thermostat", "setpointChangeAmount", Unit::CentiKelvin),
        ("Thermostat", "occupiedSetback", Unit::DeciKelvin),
        ("Thermostat", "occupiedSetbackMin", Unit::DeciKelvin),
        ("Thermostat", "occupiedSetbackMax", Unit::DeciKelvin),
        ("Thermostat", "unoccupiedSetback", Unit::DeciKelvin),
        ("Thermostat", "unoccupiedSetbackMin", Unit::DeciKelvin),
        ("Thermostat", "unoccupiedSetbackMax", Unit::DeciKelvin),
        ("Thermostat", "emergencyHeatDelta", Unit::DeciKelvin),
        ("Thermostat", "SetpointRaiseLower.amount", Unit::DeciKelvin),
        (
            "Thermostat",
            "ScheduleTransitionStruct.transitionTime",
            Unit::Minutes,
        ),
        ("TemperatureMeasurement", "tolerance", Unit::CentiKelvin),
        (
            "RelativeHumidityMeasurement",
            "measuredValue",
            Unit::CentiPercent,
        ),
        (
            "RelativeHumidityMeasurement",
            "minMeasuredValue",
            Unit::CentiPercent,
        ),
        (
            "RelativeHumidityMeasurement",
            "maxMeasuredValue",
            Unit::CentiPercent,
        ),
        (
            "RelativeHumidityMeasurement",
            "tolerance",
            Unit::CentiPercent,
        ),
        ("IlluminanceMeasurement", "measuredValue", Unit::LogLux),
        ("IlluminanceMeasurement", "minMeasuredValue", Unit::LogLux),
        ("IlluminanceMeasurement", "maxMeasuredValue", Unit::LogLux),
        ("OccupancySensing", "holdTime", Unit::Seconds),
        (
            "OccupancySensing",
            "HoldTimeLimitsStruct.holdTimeMin",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "HoldTimeLimitsStruct.holdTimeMax",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "HoldTimeLimitsStruct.holdTimeDefault",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "PIROccupiedToUnoccupiedDelay",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "PIRUnoccupiedToOccupiedDelay",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "ultrasonicOccupiedToUnoccupiedDelay",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "ultrasonicUnoccupiedToOccupiedDelay",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "physicalContactOccupiedToUnoccupiedDelay",
            Unit::Seconds,
        ),
        (
            "OccupancySensing",
            "physicalContactUnoccupiedToOccupiedDelay",
            Unit::Seconds,
        ),
    ];

    /// Items the IDL carries that Matter 1.6 removed, and items Jadpo
    /// doesn't reach (area 19, "The clusters"): the provisional ones, the
    /// atomic writes and the thermostat suggestions. A data type only they
    /// use goes with them.
    pub const LEFT_OUT: &[(&str, &str)] = &[
        // Removed by Matter 1.6 with the ScheduleConfiguration feature.
        ("Thermostat", "startOfWeek"),
        ("Thermostat", "numberOfWeeklyTransitions"),
        ("Thermostat", "numberOfDailyTransitions"),
        ("Thermostat", "SetWeeklySchedule"),
        ("Thermostat", "GetWeeklySchedule"),
        ("Thermostat", "ClearWeeklySchedule"),
        ("Thermostat", "ScheduleConfiguration"),
        ("Thermostat", "StartOfWeekEnum"),
        ("Thermostat", "ScheduleModeBitmap"),
        ("Thermostat", "WeeklyScheduleTransitionStruct"),
        // Not reached: a person edits presets and schedules in the
        // device's own app, and the suggestions are partly provisional.
        ("Thermostat", "AtomicRequest"),
        ("Thermostat", "AddThermostatSuggestion"),
        ("Thermostat", "RemoveThermostatSuggestion"),
        ("Thermostat", "ThermostatSuggestionStruct"),
        ("Thermostat", "ThermostatSuggestionNotFollowingReasonBitmap"),
        // Provisional in Matter 1.6: the Frequency feature and its items.
        ("LevelControl", "Frequency"),
        ("LevelControl", "currentFrequency"),
        ("LevelControl", "minFrequency"),
        ("LevelControl", "maxFrequency"),
        ("LevelControl", "MoveToClosestFrequency"),
        ("PowerTopology", "CircuitNodeStruct"),
        // Provisional: a guess at when a room will be occupied.
        ("OccupancySensing", "Prediction"),
        ("OccupancySensing", "PredictedOccupancyStruct"),
    ];

    /// Data types whose names without their kinds are the same: the name
    /// the second takes.
    pub const TYPE_NAMES: &[(&str, &str, &str)] = &[(
        "OccupancySensing",
        "OccupancySensorTypeBitmap",
        "OccupancySensorTypes",
    )];

    /// Items Matter 1.6 deprecates: still read from devices built to the
    /// versions before, and marked so.
    pub const DEPRECATED: &[(&str, &str)] = &[
        ("Thermostat", "PICoolingDemand"),
        ("Thermostat", "PIHeatingDemand"),
        ("Thermostat", "HVACSystemTypeConfiguration"),
        ("Thermostat", "thermostatProgrammingOperationMode"),
        ("Thermostat", "occupiedSetback"),
        ("Thermostat", "occupiedSetbackMin"),
        ("Thermostat", "occupiedSetbackMax"),
        ("Thermostat", "unoccupiedSetback"),
        ("Thermostat", "unoccupiedSetbackMin"),
        ("Thermostat", "unoccupiedSetbackMax"),
        ("Thermostat", "Setback"),
    ];

    /// Each attribute's default, by its id, as the device sends it: `null`
    /// or a whole number (a bool's is 0 or 1).
    pub const DEFAULTS: &[(&str, u32, &str)] = &[
        ("LevelControl", 2, "1"),
        ("LevelControl", 3, "254"),
        ("LevelControl", 16, "0"),
        ("LevelControl", 18, "null"),
        ("LevelControl", 19, "null"),
        ("ElectricalPowerMeasurement", 4, "null"),
        ("ElectricalPowerMeasurement", 5, "null"),
        ("ElectricalPowerMeasurement", 6, "null"),
        ("ElectricalPowerMeasurement", 7, "null"),
        ("ElectricalPowerMeasurement", 9, "null"),
        ("ElectricalPowerMeasurement", 10, "null"),
        ("ElectricalPowerMeasurement", 11, "null"),
        ("ElectricalPowerMeasurement", 12, "null"),
        ("ElectricalPowerMeasurement", 13, "null"),
        ("ElectricalPowerMeasurement", 14, "null"),
        ("ElectricalPowerMeasurement", 17, "null"),
        ("ElectricalPowerMeasurement", 18, "null"),
        ("ElectricalEnergyMeasurement", 5, "null"),
        ("Thermostat", 1, "null"),
        ("Thermostat", 3, "700"),
        ("Thermostat", 4, "3000"),
        ("Thermostat", 5, "1600"),
        ("Thermostat", 6, "3200"),
        ("Thermostat", 16, "0"),
        ("Thermostat", 17, "2600"),
        ("Thermostat", 18, "2000"),
        ("Thermostat", 19, "2600"),
        ("Thermostat", 20, "2000"),
        ("Thermostat", 25, "20"),
        ("Thermostat", 26, "0"),
        ("Thermostat", 30, "0"),
        ("Thermostat", 35, "0"),
        ("Thermostat", 36, "null"),
        ("Thermostat", 48, "0"),
        ("Thermostat", 49, "null"),
        ("Thermostat", 58, "255"),
        ("Thermostat", 64, "0"),
        ("Thermostat", 65, "0"),
        ("Thermostat", 66, "0"),
        ("Thermostat", 67, "0"),
        ("Thermostat", 68, "0"),
        ("Thermostat", 69, "0"),
        ("Thermostat", 70, "null"),
        ("Thermostat", 71, "0"),
        ("Thermostat", 82, "null"),
        ("TemperatureMeasurement", 3, "0"),
        ("OccupancySensing", 16, "0"),
        ("OccupancySensing", 17, "0"),
        ("OccupancySensing", 18, "1"),
        ("OccupancySensing", 32, "0"),
        ("OccupancySensing", 33, "0"),
        ("OccupancySensing", 34, "1"),
        ("OccupancySensing", 48, "0"),
        ("OccupancySensing", 49, "0"),
        ("OccupancySensing", 50, "1"),
    ];

    /// The values that are types of their own (area 19, "What each value
    /// becomes"), by cluster and item: their name, and the bounds of a
    /// whole number.
    pub const NAMED: &[(&str, &str, &str)] = &[
        ("LevelControl", "currentLevel", "Level"),
        ("LevelControl", "minLevel", "Level"),
        ("LevelControl", "maxLevel", "Level"),
        ("LevelControl", "onLevel", "Level"),
        ("LevelControl", "startUpCurrentLevel", "Level"),
        ("LevelControl", "MoveToLevel.level", "Level"),
        ("LevelControl", "MoveToLevelWithOnOff.level", "Level"),
        ("Thermostat", "activePresetHandle", "PresetHandle"),
        ("Thermostat", "activeScheduleHandle", "ScheduleHandle"),
        (
            "Thermostat",
            "ScheduleTransitionStruct.presetHandle",
            "PresetHandle",
        ),
        (
            "Thermostat",
            "ScheduleStruct.scheduleHandle",
            "ScheduleHandle",
        ),
        ("Thermostat", "ScheduleStruct.presetHandle", "PresetHandle"),
        ("Thermostat", "PresetStruct.presetHandle", "PresetHandle"),
        (
            "Thermostat",
            "SetActiveScheduleRequest.scheduleHandle",
            "ScheduleHandle",
        ),
        (
            "Thermostat",
            "SetActivePresetRequest.presetHandle",
            "PresetHandle",
        ),
    ];

    /// The bounds the specification gives a named whole number.
    pub const NAMED_BOUNDS: &[(&str, &str, i128, i128, &str)] = &[(
        "LevelControl",
        "Level",
        0,
        254,
        "A level from 0 to 254, as `LevelControl` gives one: how bright a light is or how far a device is on.",
    )];

    /// What a named handle is.
    pub const NAMED_SUMMARIES: &[(&str, &str, &str)] = &[
        (
            "Thermostat",
            "PresetHandle",
            "The id a thermostat gives one of its presets, at most 16 bytes.",
        ),
        (
            "Thermostat",
            "ScheduleHandle",
            "The id a thermostat gives one of its schedules, at most 16 bytes.",
        ),
    ];

    /// The enums a null has a meaning for, and the variant it is.
    pub const NULL_MEANS: &[(&str, &str, &str, &str)] = &[(
        "OnOff",
        "StartUpOnOffEnum",
        "previous",
        "The state the device had before it lost power.",
    )];

    /// Attributes, fields and features whose IDL name is a typo of the
    /// specification's, says the kind of value it holds, or is `other`,
    /// which a value Jadpo doesn't know takes.
    pub const RENAMES: &[(&str, &str, &str)] = &[
        ("Thermostat", "ACCapacityformat", "ac_capacity_format"),
        (
            "OccupancySensing",
            "occupancySensorTypeBitmap",
            "occupancy_sensor_types",
        ),
        ("OccupancySensing", "Other", "other_sensing"),
    ];

    /// The commands that change a value by a step, so act again each time
    /// they arrive (area 11, "Commands that are safe to send again").
    pub const STEPPING: &[(&str, &str)] = &[
        ("OnOff", "Toggle"),
        ("LevelControl", "Step"),
        ("LevelControl", "StepWithOnOff"),
        ("Thermostat", "SetpointRaiseLower"),
    ];

    /// The prefix a value whose name starts with a digit takes.
    pub const DIGIT_PREFIXES: &[(&str, &str, &str)] =
        &[("PowerSource", "BatCommonDesignationEnum", "size_")];

    /// The device types of area 19's "The devices": name, device type id,
    /// revision, its clusters (and whether it must have each) and the
    /// features it must have (Matter Device Library Specification 1.6).
    pub type Device = (
        &'static str,
        u32,
        u32,
        &'static [(&'static str, bool)],
        &'static [&'static str],
    );
    pub const DEVICES: &[Device] = &[
        (
            "on_off_light",
            0x0100,
            3,
            &[("OnOff", true), ("LevelControl", false)],
            &["OnOff.lighting"],
        ),
        (
            "dimmable_light",
            0x0101,
            3,
            &[("OnOff", true), ("LevelControl", true)],
            &[
                "OnOff.lighting",
                "LevelControl.on_off",
                "LevelControl.lighting",
            ],
        ),
        (
            "on_off_plug_in_unit",
            0x010A,
            4,
            &[("OnOff", true), ("LevelControl", false)],
            &["OnOff.lighting"],
        ),
        (
            "dimmable_plug_in_unit",
            0x010B,
            5,
            &[("OnOff", true), ("LevelControl", true)],
            &[
                "OnOff.lighting",
                "LevelControl.on_off",
                "LevelControl.lighting",
            ],
        ),
        (
            "electrical_sensor",
            0x0510,
            1,
            &[
                ("ElectricalPowerMeasurement", false),
                ("ElectricalEnergyMeasurement", false),
                ("PowerTopology", true),
            ],
            &[],
        ),
        (
            "thermostat",
            0x0301,
            6,
            &[
                ("Thermostat", true),
                ("ThermostatUserInterfaceConfiguration", false),
            ],
            &[],
        ),
        (
            "temperature_sensor",
            0x0302,
            3,
            &[
                ("TemperatureMeasurement", true),
                ("ThermostatUserInterfaceConfiguration", false),
            ],
            &[],
        ),
        (
            "humidity_sensor",
            0x0307,
            3,
            &[("RelativeHumidityMeasurement", true)],
            &[],
        ),
        (
            "light_sensor",
            0x0106,
            4,
            &[("IlluminanceMeasurement", true)],
            &[],
        ),
        (
            "occupancy_sensor",
            0x0107,
            4,
            &[
                ("OccupancySensing", true),
                ("BooleanStateConfiguration", false),
            ],
            &[],
        ),
        ("power_source", 0x0011, 1, &[("PowerSource", true)], &[]),
    ];
}

/// Interaction Model status codes, the `Matter.Status` a device refuses
/// with.
const STATUSES: &[(u32, &str)] = jadpo_std_data::matter::STATUSES;

// ---------------------------------------------------------------------
// The IDL, as read.

#[derive(Debug, Default, Clone)]
struct IdlCluster {
    name: String,
    id: u32,
    doc: String,
    revision: u32,
    enums: Vec<IdlEnum>,
    bitmaps: Vec<IdlEnum>,
    structs: Vec<IdlStruct>,
    attributes: Vec<IdlField>,
    commands: Vec<IdlCommand>,
}

#[derive(Debug, Clone)]
struct IdlEnum {
    name: String,
    items: Vec<(String, u64)>,
}

#[derive(Debug, Clone)]
struct IdlStruct {
    name: String,
    /// `request`, `response` or a plain struct.
    role: String,
    fields: Vec<IdlField>,
}

#[derive(Debug, Clone)]
struct IdlField {
    name: String,
    ty: String,
    /// A `char_string<64>`'s 64.
    max: Option<u32>,
    list: bool,
    optional: bool,
    nullable: bool,
    provisional: bool,
    writable: bool,
    id: u32,
}

#[derive(Debug, Clone)]
struct IdlCommand {
    name: String,
    request: Option<String>,
    id: u32,
    doc: String,
}

fn read_idl(text: &str) -> Vec<IdlCluster> {
    let mut clusters = Vec::new();
    let mut cluster: Option<IdlCluster> = None;
    let mut doc = String::new();
    let mut block: Option<(String, String, String)> = None; // kind, name, role
    let mut items: Vec<(String, u64)> = Vec::new();
    let mut fields: Vec<IdlField> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(rest) = line.strip_prefix("/**") {
            doc = rest.trim_end_matches("*/").trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("cluster ") {
            let (name, id) = rest
                .trim_end_matches(" {")
                .split_once(" = ")
                .expect("cluster line");
            cluster = Some(IdlCluster {
                name: name.to_string(),
                id: id.parse().expect("cluster id"),
                doc: std::mem::take(&mut doc),
                ..IdlCluster::default()
            });
            continue;
        }
        let Some(current) = cluster.as_mut() else {
            continue;
        };
        if let Some((kind, name, role)) = block.clone() {
            if line == "}" {
                match kind.as_str() {
                    "enum" => current.enums.push(IdlEnum {
                        name,
                        items: std::mem::take(&mut items),
                    }),
                    "bitmap" => current.bitmaps.push(IdlEnum {
                        name,
                        items: std::mem::take(&mut items),
                    }),
                    "struct" => current.structs.push(IdlStruct {
                        name,
                        role,
                        fields: std::mem::take(&mut fields),
                    }),
                    _ => fields.clear(),
                }
                block = None;
                continue;
            }
            if kind == "enum" || kind == "bitmap" {
                // `kOK = 0 [spec_name = "OK"];`: the specification's own
                // name, where ZAP gives one.
                let line = line.trim_end_matches(';');
                let (line, spec_name) = match line.split_once(" [spec_name = \"") {
                    Some((line, name)) => (line, Some(name.trim_end_matches("\"]"))),
                    None => (line, None),
                };
                let (name, value) = line.split_once(" = ").expect("item");
                let value = match value.strip_prefix("0x") {
                    Some(hex) => u64::from_str_radix(hex, 16).expect("hex"),
                    None => value.parse().expect("value"),
                };
                let name = spec_name.unwrap_or_else(|| name.trim_start_matches('k'));
                items.push((name.to_string(), value));
            } else {
                fields.push(field(line, false));
            }
            continue;
        }
        if line == "}" {
            clusters.push(cluster.take().expect("cluster"));
            continue;
        }
        if let Some(revision) = line.strip_prefix("revision ") {
            current.revision = revision.trim_end_matches(';').parse().expect("revision");
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let opens = line.ends_with('{');
        if opens {
            let at = |word: &str| words.iter().position(|w| *w == word);
            if let Some(i) = at("enum").or(at("bitmap")) {
                block = Some((
                    words[i].to_string(),
                    words[i + 1].to_string(),
                    String::new(),
                ));
            } else if let Some(i) = at("struct") {
                let role = if i > 0 { words[i - 1] } else { "" };
                let role = if role == "request" || role == "response" {
                    role
                } else {
                    ""
                };
                block = Some(("struct".into(), words[i + 1].to_string(), role.to_string()));
            } else if at("event").is_some() {
                block = Some(("event".into(), String::new(), String::new()));
            } else {
                panic!("an IDL block the generator doesn't read: {line}");
            }
            doc.clear();
            continue;
        }
        if words.contains(&"attribute") {
            let writable = !words.contains(&"readonly");
            let mut attribute = field(line, true);
            attribute.writable = writable;
            current.attributes.push(attribute);
        } else if words.contains(&"command") {
            let body = line.split_once("command ").expect("command").1;
            let body = match body.strip_prefix("access(") {
                Some(rest) => rest.split_once(") ").expect("access").1,
                None => body,
            };
            let (name, rest) = body.split_once('(').expect("command (");
            let (request, rest) = rest.split_once(')').expect("command )");
            let id = rest
                .rsplit_once(" = ")
                .expect("command id")
                .1
                .trim_end_matches(';');
            current.commands.push(IdlCommand {
                name: name.to_string(),
                request: (!request.is_empty()).then(|| request.to_string()),
                id: id.parse().expect("command id"),
                doc: std::mem::take(&mut doc),
            });
        }
        doc.clear();
    }
    clusters
}

/// One attribute's or field's line.
fn field(line: &str, attribute: bool) -> IdlField {
    let line = line.trim_end_matches(';');
    let (head, id) = line.rsplit_once(" = ").expect("field id");
    let mut words: Vec<&str> = Vec::new();
    let mut skipping = false;
    for word in head.split_whitespace() {
        if word.starts_with("access(") {
            skipping = !word.ends_with(')');
            continue;
        }
        if skipping {
            skipping = !word.ends_with(')');
            continue;
        }
        words.push(word);
    }
    let flag = |words: &mut Vec<&str>, flag: &str| {
        let had = words.contains(&flag);
        words.retain(|word| *word != flag);
        had
    };
    let provisional = flag(&mut words, "provisional");
    flag(&mut words, "readonly");
    flag(&mut words, "attribute");
    flag(&mut words, "fabric_sensitive");
    let optional = flag(&mut words, "optional");
    let nullable = flag(&mut words, "nullable");
    let [ty, name] = words.as_slice() else {
        panic!("a field the generator doesn't read: {line} ({attribute})");
    };
    let (name, list) = match name.strip_suffix("[]") {
        Some(name) => (name, true),
        None => (*name, false),
    };
    let (ty, max) = match ty.split_once('<') {
        Some((ty, max)) => (ty, Some(max.trim_end_matches('>').parse().expect("length"))),
        None => (*ty, None),
    };
    IdlField {
        name: name.to_string(),
        ty: ty.to_string(),
        max,
        list,
        optional,
        nullable,
        provisional,
        writable: false,
        id: id.parse().expect("id"),
    }
}

// ---------------------------------------------------------------------
// Names.

/// A Pascal or camel case name, or a ZAP value's, in snake case:
/// `HVACSystemTypeConfiguration` is `hvac_system_type_configuration`.
fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let before = i.checked_sub(1).and_then(|j| chars.get(j));
            let after = chars.get(i + 1);
            let boundary = match before {
                Some(b) if b.is_ascii_lowercase() || b.is_ascii_digit() => true,
                Some(b) if b.is_ascii_uppercase() => after.is_some_and(|a| a.is_ascii_lowercase()),
                _ => false,
            };
            if boundary && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(*c);
        }
    }
    out
}

/// Jadpo's keywords, which take a trailing `_` as a variant or field.
/// The words that can't name a field or a variant: a reserved word may
/// name either, but these three are values (area 2, "Names from reserved
/// words").
const VALUES: &[&str] = &["true", "false", "none"];

fn word(name: String) -> String {
    assert!(
        !VALUES.contains(&name.as_str()),
        "`{name}` can't name a field or a variant: give it a name in spec::RENAMES"
    );
    name
}

/// `ac_capacity_format` as a type's name, `AcCapacityFormat`, which reads
/// back to the same file name (area 1, "Files and names").
fn camel(snake: &str) -> String {
    snake
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

/// A data type's Jadpo name: the specification's without its kind.
fn type_name(name: &str) -> String {
    let mut stem = name;
    for suffix in ["Enum", "Bitmap", "Struct"] {
        if let Some(cut) = name.strip_suffix(suffix)
            && !cut.is_empty()
        {
            stem = cut;
            break;
        }
    }
    camel(&snake(stem))
}

/// A command's request struct's name, without the IDL's `Request`.
fn request_of(command: &str) -> String {
    format!("{command}Request")
}

// ---------------------------------------------------------------------
// The model, as generated.

#[derive(Debug, Clone, PartialEq)]
enum Ty {
    Bool,
    Int(i128, i128),
    Unit(jadpo_std_data::matter::Unit, i128, i128),
    Text(u32),
    Bytes(u32),
    Named(String, Box<Ty>),
    Data(String),
    Bits(String),
    EndpointNumber,
    List(Box<Ty>),
}

#[derive(Debug, Clone)]
struct Item {
    name: String,
    id: u32,
    ty: Ty,
    nullable: bool,
    optional: bool,
    writable: bool,
    deprecated: bool,
    default: Option<String>,
}

#[derive(Debug, Clone)]
enum Data {
    Enum {
        values: Vec<(u64, String)>,
        null: Option<(String, String)>,
    },
    Bitmap(Vec<(u64, String)>),
    Struct(Vec<Item>),
}

#[derive(Debug, Clone)]
struct Model {
    name: String,
    id: u32,
    doc: String,
    revision: u32,
    features: Vec<(u32, String, bool)>,
    attributes: Vec<Item>,
    commands: Vec<(u32, String, Vec<Item>, bool, String)>,
    types: Vec<(String, Data)>,
    /// The named values it declares: name, what they hold, summary.
    named: Vec<(String, Ty, String)>,
}

/// Each `spec` line used, so a line that names nothing fails.
#[derive(Default)]
struct Used(std::cell::RefCell<BTreeSet<String>>);

impl Used {
    fn mark(&self, key: String) {
        self.0.borrow_mut().insert(key);
    }
}

fn integer(ty: &str) -> Option<(i128, i128)> {
    let bits = |n: u32| -> (i128, i128) { (0, (1i128 << n) - 1) };
    let signed = |n: u32| -> (i128, i128) { (-(1i128 << (n - 1)), (1i128 << (n - 1)) - 1) };
    Some(match ty {
        "int8u" | "enum8" | "fabric_idx" => bits(8),
        "int16u" | "enum16" => bits(16),
        "int24u" => bits(24),
        "int32u" => bits(32),
        "int64u" => bits(64),
        "int8s" => signed(8),
        "int16s" => signed(16),
        "int32s" => signed(32),
        "int64s" => signed(64),
        _ => return None,
    })
}

fn build(cluster: &IdlCluster, used: &Used) -> Model {
    let c = cluster.name.as_str();
    let left_out = |name: &str| {
        let out = spec::LEFT_OUT.contains(&(c, name));
        if out {
            used.mark(format!("left_out {c} {name}"));
        }
        out
    };
    let deprecated = |name: &str| {
        let is = spec::DEPRECATED.contains(&(c, name));
        if is {
            used.mark(format!("deprecated {c} {name}"));
        }
        is
    };
    let renamed = |name: &str| -> Option<String> {
        let (.., to) = spec::RENAMES
            .iter()
            .find(|(cl, idl, _)| *cl == c && *idl == name)?;
        used.mark(format!("rename {c} {name}"));
        Some(to.to_string())
    };
    let type_name = |name: &str| -> String {
        match spec::TYPE_NAMES
            .iter()
            .find(|(cl, idl, _)| *cl == c && *idl == name)
        {
            Some((.., to)) => {
                used.mark(format!("type {c} {name}"));
                to.to_string()
            }
            None => type_name(name),
        }
    };
    let enums: BTreeSet<&str> = cluster.enums.iter().map(|e| e.name.as_str()).collect();
    let bitmaps: BTreeSet<&str> = cluster.bitmaps.iter().map(|e| e.name.as_str()).collect();
    let structs: BTreeSet<&str> = cluster
        .structs
        .iter()
        .filter(|s| s.role.is_empty())
        .map(|s| s.name.as_str())
        .collect();
    let mut named: Vec<(String, Ty, String)> = Vec::new();
    let ty_of = |field: &IdlField,
                 path: &str,
                 named: &mut Vec<(String, Ty, String)>|
     -> Option<Ty> {
        let unit = spec::UNITS
            .iter()
            .find(|(cl, item, _)| *cl == c && *item == path)
            .map(|(_, _, unit)| *unit);
        if unit.is_some() {
            used.mark(format!("unit {c} {path}"));
        }
        use jadpo_std_data::matter::Unit;
        let base = match (field.ty.as_str(), unit) {
            ("boolean", None) => Ty::Bool,
            ("char_string", None) => Ty::Text(field.max.unwrap_or(u32::MAX)),
            ("octet_string", None) => Ty::Bytes(field.max.unwrap_or(u32::MAX)),
            ("temperature", None) => Ty::Unit(Unit::CentiCelsius, -27315, 32767),
            ("percent", None) => Ty::Unit(Unit::Percent, 0, 100),
            ("percent100ths", None) => Ty::Unit(Unit::CentiPercent, 0, 10000),
            ("power_mw", None) => Ty::Unit(Unit::Milliwatts, i64::MIN.into(), i64::MAX.into()),
            ("energy_mwh", None) => {
                Ty::Unit(Unit::MilliwattHours, i64::MIN.into(), i64::MAX.into())
            }
            ("voltage_mv", None) => Ty::Unit(Unit::Millivolts, i64::MIN.into(), i64::MAX.into()),
            ("amperage_ma", None) => Ty::Unit(Unit::Milliamperes, i64::MIN.into(), i64::MAX.into()),
            ("epoch_s", None) => Ty::Unit(Unit::EpochSeconds, 0, (1i128 << 32) - 1),
            ("systime_ms", None) => Ty::Unit(Unit::Milliseconds, 0, (1i128 << 64) - 1),
            // A reactive or apparent power or energy has no Jadpo quantity:
            // its number, in millivolt-amperes (reactive) or their hours.
            ("power_mvar" | "power_mva" | "energy_mvah" | "energy_mvarh", None) => {
                Ty::Int(i64::MIN.into(), i64::MAX.into())
            }
            ("endpoint_no", None) => Ty::EndpointNumber,
            ("temperature", Some(unit)) => Ty::Unit(unit, -27315, 32767),
            (other, unit) => {
                if let Some((min, max)) = integer(other) {
                    match unit {
                        Some(unit) => Ty::Unit(unit, min, max),
                        None if other.starts_with("enum") => Ty::Int(min, max),
                        None => Ty::Int(min, max),
                    }
                } else if let Some(width) = other.strip_prefix("bitmap") {
                    // A bitmap the IDL gives no bits: its number.
                    Ty::Int(0, (1i128 << width.parse::<u32>().ok()?) - 1)
                } else if enums.contains(other) || structs.contains(other) {
                    if left_out(other) {
                        return None;
                    }
                    Ty::Data(type_name(other))
                } else if bitmaps.contains(other) {
                    if left_out(other) {
                        return None;
                    }
                    Ty::Bits(type_name(other))
                } else {
                    panic!("{c}.{path}: a type the generator doesn't know, `{other}`")
                }
            }
        };
        let base = match spec::NAMED
            .iter()
            .find(|(cl, item, _)| *cl == c && *item == path)
        {
            Some((_, _, name)) => {
                used.mark(format!("named {c} {path}"));
                let held = match spec::NAMED_BOUNDS
                    .iter()
                    .find(|(cl, n, ..)| *cl == c && n == name)
                {
                    Some((_, _, min, max, _)) => Ty::Int(*min, *max),
                    None => base,
                };
                let summary = spec::NAMED_BOUNDS
                    .iter()
                    .find(|(cl, n, ..)| *cl == c && n == name)
                    .map(|(.., summary)| *summary)
                    .or_else(|| {
                        spec::NAMED_SUMMARIES
                            .iter()
                            .find(|(cl, n, _)| *cl == c && n == name)
                            .map(|(.., summary)| *summary)
                    })
                    .unwrap_or_else(|| panic!("{c}.{name} has no summary"));
                if !named.iter().any(|(n, ..)| n == name) {
                    named.push((name.to_string(), held.clone(), summary.to_string()));
                }
                Ty::Named(name.to_string(), Box::new(held))
            }
            None => base,
        };
        Some(if field.list {
            Ty::List(Box::new(base))
        } else {
            base
        })
    };
    let item =
        |field: &IdlField, path: &str, named: &mut Vec<(String, Ty, String)>| -> Option<Item> {
            if field.provisional || left_out(&field.name) {
                return None;
            }
            let ty = ty_of(field, path, named)?;
            let name = renamed(&field.name).unwrap_or_else(|| word(snake(&field.name)));
            Some(Item {
                name,
                id: field.id,
                ty,
                nullable: field.nullable,
                optional: field.optional,
                writable: field.writable,
                deprecated: deprecated(&field.name),
                default: None,
            })
        };
    let mut attributes = Vec::new();
    for attribute in &cluster.attributes {
        if attribute.id >= 0xFFF8 {
            continue;
        }
        let Some(mut built) = item(attribute, &attribute.name, &mut named) else {
            continue;
        };
        if let Some((.., default)) = spec::DEFAULTS
            .iter()
            .find(|(cl, id, _)| *cl == c && *id == attribute.id)
        {
            used.mark(format!("default {c} {}", attribute.id));
            built.default = Some(default.to_string());
        }
        attributes.push(built);
    }
    let mut commands = Vec::new();
    for command in &cluster.commands {
        if left_out(&command.name) {
            continue;
        }
        let mut fields = Vec::new();
        if let Some(request) = &command.request {
            let found = cluster
                .structs
                .iter()
                .find(|s| &s.name == request)
                .unwrap_or_else(|| panic!("{c}.{}: no struct {request}", command.name));
            assert_eq!(request, &request_of(&command.name), "{c}.{}", command.name);
            for field in &found.fields {
                let path = format!("{}.{}", command.name, field.name);
                if let Some(built) = item(field, &path, &mut named) {
                    fields.push(built);
                }
            }
        }
        let stepping = spec::STEPPING.contains(&(c, command.name.as_str()));
        if stepping {
            used.mark(format!("stepping {c} {}", command.name));
        }
        commands.push((
            command.id,
            command.name.clone(),
            fields,
            !stepping,
            command.doc.clone(),
        ));
    }
    let mut types: Vec<(String, Data)> = Vec::new();
    let value_name = |data: &str, name: &str| -> String {
        let snake = word(snake(name));
        if snake.starts_with(|ch: char| ch.is_ascii_digit()) {
            let prefix = spec::DIGIT_PREFIXES
                .iter()
                .find(|(cl, d, _)| *cl == c && *d == data)
                .unwrap_or_else(|| panic!("{c}.{data}.{name} starts with a digit"));
            used.mark(format!("prefix {c} {data}"));
            format!("{}{snake}", prefix.2)
        } else {
            snake
        }
    };
    for e in &cluster.enums {
        if left_out(&e.name) {
            continue;
        }
        let null = spec::NULL_MEANS
            .iter()
            .find(|(cl, n, ..)| *cl == c && *n == e.name)
            .map(|(_, _, variant, summary)| {
                used.mark(format!("null {c} {}", e.name));
                (variant.to_string(), summary.to_string())
            });
        types.push((
            type_name(&e.name),
            Data::Enum {
                values: e
                    .items
                    .iter()
                    .map(|(n, v)| (*v, value_name(&e.name, n)))
                    .collect(),
                null,
            },
        ));
    }
    let mut features = Vec::new();
    for b in &cluster.bitmaps {
        if b.name == "Feature" {
            for (name, mask) in &b.items {
                if left_out(name) {
                    continue;
                }
                let named = renamed(name).unwrap_or_else(|| snake(name));
                assert!(named != "other", "{c}: a feature named `other`");
                features.push((mask.trailing_zeros(), named, deprecated(name)));
            }
            continue;
        }
        if left_out(&b.name) {
            continue;
        }
        types.push((
            type_name(&b.name),
            Data::Bitmap(
                b.items
                    .iter()
                    .map(|(n, v)| (*v, value_name(&b.name, n)))
                    .collect(),
            ),
        ));
    }
    for s in cluster.structs.iter().filter(|s| s.role.is_empty()) {
        if left_out(&s.name) {
            continue;
        }
        let mut fields = Vec::new();
        for field in &s.fields {
            let path = format!("{}.{}", s.name, field.name);
            if let Some(built) = item(field, &path, &mut named) {
                fields.push(built);
            }
        }
        types.push((type_name(&s.name), Data::Struct(fields)));
    }
    types.sort_by(|a, b| a.0.cmp(&b.0));
    // Every name the cluster declares is its own.
    let mut names: BTreeSet<String> = ["State", "Attribute", "Feature", "Changed"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for name in types
        .iter()
        .map(|(n, _)| n.clone())
        .chain(commands.iter().map(|(_, n, ..)| n.clone()))
        .chain(named.iter().map(|(n, ..)| n.clone()))
    {
        assert!(
            names.insert(name.clone()),
            "{c}: `{name}` is declared twice"
        );
    }
    Model {
        name: c.to_string(),
        id: cluster.id,
        doc: cluster.doc.clone(),
        revision: cluster.revision,
        features,
        attributes,
        commands,
        types,
        named,
    }
}

// ---------------------------------------------------------------------
// Writing the Rust tables.

fn rust_value(ty: &Ty) -> String {
    match ty {
        Ty::Bool => "Value::Bool".into(),
        Ty::Int(min, max) => format!("Value::Int {{ min: {min}, max: {max} }}"),
        Ty::Unit(unit, min, max) => {
            format!("Value::Unit {{ unit: Unit::{unit:?}, min: {min}, max: {max} }}")
        }
        Ty::Text(max) => format!("Value::Text {{ max: {max} }}"),
        Ty::Bytes(max) => format!("Value::Bytes {{ max: {max} }}"),
        Ty::Named(name, of) => {
            format!("Value::Named {{ name: {name:?}, of: &{} }}", rust_value(of))
        }
        Ty::Data(name) => format!("Value::Data({name:?})"),
        Ty::Bits(name) => format!("Value::Bits({name:?})"),
        Ty::EndpointNumber => "Value::EndpointNumber".into(),
        Ty::List(inner) => format!("Value::List(&{})", rust_value(inner)),
    }
}

fn rust_default(default: &Option<String>) -> String {
    match default.as_deref() {
        None => "None".into(),
        Some("null") => "Some(Raw::Null)".into(),
        Some(number) => format!("Some(Raw::Int({number}))"),
    }
}

fn rust_fields(out: &mut String, fields: &[Item], indent: &str) {
    for field in fields {
        let _ = writeln!(
            out,
            "{indent}Field {{ id: {}, name: {:?}, value: {}, nullable: {}, optional: {} }},",
            field.id,
            field.name,
            rust_value(&field.ty),
            field.nullable,
            field.optional
        );
    }
}

fn summary(text: &str) -> String {
    text.replace(['\u{2018}', '\u{2019}'], "'")
}

fn write_rust(models: &[Model]) -> String {
    let mut out = String::new();
    out.push_str(
        "// @generated by crates/jadpo-std-data/tests/matter_model.rs from\n\
         // matter/clusters-1.6.0.0.matter (rs-matter-codegen 0.5.1's Matter 1.6\n\
         // data model, Apache-2.0) and the specification's units, defaults and\n\
         // removals it records. `JADPO_BLESS=1 cargo test -p jadpo-std-data --test\n\
         // integration matter_model::` writes it again.\n\n\
         //! The clusters and device types Jadpo knows, as Matter 1.6 defines them.\n\n\
         use super::{Attribute, Cluster, Command, DataKind, DataType, DeviceType, Feature, Field, Raw, Unit, Value};\n\n",
    );
    out.push_str("/// Each cluster Jadpo knows, in the order of their ids.\npub static CLUSTERS: &[Cluster] = &[\n");
    for m in models {
        let _ = writeln!(out, "    Cluster {{");
        let _ = writeln!(out, "        name: {:?},", m.name);
        let _ = writeln!(out, "        snake: {:?},", snake(&m.name));
        let _ = writeln!(out, "        id: {},", m.id);
        let _ = writeln!(out, "        revision: {},", m.revision);
        let _ = writeln!(out, "        summary: {:?},", summary(&m.doc));
        out.push_str("        features: &[\n");
        for (bit, name, deprecated) in &m.features {
            let _ = writeln!(
                out,
                "            Feature {{ bit: {bit}, name: {name:?}, deprecated: {deprecated} }},"
            );
        }
        out.push_str("        ],\n        attributes: &[\n");
        for a in &m.attributes {
            let _ = writeln!(
                out,
                "            Attribute {{ id: {}, name: {:?}, value: {}, nullable: {}, optional: {}, writable: {}, deprecated: {}, default: {}, summary: {:?} }},",
                a.id,
                a.name,
                rust_value(&a.ty),
                a.nullable,
                a.optional,
                a.writable,
                a.deprecated,
                rust_default(&a.default),
                attribute_summary(m, a),
            );
        }
        out.push_str("        ],\n        commands: &[\n");
        for (id, name, fields, repeatable, doc) in &m.commands {
            let _ = writeln!(out, "            Command {{");
            let _ = writeln!(out, "                id: {id},");
            let _ = writeln!(out, "                name: {name:?},");
            let _ = writeln!(out, "                snake: {:?},", snake(name));
            out.push_str("                fields: &[\n");
            rust_fields(&mut out, fields, "                    ");
            out.push_str("                ],\n");
            let _ = writeln!(out, "                repeatable: {repeatable},");
            let _ = writeln!(out, "                summary: {:?},", summary(doc));
            out.push_str("            },\n");
        }
        out.push_str("        ],\n        types: &[\n");
        for (name, data) in &m.types {
            let _ = writeln!(out, "            DataType {{");
            let _ = writeln!(out, "                name: {name:?},");
            match data {
                Data::Enum { values, null } => {
                    out.push_str(
                        "                kind: DataKind::Enum {\n                    values: &[",
                    );
                    for (value, name) in values {
                        let _ = write!(out, "({value}, {name:?}), ");
                    }
                    let _ = writeln!(
                        out,
                        "],\n                    null: {},\n                }},",
                        null.as_ref()
                            .map_or("None".into(), |(v, _)| format!("Some({v:?})"))
                    );
                }
                Data::Bitmap(bits) => {
                    out.push_str(
                        "                kind: DataKind::Bitmap {\n                    bits: &[",
                    );
                    for (mask, name) in bits {
                        let _ = write!(out, "({mask}, {name:?}), ");
                    }
                    out.push_str("],\n                },\n");
                }
                Data::Struct(fields) => {
                    out.push_str("                kind: DataKind::Struct {\n                    fields: &[\n");
                    rust_fields(&mut out, fields, "                        ");
                    out.push_str("                    ],\n                },\n");
                }
            }
            out.push_str("            },\n");
        }
        out.push_str("        ],\n    },\n");
    }
    out.push_str("];\n\n/// The device types of area 19's \"The devices\".\npub static DEVICE_TYPES: &[DeviceType] = &[\n");
    for (name, id, revision, clusters, features) in spec::DEVICES {
        let _ = writeln!(
            out,
            "    DeviceType {{ name: {name:?}, id: {id}, revision: {revision}, clusters: &{clusters:?}, features: &{features:?} }},"
        );
    }
    out.push_str("];\n\n/// The built-in `Matter` package's source, by its path under\n/// `@jadpo/matter/`: the controller's events and types, then each\n/// cluster's.\npub static SOURCES: &[(&str, &str)] = &[\n");
    let mut files = vec!["events.jadpo".to_string(), "types.jadpo".to_string()];
    for m in models {
        let folder = snake(&m.name);
        files.push(format!("{folder}/events.jadpo"));
        files.push(format!("{folder}/types.jadpo"));
    }
    for file in files {
        let _ = writeln!(out, "    ({file:?}, include_str!(\"jadpo/{file}\")),");
    }
    out.push_str("];\n");
    out
}

// ---------------------------------------------------------------------
// Writing the Jadpo source.

fn jadpo_type(ty: &Ty) -> String {
    match ty {
        Ty::Bool => "Bool".into(),
        Ty::Int(..) => "Int".into(),
        Ty::Unit(unit, ..) => unit.jadpo_type().into(),
        Ty::Text(_) => "Text".into(),
        Ty::Bytes(_) => "Bytes".into(),
        Ty::Named(name, _) | Ty::Data(name) => name.clone(),
        Ty::Bits(name) => format!("Set<{name}>"),
        Ty::EndpointNumber => "Matter.EndpointNumber".into(),
        Ty::List(inner) => format!("List<{}>", jadpo_type(inner)),
    }
}

/// The rules a field's value keeps, written after its type.
fn jadpo_rules(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Int(min, max) => Some(format!("min: {min}\n        max: {max}")),
        Ty::Text(max) | Ty::Bytes(max) if *max != u32::MAX => Some(format!("max_length: {max}")),
        _ => None,
    }
}

/// What one unit's value is, for a doc comment.
fn unit_note(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Unit(unit, ..) => Some(format!("Matter sends it in {}.", unit.words())),
        Ty::List(inner) => unit_note(inner),
        _ => None,
    }
}

fn sentence(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_ascii_uppercase().to_string() + chars.as_str()
    })
}

fn attribute_summary(m: &Model, a: &Item) -> String {
    let mut text = format!(
        "{}, attribute 0x{:04X} of {}.",
        sentence(&a.name),
        a.id,
        m.name
    );
    if let Some(note) = unit_note(&a.ty) {
        text.push(' ');
        text.push_str(&note);
    }
    if a.deprecated {
        text.push_str(" Deprecated in Matter 1.6, and read from devices that still send it.");
    }
    if a.nullable {
        text.push_str(" `none` when the device has no value for it.");
    }
    text
}

/// One field of a record: its doc, name, type and rules. `optional`
/// adds `?` whether the device may lack it or send null.
fn jadpo_field(out: &mut String, doc: &str, name: &str, ty: &Ty, optional: bool) {
    let _ = writeln!(out, "    /// {doc}");
    let mut written = jadpo_type(ty);
    if optional {
        written.push('?');
    }
    match jadpo_rules(ty) {
        Some(rules) => {
            let _ = writeln!(out, "    {name}: {written} {{\n        {rules}\n    }}");
        }
        None => {
            let _ = writeln!(out, "    {name}: {written}");
        }
    }
}

fn write_cluster(m: &Model) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// @generated by crates/jadpo-std-data/tests/matter_model.rs from Matter 1.6's\n\
         // data model: the {} cluster, 0x{:04X}, revision {}.\n",
        m.name, m.id, m.revision
    );
    let doc = if m.doc.is_empty() {
        format!("The {} cluster", m.name)
    } else {
        summary(&m.doc).trim_end_matches('.').to_string()
    };
    let _ = writeln!(
        out,
        "/// Every attribute of the {} cluster, as a device reports it. {doc}.",
        m.name
    );
    out.push_str("public type State = Object {\n");
    for a in &m.attributes {
        let mut doc = attribute_summary(m, a);
        if a.optional && !a.nullable {
            doc.push_str(" `none` on an endpoint without it.");
        } else if a.optional {
            doc.truncate(doc.len() - 1);
            doc.push_str(", or on an endpoint without it.");
        }
        jadpo_field(&mut out, &doc, &a.name, &a.ty, a.nullable || a.optional);
    }
    out.push_str("}\n\n");
    let _ = writeln!(
        out,
        "/// Each attribute of the {} cluster, as `Changed` names those a report changed.",
        m.name
    );
    out.push_str("public type Attribute = Enum {\n");
    for a in &m.attributes {
        let _ = writeln!(out, "    {}", a.name);
    }
    out.push_str("}\n\n");
    let _ = writeln!(
        out,
        "/// The {} cluster's optional features, as an endpoint's record lists them.",
        m.name
    );
    out.push_str("public type Feature = Enum {\n");
    for (_, name, _) in &m.features {
        let _ = writeln!(out, "    {name}");
    }
    out.push_str("    other: {\n        value: Int\n    }\n}\n\n");
    for (id, name, fields, _, doc) in &m.commands {
        let doc = if doc.is_empty() {
            format!("The {name} command")
        } else {
            summary(doc).trim_end_matches('.').to_string()
        };
        let _ = writeln!(
            out,
            "/// {}'s command 0x{id:02X}, as it is sent. {doc}.",
            m.name
        );
        let _ = writeln!(out, "public type {name} = Object {{");
        out.push_str("    /// The endpoint it is sent to.\n    endpoint: Matter.Endpoint\n");
        for field in fields {
            let mut doc = format!("{}.", sentence(&field.name));
            if let Some(note) = unit_note(&field.ty) {
                doc.push(' ');
                doc.push_str(&note);
            }
            jadpo_field(
                &mut out,
                &doc,
                &field.name,
                &field.ty,
                field.nullable || field.optional,
            );
        }
        out.push_str("}\n\n");
    }
    for (name, data) in &m.types {
        match data {
            Data::Enum { values, null } => {
                let _ = writeln!(
                    out,
                    "/// {}'s `{name}`: one of the values Matter 1.6 names, or `other`.",
                    m.name
                );
                let _ = writeln!(out, "public type {name} = Enum {{");
                for (_, value) in values {
                    let _ = writeln!(out, "    {value}");
                }
                if let Some((variant, summary)) = null {
                    let _ = writeln!(
                        out,
                        "    /// {summary} The device sends null for it.\n    {variant}"
                    );
                }
                out.push_str("    /// A value Matter 1.6 doesn't name, as a newer device may send.\n    other: {\n        value: Int\n    }\n}\n\n");
            }
            Data::Bitmap(bits) => {
                let _ = writeln!(
                    out,
                    "/// A bit of {}'s `{name}`: a `Set` of them is the bitmap.",
                    m.name
                );
                let _ = writeln!(out, "public type {name} = Enum {{");
                for (_, value) in bits {
                    let _ = writeln!(out, "    {value}");
                }
                out.push_str("    /// A bit Matter 1.6 doesn't name, by its value.\n    other: {\n        value: Int\n    }\n}\n\n");
            }
            Data::Struct(fields) => {
                let _ = writeln!(out, "/// {}'s `{name}`, as a device sends it.", m.name);
                let _ = writeln!(out, "public type {name} = Object {{");
                for field in fields {
                    let mut doc = format!("{}.", sentence(&field.name));
                    if let Some(note) = unit_note(&field.ty) {
                        doc.push(' ');
                        doc.push_str(&note);
                    }
                    jadpo_field(
                        &mut out,
                        &doc,
                        &field.name,
                        &field.ty,
                        field.nullable || field.optional,
                    );
                }
                out.push_str("}\n\n");
            }
        }
    }
    for (name, held, doc) in &m.named {
        let _ = writeln!(out, "/// {doc}");
        match jadpo_rules(held) {
            Some(rules) => {
                let rules = rules.replace("\n        ", "\n    ");
                let _ = writeln!(
                    out,
                    "public type {name} = {} {{\n    {rules}\n}}\n",
                    jadpo_type(held)
                );
            }
            None => {
                let _ = writeln!(out, "public type {name} = {} {{}}\n", jadpo_type(held));
            }
        }
    }
    out.trim_end().to_string() + "\n"
}

/// A cluster's event, in a file of its own as an event's place is.
fn write_events(m: &Model) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "// @generated by crates/jadpo-std-data/tests/matter_model.rs from Matter 1.6's\n\
         // data model: the {} cluster's report.\n",
        m.name
    );
    let _ = writeln!(
        out,
        "/// A report of the {} cluster: what an endpoint's attributes now are.",
        m.name
    );
    out.push_str(
        "public type Changed = Event {\n    /// The endpoint that reported.\n    endpoint: Matter.Endpoint\n    /// Every attribute of the cluster, as it now is.\n    state: State\n    /// Which of them this report changed.\n    changed: Set<Attribute>\n    /// When Jadpo had the report.\n    received_at: Instant\n}\n",
    );
    out
}

fn write_controller(models: &[Model]) -> String {
    let mut out = String::from(
        "// @generated by crates/jadpo-std-data/tests/matter_model.rs: the Matter\n\
         // controller's own types (area 11, \"Devices and endpoints\"), with the\n\
         // device types and clusters Jadpo knows from Matter 1.6.\n\n",
    );
    out.push_str(
        "/// Jadpo's id for a device on the fabric, never reused.\npublic type DeviceId = Uuid {}\n\n\
         /// A device's 64-bit node id on the fabric.\npublic type NodeId = Int {\n    min: 0\n    max: 18446744073709551615\n}\n\n\
         /// The name a device was paired with, at most 32 characters.\npublic type DeviceLabel = Text {\n    max_length: 32\n}\n\n\
         /// A device maker's id, as the CSA gives one.\npublic type VendorId = Int {\n    min: 0\n    max: 65535\n}\n\n\
         /// A product's id, as its maker gives one.\npublic type ProductId = Int {\n    min: 0\n    max: 65535\n}\n\n\
         /// An endpoint's number on its device: 0 is the device itself.\npublic type EndpointNumber = Int {\n    min: 0\n    max: 65534\n}\n\n\
         /// One part of a device, the address a command goes to: the device and the endpoint's number.\npublic type Endpoint = Object {\n    /// The device.\n    device_id: DeviceId\n    /// The endpoint's number on it.\n    number: EndpointNumber\n}\n\n\
         /// How a device is reached.\npublic type Network = Enum {\n    ethernet\n    wifi\n    thread\n}\n\n\
         /// Whose certificate a device proved it is with: a production device's, or a test device's.\npublic type Attestation = Enum {\n    production\n    test\n}\n\n",
    );
    out.push_str("/// A device type Jadpo knows, from Matter 1.6, or `other` for one it doesn't.\npublic type DeviceType = Enum {\n");
    for (name, ..) in spec::DEVICES {
        let _ = writeln!(out, "    {name}");
    }
    out.push_str("    /// A device type Jadpo doesn't know, by its id.\n    other: {\n        value: Int\n    }\n}\n\n");
    out.push_str("/// A cluster Jadpo knows, from Matter 1.6, or `other` for one it doesn't.\npublic type Cluster = Enum {\n");
    for m in models {
        let _ = writeln!(out, "    {}", snake(&m.name));
    }
    out.push_str("    /// A cluster Jadpo doesn't know, by its id.\n    other: {\n        value: Int\n    }\n}\n\n");
    out.push_str("/// Why a device answered a command, read or write as it did: an Interaction Model status.\npublic type Status = Enum {\n");
    for (_, name) in STATUSES {
        let _ = writeln!(out, "    {name}");
    }
    out.push_str("    /// A status Matter 1.6 doesn't name, by its code.\n    other: {\n        value: Int\n    }\n}\n\n");
    out.push_str("/// The optional features of each cluster Jadpo knows on one endpoint, by cluster: empty for a cluster the endpoint hasn't, or has with none of them.\npublic type Features = Object {\n");
    for m in models {
        let _ = writeln!(
            out,
            "    /// {}'s.\n    {}: Set<Matter.{}.Feature>",
            m.name,
            snake(&m.name),
            m.name
        );
    }
    out.push_str("}\n\n");
    out.push_str(
        "/// One part of a device, as its record lists it.\npublic type DeviceEndpoint = Object {\n    /// The address a command to it goes to.\n    endpoint: Endpoint\n    /// What it is, as the device says.\n    device_types: List<DeviceType>\n    /// The groups of features it has.\n    clusters: List<Cluster>\n    /// The optional features of each.\n    features: Features\n}\n\n\
         /// A device on the fabric, as Jadpo keeps its record (area 11, \"Devices and endpoints\").\npublic type Device = Object {\n    /// Jadpo's id for it, never reused.\n    id: DeviceId\n    /// Its node id on the fabric.\n    node_id: NodeId\n    /// The name it was paired with.\n    label: DeviceLabel?\n    /// Its maker, as the device says.\n    vendor_id: VendorId\n    /// Its maker's name, as the device says.\n    vendor_name: Text?\n    /// Its product, as the device says.\n    product_id: ProductId\n    /// Its product's name, as the device says.\n    product_name: Text?\n    /// Its serial number, when it gives one.\n    serial_number: Text?\n    /// Its unique id, when it gives one.\n    unique_id: Text?\n    /// The version its software reports.\n    software_version: Text?\n    /// Its parts.\n    endpoints: List<DeviceEndpoint>\n    /// How it is reached.\n    network: Network\n    /// Whose certificate it proved it is with.\n    attestation: Attestation\n    /// When it joined the fabric.\n    paired_at: Instant\n}\n\n\
         /// Where a sensor says a person is, on the floor in front of it.\npublic type Position = Object {\n    /// The sensor's number for them while it follows them. It may give them another, or give theirs to someone else.\n    number: Int\n    /// How far they are to one side of the sensor, or to the other when it is negative.\n    across: Length\n    /// How far they are out in front of it.\n    away: Length\n}\n\n\
         /// A pairing's id, given as `home.devices.pair` starts it.\npublic type PairingId = Uuid {}\n\n\
         /// Why a pairing didn't finish.\npublic type PairingRefusal = Enum {\n    /// No device with the code's discriminator answered.\n    not_found\n    /// A device answered, and the passcode didn't open a session.\n    wrong_code\n    /// It failed a check of its attestation.\n    attestation\n    /// Its certificates are a test authority's, and the connection doesn't allow test devices.\n    test_device\n    /// Its certificate is on the CSA's list of revoked ones.\n    revoked\n    /// It needs Wi-Fi or Thread credentials the connection doesn't have.\n    no_network\n    /// The device refused a step, as its status said.\n    refused\n    /// It stopped answering.\n    timed_out\n    /// The server stopped while pairing.\n    interrupted\n}\n\n\
         /// Why a device left the fabric.\npublic type RemovalReason = Enum {\n    /// It forgot the fabric when told to.\n    removed\n    /// It couldn't be reached, and Jadpo forgot it: it holds the fabric until it is reset.\n    forgotten\n    /// It no longer held the fabric: it was reset, or another app removed this one.\n    left\n}\n",
    );
    out
}

/// The controller's own events (area 11, "Matter events"): what happens
/// to the devices on the fabric.
fn write_controller_events() -> String {
    String::from(
        "// @generated by crates/jadpo-std-data/tests/matter_model.rs: the Matter\n\
         // controller's own events (area 11, \"Matter events\").\n\n\
         /// A device joined the fabric.\npublic type DeviceAdded = Event {\n    /// Its record.\n    device: Matter.Device\n    /// The id the action's pairing gave, or none for one `jadpo matter pair` paired.\n    pairing: Matter.PairingId?\n}\n\n\
         /// A pairing an action started didn't finish.\npublic type PairingFailed = Event {\n    /// The id the pairing gave.\n    pairing: Matter.PairingId\n    /// Why.\n    reason: Matter.PairingRefusal\n}\n\n\
         /// A device's endpoints, names or software changed.\npublic type DeviceChanged = Event {\n    /// Its record, as it now is.\n    device: Matter.Device\n}\n\n\
         /// A device left the fabric.\npublic type DeviceRemoved = Event {\n    /// Jadpo's id for it.\n    device_id: Matter.DeviceId\n    /// Why.\n    reason: Matter.RemovalReason\n}\n\n\
         /// A device stopped answering, or answered again.\npublic type ReachabilityChanged = Event {\n    /// Jadpo's id for it.\n    device_id: Matter.DeviceId\n    /// Whether it answers now.\n    reachable: Bool\n}\n\n\
         /// The people a sensor can place moved, came or went.\npublic type PositionsChanged = Event {\n    /// The endpoint that reported.\n    endpoint: Matter.Endpoint\n    /// Everyone it now places, in their numbers' order: empty when it places no one.\n    people: List<Matter.Position>\n    /// When Jadpo had the report.\n    received_at: Instant\n}\n\n\
         /// A command or write the app sent a device, once it ended: an entry of the connection's command log.\npublic type CommandRecorded = Event {\n    /// When it was sent.\n    sent_at: Instant\n    /// Who sent it: `user` or `service` and their id, `system` for one no caller made, or `<erased>`.\n    principal: Text\n    /// The action that sent it, by its domain and name.\n    action: Text?\n    /// The request that led to it.\n    request_id: Text?\n    /// The device it went to.\n    device_id: Matter.DeviceId\n    /// The endpoint it went to.\n    endpoint: Matter.Endpoint\n    /// The cluster, in snake case.\n    cluster: Text\n    /// The command, or `write_` and the attribute.\n    command: Text\n    /// Its fields, as canonical text.\n    fields: Text?\n    /// How it ended: `done`, the device's status, `unreachable`, `rate_limited` or `outcome_unknown`.\n    outcome: Text\n}\n",
    )
}

// ---------------------------------------------------------------------

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn generated() -> BTreeMap<PathBuf, String> {
    let idl =
        std::fs::read_to_string(root().join("matter/clusters-1.6.0.0.matter")).expect("the IDL");
    let used = Used::default();
    let mut models: Vec<Model> = read_idl(&idl).iter().map(|c| build(c, &used)).collect();
    models.sort_by_key(|m| m.id);
    // Every line of `spec` names something.
    let used = used.0.into_inner();
    let mut stale = Vec::new();
    for (c, item, _) in spec::UNITS {
        if !used.contains(&format!("unit {c} {item}")) {
            stale.push(format!("unit {c}.{item}"));
        }
    }
    for (c, item) in spec::LEFT_OUT {
        if !used.contains(&format!("left_out {c} {item}")) {
            stale.push(format!("left out {c}.{item}"));
        }
    }
    for (c, item) in spec::DEPRECATED {
        if !used.contains(&format!("deprecated {c} {item}")) {
            stale.push(format!("deprecated {c}.{item}"));
        }
    }
    for (c, id, _) in spec::DEFAULTS {
        if !used.contains(&format!("default {c} {id}")) {
            stale.push(format!("default {c}.{id}"));
        }
    }
    for (c, item, _) in spec::NAMED {
        if !used.contains(&format!("named {c} {item}")) {
            stale.push(format!("named {c}.{item}"));
        }
    }
    for (c, item, _) in spec::RENAMES {
        if !used.contains(&format!("rename {c} {item}")) {
            stale.push(format!("rename {c}.{item}"));
        }
    }
    for (c, item, _) in spec::TYPE_NAMES {
        if !used.contains(&format!("type {c} {item}")) {
            stale.push(format!("type {c}.{item}"));
        }
    }
    for (c, item) in spec::STEPPING {
        if !used.contains(&format!("stepping {c} {item}")) {
            stale.push(format!("stepping {c}.{item}"));
        }
    }
    assert!(
        stale.is_empty(),
        "lines of `spec` that name nothing: {stale:?}"
    );
    let mut out = BTreeMap::new();
    out.insert(root().join("src/matter/model.rs"), write_rust(&models));
    out.insert(
        root().join("src/matter/jadpo/types.jadpo"),
        write_controller(&models),
    );
    out.insert(
        root().join("src/matter/jadpo/events.jadpo"),
        write_controller_events(),
    );
    for m in &models {
        let folder = snake(&m.name);
        out.insert(
            root().join(format!("src/matter/jadpo/{folder}/types.jadpo")),
            write_cluster(m),
        );
        out.insert(
            root().join(format!("src/matter/jadpo/{folder}/events.jadpo")),
            write_events(m),
        );
    }
    // Nothing else is in the folder.
    for entry in walk(&root().join("src/matter/jadpo")) {
        out.entry(entry).or_default();
    }
    out
}

/// Every file under `folder`.
fn walk(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn the_committed_matter_types_are_what_the_generator_writes() {
    let bless = std::env::var_os("JADPO_BLESS").is_some();
    let mut differ = Vec::new();
    for (path, text) in generated() {
        let committed = std::fs::read_to_string(&path).ok();
        if committed.as_deref() == Some(text.as_str()) || (committed.is_none() && text.is_empty()) {
            continue;
        }
        if bless && text.is_empty() {
            std::fs::remove_file(&path).expect("remove");
        } else if bless {
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
            std::fs::write(&path, text).expect("write");
        } else {
            differ.push(path.display().to_string());
        }
    }
    assert!(
        differ.is_empty(),
        "these differ from what the generator writes; run `JADPO_BLESS=1 cargo test -p jadpo-std-data --test integration matter_model::`: {differ:?}"
    );
}

#[test]
fn names_are_snake_case_as_the_specification_spells_them() {
    assert_eq!(
        snake("HVACSystemTypeConfiguration"),
        "hvac_system_type_configuration"
    );
    assert_eq!(snake("PIHeatingDemand"), "pi_heating_demand");
    assert_eq!(snake("RMSVoltage"), "rms_voltage");
    assert_eq!(snake("batANSIDesignation"), "bat_ansi_designation");
    assert_eq!(snake("OnOff"), "on_off");
    assert_eq!(snake("CR_P2"), "cr_p2");
    assert_eq!(type_name("SystemModeEnum"), "SystemMode");
}
