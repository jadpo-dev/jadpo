//! A Matter connection's fabric (area 11, "Making a fabric" and "Where it
//! runs"; area 14, "`jadpo matter`"; chunk MT1).
//!
//! `jadpo matter fabric new` writes a setting whose root, intermediate and
//! operational certificates a parser written apart from rs-matter,
//! `matter-cert`, reads and accepts as one chain, read here byte by byte
//! from the setting's own layout; the root key goes to its own file,
//! readable by its owner only and never written over, and is in neither
//! the setting nor anything printed. Against live PostgreSQL, two `jadpo
//! dev` servers of one app on one database hold the fabric one at a time:
//! the second waits as a standby, not ready and serving nothing, and takes
//! the fabric within ten seconds of the first stopping. `jadpo dev` with
//! no fabric set runs an empty stand-in. The database is the one
//! `JADPO_TEST_DATABASE_URL` names or one started from the machine's
//! PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips those.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64ct::{Base64UrlUnpadded, Encoding as _};
use jadpo_cli::{Output, run};
use jadpo_term::Environment;
use matter_cert::{CertificateChain, MatterCertificate, MatterTime, TrustAnchor, TrustedRoots};

use crate::http::Dev;

const PREFIX: &str = "jadpo-matter-fabric:1:";

const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n        }\n    }\n    events: {\n        store: main\n    }\n}\n";

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n    /// A setting that isn't a fabric.\n    greeting: Text {\n        default: \"hello\"\n    }\n}\n";

const LAMP: &str = "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

/// A project with one Matter connection, its migration written.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("matter-mt1-{name}"));
    let _ = fs::remove_dir_all(&root);
    write(&root, "app.jadpo", APP);
    write(&root, "config.jadpo", CONFIG);
    write(&root, "domains/lighting/entities/lamp.jadpo", LAMP);
    let migrated = jadpo(&root, &["migrate", "new", "initial"], false);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    root
}

fn jadpo(cwd: &Path, args: &[&str], stdout_terminal: bool) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1798156800")
        .with_var("NO_COLOR", "1")
        .with_var("HOME", cwd.to_str().expect("a path"));
    run(
        &args,
        &env.with_terminals(false, stdout_terminal, false)
            .with_cwd(cwd),
    )
}

/// The value `.env.local` gives `variable`.
fn local(root: &Path, variable: &str) -> Option<String> {
    let text = fs::read_to_string(root.join(".env.local")).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix(&format!("{variable}="))
            .map(|value| value.trim_matches('"').to_string())
    })
}

/// What a fabric's setting holds, read from its layout alone: version,
/// fabric id, vendor, Jadpo's node id, the group key, the intermediate
/// and Jadpo's own private keys, then the root, intermediate and
/// operational certificates, each after its length.
struct Read {
    fabric_id: u64,
    vendor_id: u16,
    bytes: Vec<u8>,
    certificates: [Vec<u8>; 3],
}

fn read(setting: &str) -> Read {
    let encoded = setting.strip_prefix(PREFIX).expect("a fabric's setting");
    let bytes = Base64UrlUnpadded::decode_vec(encoded).expect("Base64url");
    assert_eq!(bytes[0], 1, "version 1");
    let fabric_id = u64::from_be_bytes(bytes[1..9].try_into().expect("8 bytes"));
    let vendor_id = u16::from_be_bytes(bytes[9..11].try_into().expect("2 bytes"));
    let mut at = 1 + 8 + 2 + 8 + 16 + 32 + 32;
    let mut certificates: [Vec<u8>; 3] = Default::default();
    for certificate in &mut certificates {
        let length = usize::from(u16::from_be_bytes(
            bytes[at..at + 2].try_into().expect("2 bytes"),
        ));
        at += 2;
        *certificate = bytes[at..at + length].to_vec();
        at += length;
    }
    assert_eq!(at, bytes.len(), "nothing after the certificates");
    Read {
        fabric_id,
        vendor_id,
        bytes,
        certificates,
    }
}

/// The DER of a PEM file's one block.
fn pem_der(pem: &str) -> Vec<u8> {
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64ct::Base64::decode_vec(&body).expect("Base64")
}

