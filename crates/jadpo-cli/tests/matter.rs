//! A Matter connection's fabric (area 11, "Making a fabric" and "Where it
//! runs"; area 14, "`jadpo matter`"; chunk MT1).
//!
//! `jadpo matter fabric new` writes a setting whose root, intermediate and
//! operational certificates a parser written apart from rs-matter,
//! `matter-cert`, reads and accepts as one chain, read here byte by byte
//! from the setting's own layout; the root key goes to its own file,
//! readable by its owner only and never written over, and is in neither
//! the setting nor anything printed. `fabric rotate` (chunk MT11) changes
//! every key in it and nothing a device knows the fabric by, and refused,
//! failed or killed at any moment it leaves one whole setting or the
//! other. Against live PostgreSQL, two `jadpo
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
        (&["matter", "fabric", "rotate"][..], "cli.matter_arguments"),
        (
            &["matter", "fabric", "rotate", "home_fabric"][..],
            "cli.matter_arguments",
        ),
        // A fabric keeps its vendor.
        (
            &[
                "matter",
                "fabric",
                "rotate",
                "home_fabric",
                "--root-key",
                "r.pem",
                "--vendor-id",
                "0x1234",
            ][..],
            "cli.matter_arguments",
        ),
        // Nothing to rotate.
        (
            &[
                "matter",
                "fabric",
                "rotate",
                "home_fabric",
                "--root-key",
                "r.pem",
            ][..],
            "cli.matter_arguments",
        ),
        (&["matter", "share"][..], "cli.matter_arguments"),
        (
            &["matter", "share", "4c1e77a0", "--window", "2"][..],
            "cli.matter_arguments",
        ),
        (
            &["matter", "share", "4c1e77a0", "--window", "16"][..],
            "cli.matter_arguments",
        ),
        (
            &["matter", "share", "4c1e77a0", "--window", "ten"][..],
            "cli.matter_arguments",
        ),
        // Nothing running answers `share` or `log`.
        (&["matter", "share", "4c1e77a0"][..], "matter.unavailable"),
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

// --- fabric rotate ------------------------------------------------------------

