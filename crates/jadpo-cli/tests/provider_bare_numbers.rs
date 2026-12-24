//! Quantities and money sent as bare numbers (area 11, "The built-in
//! encodings: `wire:`" and "Quantities and money sent as bare numbers";
//! chunk WR1): a provider's bare numbers read into quantities in the unit
//! `unit:` names, money in major units, a `Bool`, durations, percentages
//! and a time to the minute, each checked against its type's rules, and
//! written back as the provider sent them; and what a field may say.
//!
//! Each test compiles one project whose `heating` connection reaches a
//! provider started in the test on this machine. Nothing reaches a
//! network.

use std::path::Path;
use std::rc::Rc;

use jadpo_drivers::package::JsonHttp;
use jadpo_host_native::Runtime;
use jadpo_host_native::fetch::NativeFetch;
use jadpo_interp::{Executor, Outcome, Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::{Clock, Ctx, Env, FaultKind, MemoryHost};
use jadpo_value::Value;

use crate::support::fake_provider::FakeProvider;

const PACKAGE: &str = "shared/providers/acme_heating/v1";

/// The thermostat's reading, in every encoding this chunk adds.
const READING: &str = r#"/// What a thermostat reports about its room.
public type RoomReading = Object {
    taken_at: Instant {
        wire: Wire.unix_seconds
        wire_name: "ts"
    }
    temperature: RoomTemperature {
        wire: Wire.number
        unit: TemperatureUnit.celsius
        wire_name: "temp_c"
    }
    outside: RoomTemperature {
        wire: Wire.text
        unit: TemperatureUnit.fahrenheit
        wire_name: "outside_f"
    }
    heating: Bool {
        wire: Wire.number
    }
    away: Bool {
        wire: Wire.text
    }
    battery: BatteryLevel {
        wire: Wire.percent
    }
    humidity: Percentage {
        wire: Wire.decimal_fraction
    }
    price: TariffPrice {
        wire: Wire.number
    }
    standing: TariffPrice {
        wire: Wire.text
    }
    boost: Boost {
        wire: Wire.seconds
    }
    settle: Duration {
        wire: Wire.milliseconds
    }
    wakes: LocalTime {
        wire: Wire.hours_minutes
    }
}
"#;

/// A target the app sets, in degrees Fahrenheit.
const TARGET: &str = r#"/// The temperature a room is to be kept at.
public type RoomTarget = Object {
    room: RoomRef {
        personal: none
    }
    temperature: RoomTemperature {
        wire: Wire.number
        unit: TemperatureUnit.fahrenheit
        personal: none
    }
    price: TariffPrice {
        wire: Wire.text
        personal: none
    }
    heating: Bool {
        wire: Wire.number
        personal: none
    }
    battery: BatteryLevel {
        wire: Wire.decimal_fraction
        personal: none
    }
    boost: Boost {
        wire: Wire.seconds
        personal: none
    }
    wakes: LocalTime {
        wire: Wire.hours_minutes
        personal: none
    }
}
"#;

fn files(sandbox: &str) -> Vec<(String, String)> {
    let package = |path: &str, text: &str| (format!("{PACKAGE}/{path}"), text.to_string());
    let app = |path: &str, text: &str| (path.to_string(), text.to_string());
    vec![
        app(
            "app.jadpo",
            r#"application {
    connections: {
        heating: {
            package: AcmeHeating.v1
            domains: [home]
            credential: config.heating_api_key
            environment: config.heating_environment
            timeout: 5s
            retry: {
                attempts: 1
            }
        }
    }
}
"#,
        ),
        app(
            "config.jadpo",
            r#"config {
    heating_api_key: Text {
        secret: true
    }
    heating_environment: ProviderEnvironment
}
"#,
        ),
        package(
            "package.jadpo",
            r#"/// Acme Heating's thermostat API.
package AcmeHeating.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#,
        ),
        package(
            "provider.jadpo",
            &format!(
                r#"/// Acme Heating's API.
provider {{
    protocol: Protocol.json_http
    hosts: {{
        live: "https://api.acme-heating.example"
        sandbox: "{sandbox}"
    }}
    credential: CredentialScheme.bearer
    idempotency: {{
        header: "Idempotency-Key"
        window: 24h
    }}
}}
"#
            ),
        ),
        package(
            "resources/rooms.jadpo",
            r#"public resource rooms {
    latest: {
        method: HttpMethod.get
        path: "/v1/rooms/{room}"
        input: RoomLookup
        output: RoomReading
        changes: false
        source: PackageSource.written
    }
    target: {
        method: HttpMethod.post
        path: "/v1/targets"
        input: RoomTarget
        output: Receipt
        changes: true
        idempotent: true
        source: PackageSource.written
    }
}
"#,
        ),
        package(
            "types/room_lookup.jadpo",
            "/// Which room.\npublic type RoomLookup = Object {\n    room: RoomRef {\n        personal: none\n    }\n}\n",
        ),
        package(
            "types/room_ref.jadpo",
            "/// The thermostat's name for a room.\npublic type RoomRef = Text {\n    max_length: 40\n}\n",
        ),
        package(
            "types/receipt.jadpo",
            "/// What the thermostat gives back.\npublic type Receipt = Object {\n    id: Text\n}\n",
        ),
        package(
            "types/room_temperature.jadpo",
            "/// A room's temperature, as far as a thermostat can read it.\npublic type RoomTemperature = Temperature {\n    min: -20degC\n    max: 50degC\n}\n",
        ),
        package(
            "types/battery_level.jadpo",
            "/// How much charge a thermostat's battery has left.\npublic type BatteryLevel = Percentage {\n    min: 0%\n    max: 100%\n}\n",
        ),
        package(
            "types/tariff_price.jadpo",
            "/// A price per kilowatt-hour in pounds.\npublic type TariffPrice = Money {\n    currency: Currency.gbp\n}\n",
        ),
        package(
            "types/boost.jadpo",
            "/// How long a thermostat heats at full power.\npublic type Boost = Duration {}\n",
        ),
        package("types/room_reading.jadpo", READING),
        package("types/room_target.jadpo", TARGET),
        app(
            "domains/home/actions/reading_of.jadpo",
            r#"use app { heating }
use shared/providers/acme_heating

/// What a room's thermostat last read.
action reading_of(room: AcmeHeating.RoomRef) -> AcmeHeating.RoomReading {
    return heating.rooms.latest(AcmeHeating.RoomLookup {
        room: room
    })
}
"#,
        ),
        app(
            "domains/home/actions/price_of.jadpo",
            r#"use app { heating }
use shared/providers/acme_heating

/// Only the price a room's thermostat last read.
action price_of(room: AcmeHeating.RoomRef) -> AcmeHeating.TariffPrice {
    var reading: AcmeHeating.RoomReading = heating.rooms.latest(AcmeHeating.RoomLookup {
        room: room
    })
    return reading.price
}
"#,
        ),
        app(
            "domains/home/actions/temperature_of.jadpo",
            r#"use app { heating }
use shared/providers/acme_heating

/// Only the temperature a room's thermostat last read.
action temperature_of(room: AcmeHeating.RoomRef) -> AcmeHeating.RoomTemperature {
    var reading: AcmeHeating.RoomReading = heating.rooms.latest(AcmeHeating.RoomLookup {
        room: room
    })
    return reading.temperature
}
"#,
        ),
        app(
            "domains/home/actions/set_target.jadpo",
            r#"use app { heating }
use shared/providers/acme_heating

/// Keeps a room at a temperature.
action set_target(
    room: AcmeHeating.RoomRef,
    temperature: AcmeHeating.RoomTemperature,
    price: AcmeHeating.TariffPrice,
    battery: AcmeHeating.BatteryLevel,
    boost: AcmeHeating.Boost,
    wakes: LocalTime
) -> AcmeHeating.Receipt {
    return heating.rooms.target(AcmeHeating.RoomTarget {
        room: room
        temperature: temperature
        price: price
        heating: true
        battery: battery
        boost: boost
        wakes: wakes
    })
}
"#,
        ),
    ]
}