#[test]
fn fabric_new_writes_a_chain_an_independent_parser_accepts_and_no_root_key() {
    let root = project("new");
    let made = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/home-fabric-root.pem",
        ],
        false,
    );
    // `--root-key` names a file in a folder that doesn't exist yet.
    assert_ne!(made.code, 0, "{}{}", made.stdout, made.stderr);
    assert!(
        made.stderr.contains("toolchain.artifact_write_failed"),
        "{}{}",
        made.stdout,
        made.stderr
    );
    assert_eq!(local(&root, "HOME_FABRIC"), None, "nothing written");
    fs::create_dir_all(root.join("keys")).expect("keys");
    let made = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/home-fabric-root.pem",
        ],
        false,
    );
    assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    let setting = local(&root, "HOME_FABRIC").expect("the setting in .env.local");
    let fabric = read(&setting);
    assert_ne!(fabric.fabric_id, 0);
    assert_eq!(fabric.vendor_id, 0xFFF1);
    let fabric_hex = format!("{:016X}", fabric.fabric_id);
    assert_eq!(
        made.stdout,
        format!(
            "  fabric: {fabric_hex}\n  vendor: 0xFFF1, a test vendor ID\n  setting: HOME_FABRIC in .env.local\n  root key: ~/keys/home-fabric-root.pem, readable by you only\n\nalert: The root key is in the project's folder: move it out, so it is never committed\n\nmade: fabric home_fabric\n\nnext: jadpo matter pair  pairs its first device\n"
        )
    );
    // The three certificates, as another implementation reads them: one
    // chain from Jadpo's own certificate to the root, now and long after.
    let [root_cert, icac, noc] = fabric
        .certificates
        .clone()
        .map(|tlv| MatterCertificate::from_tlv(&tlv).expect("matter-cert reads it"));
    let mut roots = TrustedRoots::new();
    roots.add(TrustAnchor::from_root_cert(&root_cert));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs();
    for at in [now, now + 20 * 365 * 24 * 60 * 60] {
        CertificateChain::new(&[noc.clone(), icac.clone()])
            .validate(&roots, MatterTime::from_unix_secs(at))
            .unwrap_or_else(|error| panic!("one chain at {at}: {error:?}"));
    }
    for cert in [&root_cert, &icac, &noc] {
        assert_eq!(cert.subject().fabric_id(), Some(fabric.fabric_id));
    }
    // The root key: in its own file, its owner's alone, the root
    // certificate's key, and nowhere in the setting or the output.
    let key_path = root.join("keys/home-fabric-root.pem");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(&key_path)
            .expect("written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let pem = fs::read_to_string(&key_path).expect("the root key");
    assert!(pem.starts_with("-----BEGIN PRIVATE KEY-----"), "PKCS #8");
    let der = pem_der(&pem);
    let public = root_cert.public_key().as_bytes();
    assert!(
        der.windows(public.len()).any(|window| window == public),
        "the file holds the root certificate's key pair"
    );
    let scalar_at = der
        .windows(5)
        .position(|window| window == [0x02, 0x01, 0x01, 0x04, 0x20])
        .expect("an EC private key")
        + 5;
    let scalar = &der[scalar_at..scalar_at + 32];
    assert!(
        !fabric.bytes.windows(32).any(|window| window == scalar),
        "the setting holds no root key"
    );
    for printed in [&made.stdout, &made.stderr] {
        assert!(!printed.contains(&setting[PREFIX.len()..PREFIX.len() + 40]));
        assert!(!printed.contains("PRIVATE KEY"));
    }

    // Neither is ever replaced: the setting strands every device paired
    // with it, the root key is the one way to a new intermediate key.
    let again = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/second-root.pem",
        ],
        false,
    );
    assert!(
        again.stderr.contains("cli.config_generate_refused"),
        "{}{}",
        again.stdout,
        again.stderr
    );
    assert!(!root.join("keys/second-root.pem").exists());
    assert_eq!(
        local(&root, "HOME_FABRIC").as_deref(),
        Some(setting.as_str())
    );
    let elsewhere = project("new-root-kept");
    fs::create_dir_all(elsewhere.join("keys")).expect("keys");
    fs::write(elsewhere.join("keys/root.pem"), "kept").expect("a file");
    let kept = jadpo(
        &elsewhere,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/root.pem",
        ],
        false,
    );
    assert!(
        kept.stderr.contains("cli.matter_arguments"),
        "{}{}",
        kept.stdout,
        kept.stderr
    );
    assert_eq!(
        fs::read_to_string(elsewhere.join("keys/root.pem")).expect("kept"),
        "kept"
    );
    assert_eq!(local(&elsewhere, "HOME_FABRIC"), None);
}

/// At a terminal, the screen area 11's "Making a fabric" shows.
#[test]
fn fabric_new_shows_what_it_made_at_a_terminal() {
    let root = project("terminal");
    let made = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "root.pem",
        ],
        true,
    );
    assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    let fabric = read(&local(&root, "HOME_FABRIC").expect("the setting"));
    // Bold, the one style left with `NO_COLOR`, taken out.
    let shown = made
        .stdout
        .replace("\u{1b}[1m", "")
        .replace("\u{1b}[0m", "");
    assert_eq!(
        shown,
        format!(
            "  fabric    {:016X}\n  vendor    0xFFF1, a test vendor ID\n  setting   HOME_FABRIC in .env.local\n  root key  ~/root.pem, readable by you only\n\n▲ alert  The root key is in the project's folder: move it out, so it is never\n  committed\n\n✓ made  fabric home_fabric\n\n→ jadpo matter pair  pairs its first device\n",
            fabric.fabric_id
        )
    );
}