/// `root`'s fabric made with its root key at `keys/root.pem`, and the
/// setting it was given.
fn made(root: &Path) -> String {
    fs::create_dir_all(root.join("keys")).expect("keys");
    let made = jadpo(
        root,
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
    local(root, "HOME_FABRIC").expect("a fabric")
}

const ROTATE: [&str; 6] = [
    "matter",
    "fabric",
    "rotate",
    "home_fabric",
    "--root-key",
    "keys/root.pem",
];

/// Whether `after` is `before` rotated, as an independent parser reads
/// both: the same fabric to every device on it, whichever of the two a
/// server shows, with other keys. `Err` what differs.
fn rotated(before: &str, after: &str) -> Result<(), String> {
    let (old, new) = (read(before), read(after));
    // The version, fabric id, vendor, node id and group key; then the
    // intermediate's key and Jadpo's own.
    if old.bytes[..35] != new.bytes[..35] || old.certificates[0] != new.certificates[0] {
        return Err("a device would know it as another fabric".to_string());
    }
    if old.bytes[35..67] == new.bytes[35..67] || old.bytes[67..99] == new.bytes[67..99] {
        return Err("it kept a key".to_string());
    }
    let parsed = |tlv: &Vec<u8>| MatterCertificate::from_tlv(tlv).expect("matter-cert reads it");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs();
    for (device, shown) in [(&old, &new), (&new, &old), (&new, &new)] {
        let mut roots = TrustedRoots::new();
        roots.add(TrustAnchor::from_root_cert(&parsed(
            &device.certificates[0],
        )));
        CertificateChain::new(&[
            parsed(&shown.certificates[2]),
            parsed(&shown.certificates[1]),
        ])
        .validate(&roots, MatterTime::from_unix_secs(now))
        .map_err(|error| format!("no chain to the root: {error:?}"))?;
    }
    Ok(())
}

#[test]
fn fabric_rotate_gives_new_keys_to_the_same_fabric() {
    let root = project("rotate");
    let before = made(&root);
    // Another setting beside it, kept as it was written.
    let text = fs::read_to_string(root.join(".env.local")).expect("the settings");
    fs::write(
        root.join(".env.local"),
        format!("# mine\nGREETING='hello there'\n{text}"),
    )
    .expect("written");
    let key = fs::read(root.join("keys/root.pem")).expect("the root key");
    let output = jadpo(&root, &ROTATE, true);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let after = local(&root, "HOME_FABRIC").expect("the setting");
    rotated(&before, &after).expect("rotated");
    let shown = output
        .stdout
        .replace("\u{1b}[1m", "")
        .replace("\u{1b}[0m", "");
    assert_eq!(
        shown,
        format!(
            "  fabric    {:016X}\n  vendor    0xFFF1, a test vendor ID\n  setting   HOME_FABRIC in .env.local\n  root key  ~/keys/root.pem\n\n▲ alert  The root key is in the project's folder: move it out, so it is never\n  committed\n\n✓ rotated  fabric home_fabric · its devices stay paired\n\n→ jadpo dev  uses the new keys once it is started again\n",
            read(&before).fabric_id
        )
    );
    let text = fs::read_to_string(root.join(".env.local")).expect("the settings");
    assert!(
        text.starts_with("# mine\nGREETING='hello there'\n"),
        "{text}"
    );
    assert_eq!(fs::read(root.join("keys/root.pem")).expect("kept"), key);

    // And again, in JSON, which names no key.
    let mut again = ROTATE.to_vec();
    again.push("--json");
    let output = jadpo(&root, &again, false);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let latest = local(&root, "HOME_FABRIC").expect("the setting");
    rotated(&after, &latest).expect("rotated again");
    rotated(&before, &latest).expect("the devices of the first setting too");
    let data: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    assert_eq!(data["data"]["variable"], "HOME_FABRIC", "{data}");
    for setting in [&before, &after, &latest] {
        assert!(
            !output
                .stdout
                .contains(&setting[PREFIX.len()..PREFIX.len() + 40])
        );
    }
}

/// A refusal, or a file that can't be written, leaves the setting byte for
/// byte as it was, and the app runs as it did.
#[test]
fn a_rotation_that_cant_be_done_changes_nothing() {
    let root = project("rotate-refused");
    let before = made(&root);
    let other = project("rotate-other");
    made(&other);
    fs::copy(other.join("keys/root.pem"), root.join("keys/other.pem")).expect("another's key");
    fs::write(root.join("keys/not.pem"), "not a key").expect("not a key");
    fs::write(root.join("keys/long.pem"), vec![b'-'; 1 << 20]).expect("a long file");
    let text = fs::read(root.join(".env.local")).expect("the settings");
    for (file, says) in [
        ("keys/other.pem", "another fabric's root key"),
        ("keys/not.pem", "holds no root key"),
        ("keys/long.pem", "holds no root key"),
        ("keys", "holds no root key"),
        ("keys/none.pem", "couldn't be read"),
    ] {
        let output = jadpo(
            &root,
            &[
                "matter",
                "fabric",
                "rotate",
                "home_fabric",
                "--root-key",
                file,
            ],
            false,
        );
        assert_eq!(output.code, 2, "{file}: {}", output.stdout);
        assert!(
            output.stderr.contains("cli.matter_arguments") && output.stderr.contains(says),
            "{file}: {}",
            output.stderr
        );
        assert_eq!(
            fs::read(root.join(".env.local")).expect("the settings"),
            text,
            "{file}"
        );
    }

    // The environment's value is the one the app reads, so the file isn't
    // written; into a pipe it is that one that is rotated.
    let theirs = local(&other, "HOME_FABRIC").expect("the other fabric");
    let from_environment = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let env = Environment::empty()
            .with_var("NO_COLOR", "1")
            .with_var("HOME_FABRIC", &theirs);
        run(
            &args,
            &env.with_terminals(false, false, false).with_cwd(&root),
        )
    };
    let output = from_environment(&ROTATE);
    assert!(
        output.stderr.contains("cli.config_generate_refused"),
        "{}{}",
        output.stdout,
        output.stderr
    );
    let mut piped = ROTATE.to_vec();
    piped[5] = "keys/other.pem";
    piped.push("--stdout");
    let output = from_environment(&piped);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    rotated(&theirs, output.stdout.trim_end_matches('\n')).expect("the environment's, rotated");
    assert_eq!(
        fs::read(root.join(".env.local")).expect("the settings"),
        text
    );

    // A folder nothing can be written in.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |mode| fs::set_permissions(&root, fs::Permissions::from_mode(mode));
        mode(0o555).expect("read only");
        // Root writes anywhere.
        let held = fs::write(root.join("probe"), "").is_err();
        let output = jadpo(&root, &ROTATE, false);
        mode(0o755).expect("writable");
        if held {
            assert_eq!(output.code, 1, "{}", output.stdout);
            assert!(
                output.stderr.contains("configuration.local_write_failed"),
                "{}",
                output.stderr
            );
            assert_eq!(
                fs::read(root.join(".env.local")).expect("the settings"),
                text
            );
        }
    }
    assert_eq!(
        local(&root, "HOME_FABRIC").as_deref(),
        Some(before.as_str())
    );
}