/// The project, checked, with the thermostat's sandbox at `sandbox`.
fn program(root: &Path, sandbox: &str) -> Program {
    let _ = std::fs::remove_dir_all(root);
    for (path, text) in files(sandbox) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    let loaded = jadpo_db::load(root);
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:#?}",
            problems
                .iter()
                .map(|p| format!(
                    "{} at {:?}",
                    p.message,
                    p.primary.as_ref().map(|label| &label.span)
                ))
                .collect::<Vec<_>>()
        )
    });
    let variables = |name: &str| -> Option<String> {
        match name {
            "HEATING_API_KEY" => Some("hk_test_123".into()),
            "HEATING_ENVIRONMENT" => Some("sandbox".into()),
            _ => None,
        }
    };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    Program::new(prepared).with_config(&values)
}

fn root(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("jadpo-wr1-{name}-{}", std::process::id()))
}

fn host() -> Faked<MemoryHost> {
    let driver: Rc<dyn Capability> = Rc::new(JsonHttp::new(NativeFetch::new()));
    Faked::new(MemoryHost::new()).with("heating", driver)
}

/// Runs action `name` with `args`.
fn run(runtime: &Runtime, program: &Program, name: &str, args: Vec<Value>) -> Outcome {
    let host = host();
    let env = Env {
        seed: Some(7),
        clock: Clock::TEST,
    };
    let mut ctx = Ctx::of(program, &host, env);
    ctx.set_call_key("user:ada", "client-key-1");
    let id = program.plan().find(name).expect("the action");
    runtime.block_on(program.run(&mut ctx, id, args))
}