/// The root key outside the project, as area 11 shows, says nothing more.
#[test]
fn a_root_key_kept_outside_the_project_is_no_alert() {
    let root = project("outside");
    let keys = root.with_extension("keys");
    let _ = fs::remove_dir_all(&keys);
    fs::create_dir_all(&keys).expect("keys");
    let key = keys.join("root.pem");
    let made = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            key.to_str().expect("a path"),
        ],
        true,
    );
    assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    assert!(!made.stdout.contains("move it out"), "{}", made.stdout);
}

#[test]
fn fabric_new_writes_to_a_pipe_only() {
    let root = project("stdout");
    let args = [
        "matter",
        "fabric",
        "new",
        "home_fabric",
        "--root-key",
        "root.pem",
        "--vendor-id",
        "0x1234",
        "--stdout",
    ];
    // Never to a terminal, and never wrapped in JSON.
    let shown = jadpo(&root, &args, true);
    assert!(
        shown.stderr.contains("cli.config_generate_refused"),
        "{}",
        shown.stderr
    );
    let mut with_json = args.to_vec();
    with_json.push("--json");
    let wrapped = jadpo(&root, &with_json, false);
    assert!(
        wrapped.stdout.contains("cli.matter_arguments"),
        "{}{}",
        wrapped.stdout,
        wrapped.stderr
    );
    assert!(!root.join("root.pem").exists());
    let piped = jadpo(&root, &args, false);
    assert_eq!(piped.code, 0, "{}{}", piped.stdout, piped.stderr);
    assert_eq!(piped.stderr, "");
    let setting = piped.stdout.trim_end_matches('\n');
    assert_eq!(piped.stdout.lines().count(), 1);
    assert_eq!(read(setting).vendor_id, 0x1234);
    assert!(
        root.join("root.pem").exists(),
        "the root key still has its file"
    );
    assert_eq!(local(&root, "HOME_FABRIC"), None, "nothing in .env.local");
}

#[test]
fn fabric_new_names_a_fabric_setting_and_a_vendor() {
    let root = project("arguments");
    for (args, rule) in [
        (
            &["matter", "fabric", "new", "greeting", "--root-key", "r.pem"][..],
            "cli.matter_arguments",
        ),
        (
            &[
                "matter",
                "fabric",
                "new",
                "home_fabrik",
                "--root-key",
                "r.pem",
            ][..],
            "cli.matter_arguments",
        ),
        (
            &["matter", "fabric", "new", "home_fabric"][..],
            "cli.matter_arguments",
        ),
        (
            &[
                "matter",
                "fabric",
                "new",
                "home_fabric",
                "--root-key",
                "r.pem",
                "--vendor-id",
                "0",
            ][..],
            "cli.matter_arguments",
        ),
        (&["matter", "fabric", "renew"][..], "cli.matter_arguments"),
        (&["matter", "pear"][..], "cli.matter_arguments"),
        (
            &["matter", "fabric", "rotate"][..],
            "toolchain.not_built_yet",
        ),
        (
            &["matter", "share", "4c1e77a0"][..],
            "toolchain.not_built_yet",
        ),
        // Nothing running answers `log`.
        (&["matter", "log"][..], "matter.unavailable"),
        // A pairing code is typed at a hidden prompt, never piped in.
        (&["matter", "pair"][..], "cli.matter_arguments"),
    ] {
        let output = jadpo(&root, args, false);
        assert_ne!(output.code, 0, "{args:?}");
        assert!(
            output.stderr.contains(rule),
            "{args:?}: {}{}",
            output.stdout,
            output.stderr
        );
        assert!(!root.join("r.pem").exists(), "{args:?}");
    }
    // Nothing running answers `fabric show`.
    let shown = jadpo(&root, &["matter", "fabric", "show"], false);
    assert!(
        shown.stderr.contains("matter.unavailable"),
        "{}{}",
        shown.stdout,
        shown.stderr
    );
}

/// `/health/ready`'s status and the Matter connection's entry.
fn ready(dev: &Dev) -> (u16, serde_json::Value) {
    let reply = dev.send("GET", "/health/ready", &[], "");
    let body = reply.json();
    (reply.status, body["integrations"]["home"].clone())
}