#[test]
fn fabric_rotate_writes_to_a_pipe_only() {
    let root = project("rotate-stdout");
    let before = made(&root);
    let mut args = ROTATE.to_vec();
    args.push("--stdout");
    let shown = jadpo(&root, &args, true);
    assert!(
        shown.stderr.contains("cli.config_generate_refused"),
        "{}{}",
        shown.stdout,
        shown.stderr
    );
    let mut with_json = args.clone();
    with_json.push("--json");
    let wrapped = jadpo(&root, &with_json, false);
    assert!(
        wrapped.stdout.contains("cli.matter_arguments"),
        "{}{}",
        wrapped.stdout,
        wrapped.stderr
    );
    let piped = jadpo(&root, &args, false);
    assert_eq!(piped.code, 0, "{}{}", piped.stdout, piped.stderr);
    assert_eq!(piped.stderr, "");
    rotated(&before, piped.stdout.trim_end_matches('\n')).expect("rotated");
    // The value it replaces is the reader's to replace.
    assert_eq!(
        local(&root, "HOME_FABRIC").as_deref(),
        Some(before.as_str())
    );
}

/// `jadpo matter fabric rotate` killed with no warning, at moments spread
/// over the whole of a run and as it writes the setting: what it leaves is
/// always a fabric every device paired before answers, the one it had or
/// the next, never part of one, and the next run goes on from there. What
/// was being written holds the fabric's keys, so git never lists it.
#[cfg(unix)]
#[test]
fn a_rotation_killed_at_any_moment_leaves_a_whole_setting() {
    let root = project("rotate-killed");
    let first = made(&root);
    let start = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_jadpo"))
            .args(ROTATE)
            .current_dir(&root)
            .env_remove("HOME_FABRIC")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("jadpo starts")
    };
    let began = Instant::now();
    assert!(start().wait().expect("it ends").success());
    let whole = began.elapsed();
    let mut held = local(&root, "HOME_FABRIC").expect("the setting");
    rotated(&first, &held).expect("rotated");
    let writing = root.join(".env.local.jadpo-new/.env.local");
    let git = |args: &[&str]| {
        let ran = std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
            .output()
            .expect("git runs");
        assert!(ran.status.success(), "git {args:?}");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    };
    git(&["init", "--quiet"]);
    const KILLS: u32 = 12;
    for at in 0..KILLS {
        let _ = fs::remove_file(&writing);
        let mut run = start();
        if at % 2 == 0 {
            std::thread::sleep(whole * at / KILLS);
        } else {
            // The new setting is being written beside the old one.
            while !writing.exists() && matches!(run.try_wait(), Ok(None)) {
                std::hint::spin_loop();
            }
        }
        let _ = run.kill();
        let _ = run.wait();
        let listed = git(&["status", "--porcelain", "--untracked-files=all"]);
        assert!(!listed.contains(".env.local"), "killed at {at}: {listed}");
        let left = local(&root, "HOME_FABRIC").expect("a setting is left");
        if left != held {
            rotated(&held, &left).unwrap_or_else(|why| panic!("killed at {at}: {why}"));
            rotated(&first, &left).unwrap_or_else(|why| panic!("killed at {at}: {why}"));
            held = left;
        }
    }
    assert!(start().wait().expect("it ends").success());
    rotated(&held, &local(&root, "HOME_FABRIC").expect("the setting")).expect("it goes on");
    assert!(!root.join(".env.local.jadpo-new").exists());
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
    if !jadpo_test::live() {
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
    if !jadpo_test::live() {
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