fn field<'v>(value: &'v Value, name: &str) -> &'v Value {
    match value {
        Value::Record(record) => record.get(name).expect("the field"),
        other => panic!("not a record: {other:?}"),
    }
}

fn fault(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Fault(fault) => match &fault.kind {
            FaultKind::Provider(what) => what.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// A value of `builtin` from its canonical text.
fn standard(builtin: jadpo_std::Builtin, text: &str) -> Value {
    jadpo_value::standard::builtin_text(builtin, text)
        .unwrap_or_else(|| panic!("{text} is a {builtin:?}"))
}

/// A `LocalTime` from its canonical text.
fn local_time(text: &str) -> Value {
    let entry = jadpo_std::standard_type("LocalTime").expect("LocalTime");
    jadpo_value::standard::read(entry, text).unwrap_or_else(|_| panic!("{text} is a time"))
}

fn temperature(kelvin: &str) -> Value {
    standard(
        jadpo_std::Builtin::Quantity(jadpo_std::QuantityKind::Temperature),
        &format!("{kelvin} kelvin"),
    )
}

/// A reading with `price` for its price.
fn reading(price: &str) -> String {
    format!(
        r#"{{
    "ts": 1792400400.25,
    "temp_c": 21.5,
    "outside_f": "70.1",
    "heating": 1,
    "away": "FALSE",
    "battery": 85,
    "humidity": 0.425,
    "price": {price},
    "standing": "0.6",
    "boost": 1.5,
    "settle": 250,
    "wakes": "07:30"
}}"#
    )
}

/// The thermostat's bare numbers are read into an `Instant`, a
/// `Temperature` in each unit `unit:` names, two `Bool`s, two
/// `Percentage`s, money in major units, two `Duration`s and a
/// `LocalTime`.
#[test]
fn a_readings_bare_numbers_are_read_into_its_types() {
    let provider = FakeProvider::start();
    let program = program(&root("read"), &provider.url);
    let runtime = Runtime::new().expect("a runtime");
    provider.answer(200, &reading("12.50"));
    let outcome = run(
        &runtime,
        &program,
        "reading_of",
        vec![Value::text("lounge")],
    );
    let Outcome::Value(reading) = outcome else {
        panic!("{outcome:?}");
    };
    let get = |name: &str| field(&reading, name).clone();
    assert_eq!(get("taken_at"), Value::Instant(1_792_400_400_250));
    assert_eq!(get("temperature"), temperature("294.65"));
    assert_eq!(get("outside"), temperature("294.317"));
    assert_eq!(get("heating"), Value::Bool(true));
    assert_eq!(get("away"), Value::Bool(false));
    assert_eq!(
        get("battery"),
        standard(jadpo_std::Builtin::Percentage, "85%")
    );
    assert_eq!(
        get("humidity"),
        standard(jadpo_std::Builtin::Percentage, "42.5%")
    );
    assert_eq!(
        get("price"),
        standard(jadpo_std::Builtin::Money, "GBP 12.50")
    );
    assert_eq!(
        get("standing"),
        standard(jadpo_std::Builtin::Money, "GBP 0.60")
    );
    assert_eq!(get("boost"), Value::Duration(1_500));
    assert_eq!(get("settle"), Value::Duration(250));
    assert_eq!(get("wakes"), local_time("07:30:00"));
}