/// Waits until `dev`'s `/health/ready` answers `status`, at most `within`.
fn until_ready(dev: &Dev, status: u16, within: Duration) -> (Duration, serde_json::Value) {
    let started = Instant::now();
    loop {
        let (now, home) = ready(dev);
        if now == status {
            return (started.elapsed(), home);
        }
        assert!(
            started.elapsed() < within,
            "/health/ready stayed {now}, not {status}: {home}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_second_server_waits_as_a_standby_and_takes_the_fabric() {
    if std::env::var_os("JADPO_SKIP_POSTGRES").is_some() {
        return;
    }
    let first_root = project("standby-first");
    fs::create_dir_all(first_root.join("keys")).expect("keys");
    let made = jadpo(
        &first_root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/root.pem",
        ],
        false,
    );
    assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    let setting = local(&first_root, "HOME_FABRIC").expect("a fabric");
    // A second server of the same app: its files, its fabric, its
    // database.
    let second_root = project("standby-second");
    // The same migrations as the first, not its own written a minute later
    // under another name, which the shared database would refuse.
    let migrations = Path::new("database/migrations");
    fs::remove_dir_all(second_root.join(migrations)).expect("its own migrations");
    for entry in fs::read_dir(first_root.join(migrations)).expect("the first's migrations") {
        let entry = entry.expect("a migration");
        let to = second_root.join(migrations).join(entry.file_name());
        fs::create_dir_all(&to).expect("a migration's folder");
        for file in fs::read_dir(entry.path()).expect("a migration's files") {
            let file = file.expect("a file");
            fs::copy(file.path(), to.join(file.file_name())).expect("copied");
        }
    }
    write(
        &second_root,
        ".env.local",
        &format!("HOME_FABRIC=\"{setting}\"\n"),
    );
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");

    let first = Dev::start_on(&first_root, &url);
    let (_, home) = until_ready(&first, 200, Duration::from_secs(20));
    assert_eq!(home["fabric"], "held", "{home}");
    assert_eq!(home["devices"], 0);
    assert_eq!(home["reachable"], 0);
    let second = Dev::start_on(&second_root, &url);
    std::thread::sleep(Duration::from_secs(1));
    let (status, home) = ready(&second);
    assert_eq!(status, 503, "{home}");
    assert_eq!(home["fabric"], "standby", "{home}");
    // A standby serves nothing but its health checks.
    let refused = second.send("GET", "/lamps", &[], "");
    assert_eq!(refused.status, 503);
    assert_eq!(
        refused.json()["error"]["code"],
        "unavailable",
        "{}",
        refused.text()
    );
    assert_eq!(second.send("GET", "/health/live", &[], "").status, 200);
    // The first answers `jadpo matter fabric show`, and never a key.
    let shown = jadpo(&first_root, &["matter", "fabric", "show"], false);
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    let fabric = read(&setting);
    assert!(
        shown.stdout.starts_with(&format!(
            "  fabric: {:016X}\n  vendor: 0xFFF1, a test vendor ID\n  root: ",
            fabric.fabric_id
        )),
        "{}",
        shown.stdout
    );
    assert!(
        shown
            .stdout
            .ends_with("  next id: 2\n  devices: 0\n\nfabric home: held, 0 devices\n"),
        "{}",
        shown.stdout
    );
    let fingerprint = shown
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("  root: "))
        .expect("the root's fingerprint");
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    );
    assert!(
        !shown
            .stdout
            .contains(&setting[PREFIX.len()..PREFIX.len() + 40])
    );
    // The fabric's row, made once by the server that held it first.
    let rows = crate::deployable::rows(
        &url,
        "SELECT fabric_id, next_node_id FROM jadpo_matter_fabric",
    );
    assert_eq!(
        rows,
        [vec![format!("{:016X}", fabric.fabric_id), "2".to_string()]]
    );

    let stopped = Instant::now();
    drop(first);
    let (took, home) = until_ready(&second, 200, Duration::from_secs(10));
    assert!(
        stopped.elapsed() <= Duration::from_secs(10),
        "took the fabric {took:?} after the first stopped"
    );
    assert_eq!(home["fabric"], "held", "{home}");
    assert_ne!(second.send("GET", "/lamps", &[], "").status, 503);
}

#[test]
fn jadpo_dev_runs_an_empty_stand_in_with_no_fabric_set() {
    if std::env::var_os("JADPO_SKIP_POSTGRES").is_some() {
        return;
    }
    let root = project("stand-in");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = Dev::start_on(&root, &url);
    let (_, home) = until_ready(&dev, 200, Duration::from_secs(20));
    assert_eq!(home["fabric"], "no_fabric", "{home}");
    let shown = jadpo(&root, &["matter", "fabric", "show"], false);
    assert_eq!(
        shown.stdout,
        "No fabric: home runs an empty stand-in\n\nnext: jadpo matter fabric new home_fabric --root-key <file>  makes one\n",
        "{}",
        shown.stderr
    );
}