/// Money in major units is never rounded: a price with more places than
/// pounds have is the fault `too_many_places`, naming the operation and
/// the field, never the value.
#[test]
fn money_with_more_places_than_its_currency_is_refused() {
    let provider = FakeProvider::start();
    let program = program(&root("places"), &provider.url);
    let runtime = Runtime::new().expect("a runtime");
    provider.answer(200, &reading("12.5"));
    provider.answer(200, &reading("12.505"));
    let price = run(&runtime, &program, "price_of", vec![Value::text("lounge")]);
    assert_eq!(
        price,
        Outcome::Value(standard(jadpo_std::Builtin::Money, "GBP 12.50")),
        "{price:?}"
    );
    let refused = fault(&run(
        &runtime,
        &program,
        "price_of",
        vec![Value::text("lounge")],
    ));
    assert!(
        refused.contains("`heating.rooms.latest`'s answer doesn't decode")
            && refused.contains("price")
            && refused.contains("too_many_places"),
        "{refused}"
    );
    assert!(!refused.contains("12.505"), "never the value: {refused}");
}

/// The type's `min:` and `max:` are checked on each value read: a room
/// at 60 °C is past `RoomTemperature`'s `max:`, and a number past what a
/// `Temperature` holds is `max` too, never a defect.
#[test]
fn a_readings_rules_are_checked_on_what_is_read() {
    let provider = FakeProvider::start();
    let program = program(&root("rules"), &provider.url);
    let runtime = Runtime::new().expect("a runtime");
    for hot in ["60", "1e40"] {
        provider.answer(200, &reading("12.50").replace("21.5", hot));
        let refused = fault(&run(
            &runtime,
            &program,
            "temperature_of",
            vec![Value::text("lounge")],
        ));
        assert!(
            refused.contains("temp_c") && refused.contains("max"),
            "{hot}: {refused}"
        );
    }
}

/// A request is written as the provider takes it: a temperature read as
/// `70.1` degrees Fahrenheit goes back as `70.1`, money with its
/// currency's places, a `Bool` as `1`, a percentage as its fraction, a
/// duration in seconds and a time to the minute.
#[test]
fn a_target_is_written_as_the_provider_sends_it() {
    let provider = FakeProvider::start();
    let program = program(&root("write"), &provider.url);
    let runtime = Runtime::new().expect("a runtime");
    provider.answer(200, &reading("12.50"));
    provider.answer(201, r#"{"id": "t-1"}"#);
    let Outcome::Value(read) = run(
        &runtime,
        &program,
        "reading_of",
        vec![Value::text("lounge")],
    ) else {
        panic!("a reading");
    };
    let outcome = run(
        &runtime,
        &program,
        "set_target",
        vec![
            Value::text("lounge"),
            field(&read, "outside").clone(),
            field(&read, "price").clone(),
            field(&read, "battery").clone(),
            field(&read, "boost").clone(),
            field(&read, "wakes").clone(),
        ],
    );
    assert!(matches!(outcome, Outcome::Value(_)), "{outcome:?}");
    let sent = provider.requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].json(),
        serde_json::json!({
            "room": "lounge",
            "temperature": 70.1,
            "price": "12.50",
            "heating": 1,
            "battery": 0.85,
            "boost": 1.5,
            "wakes": "07:30"
        })
    );
}

/// A time with seconds can't be sent to the minute: the call isn't made,
/// and the fault names the rule.
#[test]
fn a_time_with_seconds_isnt_sent_to_the_minute() {
    let provider = FakeProvider::start();
    let program = program(&root("minute"), &provider.url);
    let runtime = Runtime::new().expect("a runtime");
    provider.answer(201, r#"{"id": "t-1"}"#);
    let outcome = run(
        &runtime,
        &program,
        "set_target",
        vec![
            Value::text("lounge"),
            temperature("294.65"),
            standard(jadpo_std::Builtin::Money, "GBP 12.50"),
            standard(jadpo_std::Builtin::Percentage, "85%"),
            Value::Duration(1_500),
            local_time("07:30:15"),
        ],
    );
    let refused = fault(&outcome);
    assert!(refused.contains("hours_minutes"), "{refused}");
    assert!(provider.requests().is_empty());
}

fn problems(name: &str, changed: &[(&str, &str)]) -> Vec<(String, String)> {
    let root = root(name);
    let _ = std::fs::remove_dir_all(&root);
    let mut written = files("https://sandbox.acme-heating.example");
    for (path, text) in changed {
        written.retain(|(given, _)| given != path);
        written.push((path.to_string(), text.to_string()));
    }
    for (path, text) in written {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    let loaded = jadpo_db::load(&root);
    match Prepared::load(&loaded.db, loaded.project) {
        Ok(_) => Vec::new(),
        Err(problems) => problems
            .iter()
            .map(|problem| (problem.rule.id.to_string(), problem.message.clone()))
            .collect(),
    }
}

/// A package type nothing uses, where each case writes its field.
const GAUGE: &str = "shared/providers/acme_heating/v1/types/gauge.jadpo";

/// One `package.wire_invalid` whose headline holds `says`, and nothing
/// else but the type left unused.
fn refused(name: &str, field: &str, says: &str) {
    let text = format!(
        "/// A gauge the thermostat reads.\npublic type Gauge = Object {{\n    name: Text\n{field}}}\n"
    );
    let found = problems(name, &[(GAUGE, &text)]);
    let matching = found
        .iter()
        .filter(|(id, message)| id == "package.wire_invalid" && message.contains(says))
        .count();
    let others = found
        .iter()
        .filter(|(id, _)| id != "package.wire_invalid" && id != "layout.unused_declaration")
        .count();
    assert!(
        matching == 1 && others == 0 && found.len() - others == 1,
        "{name}: expected one `package.wire_invalid` saying {says:?}, got {found:#?}"
    );
}

/// A quantity sent as a bare number names its unit, one of its own kind's,
/// and only there; money in major units is in the one currency its type
/// fixes; and each new encoding holds its own type.
#[test]
fn a_bare_numbers_field_is_held_to_what_it_can_say() {
    refused(
        "no-unit",
        "    level: Temperature {\n        wire: Wire.number\n    }\n",
        "`level` is a `Temperature` sent as a bare number, and says no `unit:`",
    );
    refused(
        "other-kind",
        "    level: Temperature {\n        wire: Wire.number\n        unit: LengthUnit.metre\n    }\n",
        "`LengthUnit.metre` is a unit of `Length`, and `level` is a `Temperature`",
    );
    refused(
        "no-such-unit",
        "    level: Temperature {\n        wire: Wire.number\n        unit: TemperatureUnit.celcius\n    }\n",
        "`TemperatureUnit.celcius` isn't one of `TemperatureUnit`'s units",
    );
    refused(
        "not-a-unit",
        "    level: Temperature {\n        wire: Wire.number\n        unit: \"C\"\n    }\n",
        "`unit` takes one of `TemperatureUnit`'s units",
    );
    refused(
        "unit-on-text",
        "    level: Int {\n        wire: Wire.text\n        unit: TemperatureUnit.celsius\n    }\n",
        "`unit:` is for a quantity sent as a bare number, and `level` isn't one",
    );
    refused(
        "unit-elsewhere",
        "    level: Temperature {\n        wire: Wire.json_text\n        unit: TemperatureUnit.celsius\n    }\n",
        "`unit:` is for a quantity sent as a bare number, and `level` isn't one",
    );
    refused(
        "unit-alone",
        "    level: Temperature {\n        unit: TemperatureUnit.celsius\n    }\n",
        "`level` gives `unit:` with no `wire:`",
    );
    refused(
        "money-currency",
        "    fee: Money {\n        wire: Wire.number\n    }\n",
        "`Wire.number` needs `fee`'s one currency",
    );
    refused(
        "seconds-misfit",
        "    level: Int {\n        wire: Wire.seconds\n    }\n",
        "`Wire.seconds` sends a `Duration`, and `level` is a `Int`",
    );
    refused(
        "percent-misfit",
        "    level: Decimal {\n        wire: Wire.percent\n    }\n",
        "`Wire.percent` sends a `Percentage`, and `level` is a `Decimal`",
    );
    refused(
        "minute-misfit",
        "    level: Instant {\n        wire: Wire.hours_minutes\n    }\n",
        "`Wire.hours_minutes` sends a `LocalTime`, and `level` is a `Instant`",
    );
}

// --- a webhook event in bare numbers, against live PostgreSQL ---------------

/// When the webhook test starts: 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const HOOK_SECRET: &str = "whsec_heating_test_secret";

/// A thermostat that sends each reading as a signed webhook, as Stripe
/// signs, and a home app that keeps each one.
fn hook_files() -> Vec<(String, String)> {
    let package = |path: &str, text: &str| (format!("{PACKAGE}/{path}"), text.to_string());
    let app = |path: &str, text: &str| (path.to_string(), text.to_string());
    vec![
        app(
            "app.jadpo",
            r#"application {
    connections: {
        heating: {
            package: AcmeHeating.v1
            domains: [home]
            credential: config.heating_api_key
            environment: config.heating_environment
            webhooks: {
                secret: config.heating_webhook_secret
            }
        }
    }
}
"#,
        ),
        app(
            "config.jadpo",
            r#"config {
    heating_api_key: Text {
        secret: true
    }
    heating_environment: ProviderEnvironment
    heating_webhook_secret: Text {
        secret: true
    }
}
"#,
        ),
        package(
            "package.jadpo",
            "/// Acme Heating's thermostat API.\npackage AcmeHeating.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
        ),
        package(
            "provider.jadpo",
            r#"/// Acme Heating's API, which signs its webhooks as Stripe does.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-heating.example"
        sandbox: "https://sandbox.acme-heating.example"
    }
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.stripe
        event_id: "id"
        event_type: "type"
    }
}
"#,
        ),
        package(
            "types/room_temperature.jadpo",
            "/// A room's temperature, as far as a thermostat can read it.\npublic type RoomTemperature = Temperature {\n    min: -20degC\n    max: 50degC\n}\n",
        ),
        package(
            "types/battery_level.jadpo",
            "/// How much charge a thermostat's battery has left.\npublic type BatteryLevel = Percentage {\n    min: 0%\n    max: 100%\n}\n",
        ),
        package(
            "events/room_reported.jadpo",
            r#"/// A thermostat reported its room.
public type RoomReported = Event {
    wire_name: "room.reported"
    occurred_at: Instant
    taken_at: Instant {
        wire: Wire.unix_seconds
        wire_name: "ts"
    }
    temperature: RoomTemperature {
        wire: Wire.number
        unit: TemperatureUnit.celsius
        wire_name: "temp_c"
    }
    heating: Bool {
        wire: Wire.number
    }
    battery: BatteryLevel {
        wire: Wire.percent
    }
}
"#,
        ),
        app(
            "domains/home/entities/reading.jadpo",
            r#"use shared/providers/acme_heating

entity Reading {
    id: Uuid
    taken_at: Instant
    temperature: AcmeHeating.RoomTemperature
    heating: Bool
    battery: AcmeHeating.BatteryLevel

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
"#,
        ),
        app(
            "domains/home/actions/keep_reading.jadpo",
            r#"use home/entities { Reading }
use shared/providers/acme_heating

/// Keeps what a thermostat reported.
action keep_reading(event: AcmeHeating.RoomReported) -> Reading {
    return Reading.create {
        set: {
            taken_at: event.taken_at
            temperature: event.temperature
            heating: event.heating
            battery: event.battery
        }
    }
}
"#,
        ),
        app(
            "domains/home/subscribers/room_reported.jadpo",
            r#"use home/actions { keep_reading }
use shared/providers/acme_heating

/// Keeps each reading a thermostat reports.
subscriber room_reported {
    on: AcmeHeating.RoomReported
    run: keep_reading(event)
}
"#,
        ),
    ]
}

struct Hooked {
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The home app, checked, with its migration and a test database of its
/// own; `None` when live tests are skipped.
fn hooked() -> Option<Hooked> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wr1-webhook");
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in hook_files() {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("write");
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let out = crate::support::cli::Jadpo::default()
            .dated_at(T0 / 1000)
            .var("NO_COLOR", "1")
            .test_database()
            .run(&root, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let variables = |name: &str| -> Option<String> {
        match name {
            "HEATING_API_KEY" => Some("hk_test".into()),
            "HEATING_ENVIRONMENT" => Some("sandbox".into()),
            "HEATING_WEBHOOK_SECRET" => Some(HOOK_SECRET.into()),
            _ => None,
        }
    };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    let program = Program::new(prepared).with_config(&values);
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    Some(Hooked {
        program,
        _databases: databases,
        url,
    })
}

/// A delivery of `body`, signed as Stripe signs at `at`.
fn delivery(body: &str, at: i64) -> jadpo_runtime::http::Request {
    use crate::webhooks::{hex, hmac};
    let t = (at / 1000).to_string();
    let mac = hmac(HOOK_SECRET.as_bytes(), format!("{t}.{body}").as_bytes());
    jadpo_runtime::http::Request {
        method: "POST".into(),
        path: "/webhooks/heating".into(),
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("stripe-signature".into(), format!("t={t},v1={}", hex(&mac))),
        ],
        body: body.as_bytes().to_vec(),
        address: Some("192.0.2.10".into()),
        ..jadpo_runtime::http::Request::default()
    }
}

/// The thermostat's webhook event `{"ts": 1792400400.25, "temp_c": 21.5,
/// "heating": 1, "battery": 85}` decodes into an `Instant`, a
/// `Temperature`, a `Bool` and a `Percentage`, which its subscriber keeps;
/// one whose battery is past `BatteryLevel`'s `max:` is refused with the
/// field and the rule, and nothing is kept.
#[test]
fn a_webhooks_bare_numbers_are_read_into_its_event() {
    let Some(hooked) = hooked() else {
        return;
    };
    let harness = jadpo_test::host::Harness::postgres(&hooked.url)
        .at(T0)
        .random_from(0);
    let program = &hooked.program;
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let send = |body: &str| {
            let request = delivery(body, T0);
            let harness = &harness;
            async move {
                let app = program.app();
                let mut ctx = harness.ctx(program);
                let response =
                    jadpo_runtime::http::handle(&app, program, &mut ctx, &request, "req_test")
                        .await;
                (response, ctx.take_deferred())
            }
        };
        let (response, deferred) = send(
            r#"{"id":"evt_1","type":"room.reported","ts":1792400400.25,"temp_c":21.5,"heating":1,"battery":85}"#,
        )
        .await;
        assert_eq!(
            response.status,
            204,
            "{}",
            String::from_utf8_lossy(&response.body)
        );
        // The payload is the event as the contract writes it, under its
        // fields' `wire_name:` spellings.
        let payload = harness
            .rows("SELECT \"payload\"::text FROM \"jadpo_outbox\"")
            .await;
        let [jadpo_runtime::SqlValue::Text(payload)] = payload[0].as_slice() else {
            panic!("a payload: {payload:?}");
        };
        let payload: serde_json::Value = serde_json::from_str(payload).expect("JSON");
        assert_eq!(payload["ts"], "2026-10-19T09:00:00.250Z");
        assert_eq!(
            payload["temp_c"],
            serde_json::json!({"value": "294.65", "unit": "kelvin"})
        );
        assert_eq!(payload["heating"], true);
        assert_eq!(payload["battery"], "85%");
        let outcomes = jadpo_runtime::runner::run_deferred(program, &harness, deferred).await;
        assert!(
            matches!(outcomes.as_slice(), [jadpo_runtime::Outcome::Value(_)]),
            "{outcomes:?}"
        );
        let kept = harness
            .rows(
                "SELECT (extract(epoch FROM \"taken_at\") * 1000)::bigint::text, \"temperature\"::text, \"heating\"::text, \"battery\"::text FROM \"reading\"",
            )
            .await;
        assert_eq!(kept.len(), 1, "{kept:?}");
        let shown: Vec<String> = kept[0]
            .iter()
            .map(|value| match value {
                jadpo_runtime::SqlValue::Text(text) => text.clone(),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                "1792400400250".to_string(),
                "294.650".to_string(),
                "true".to_string(),
                "0.85".to_string(),
            ]
        );
        // A battery past its type's `max:`: refused, nothing kept.
        let (response, deferred) = send(
            r#"{"id":"evt_2","type":"room.reported","ts":1792400460,"temp_c":21.5,"heating":0,"battery":120}"#,
        )
        .await;
        assert_eq!(response.status, 422);
        let body = String::from_utf8_lossy(&response.body).to_string();
        assert!(body.contains("battery") && body.contains("max"), "{body}");
        assert!(deferred.is_empty());
        assert_eq!(
            harness
                .count("SELECT count(*) FROM \"jadpo_outbox\"")
                .await,
            1
        );
    });
}
