//! `jadpo matter` (area 11, "Making a fabric"; area 14, "`jadpo
//! matter`"; chunks MT1 and MT11): `fabric new` makes a fabric's keys on
//! this machine, `fabric rotate` gives it a new intermediate key there, both
//! with no network, and `fabric show` asks the running app how its fabric
//! stands, through the socket it listens on
//! ([`jadpo_host_native::matter`]).
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, run unattended, so its assumptions are marked):
//!
//! - *Job.* Someone, or their coding agent, makes the keys of the fabric
//!   their app's devices will trust, once for each place the app runs, and
//!   later checks which fabric a running app holds. Mode: set up, then
//!   operate. What keeps the house safe is that the setting is on no
//!   screen and the root key is in one file, readable by its owner only,
//!   never written over and never in the setting.
//! - `fabric new <setting> --root-key <file>` prints what it made as
//!   fields: the fabric's id, the vendor ID (`0xFFF1, a test vendor ID`
//!   for the CSA's test vendors), where the setting went (its variable in
//!   `.env.local`, never its value) and where the root key went, `~` for
//!   the home folder, `readable by you only`. The footer is `✓ made
//!   fabric <setting>` and the one hint `→ jadpo matter pair  pairs its
//!   first device`, as area 11 shows. `--json` names the same, never a
//!   key. `--stdout` writes the setting alone to stdout for a pipe, refuses
//!   a terminal and `--json` (`cli.config_generate_refused` and
//!   `cli.matter_arguments`), as `jadpo config generate` does, and still
//!   writes the root key to its file.
//! - Refusals come before anything is made: a setting with a value already
//!   (`cli.config_generate_refused`, since replacing it strands every
//!   device paired with it), a root key file that exists (`cli.matter_arguments`,
//!   since a root key is never written over), a setting that isn't a
//!   `Matter.Fabric` and a vendor ID that isn't one (assumption: from
//!   `0x0001` to `0xFFFE`, hexadecimal with `0x` or decimal). The root key
//!   is written first; when the setting then can't be written, the root
//!   key file is removed again, so a retry starts clean.
//! - `fabric rotate <setting> --root-key <file>` prints the fields `fabric
//!   new` does, so the person sees that it is the same fabric, then `✓
//!   rotated  fabric <setting> · its devices stay paired`, the one thing
//!   they will worry about, and the hint `→ jadpo dev  uses the new keys
//!   once it is started again`, since a running app read its setting as it
//!   started. `--stdout` is `fabric new`'s. It asks nothing first
//!   (assumption: unlike `remove --forget`, nothing is lost, since every
//!   device answers either setting). Refusals come before anything is made
//!   and leave the setting as it was: one with no value (`cli.matter_arguments`),
//!   one the environment sets, which a value in `.env.local` wouldn't
//!   replace (`cli.config_generate_refused`), a root key file that can't be
//!   read, holds no key or is another fabric's (`cli.matter_arguments`).
//! - `fabric show` prints the fields area 14 names, `fabric`, `vendor`,
//!   `root` (the root certificate's SHA-256, 64 digits, so it fits whole),
//!   `next id` and `devices`, then a footer saying whether this server
//!   holds the fabric or waits as a standby: `✓ fabric home  held · 0
//!   devices` (assumption: `standby` is a fact, not a failure, since a
//!   standby is how a second server is meant to wait). `jadpo dev` with no
//!   fabric set answers `✓ No fabric  home runs an empty stand-in` and the
//!   hint that makes one. Nothing it prints is a key.
//!
//! ```text
//! $ jadpo matter fabric show
//!   fabric    5A3C9E01D2F4B687
//!   vendor    0xFFF1, a test vendor ID
//!   root      9c41e07b2d5a8f36c0e1b74a2f9d6385e7b0c4a1d29f8e6b3c57a0d4f1e8b263
//!   next id   2
//!   devices   0
//!
//! ✓ fabric home  held · 0 devices
//! ```

use std::path::{Path, PathBuf};

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_interp::Prepared;
use jadpo_runtime::config::Variables as _;
use jadpo_term::{Block, Fact, Json, Outcome, Screen};
use serde_json::{Value, json};

use crate::config::{Layered, SetArgs};
use crate::fmt::project_not_found;
use crate::local;
use crate::migrate::blocked;
use crate::run::{Call, Reply};

/// What `jadpo matter` does.
pub const COMMANDS: &[crate::table::Value] = &[
    crate::table::Value {
        name: "fabric",
        description: "Make the fabric's keys, or show it",
    },
    crate::table::Value {
        name: "devices",
        description: "List the fabric's devices",
    },
    crate::table::Value {
        name: "pair",
        description: "Pair a device from its code",
    },
    crate::table::Value {
        name: "remove",
        description: "Take a device off the fabric",
    },
    crate::table::Value {
        name: "share",
        description: "Open a device's pairing window for another app",
    },
    crate::table::Value {
        name: "read",
        description: "Read a cluster of a device, as the device sends it",
    },
    crate::table::Value {
        name: "log",
        description: "Show the command log",
    },
    crate::table::Value {
        name: "simulate",
        description: "Add a simulated device to `jadpo dev`",
    },
];

/// What `jadpo matter fabric` does.
const FABRIC_ACTIONS: [&str; 3] = ["new", "rotate", "show"];

/// The CSA's test vendor IDs, which other apps show as an unknown vendor.
const TEST_VENDORS: std::ops::RangeInclusive<u16> = 0xFFF1..=0xFFF4;

/// `jadpo matter <command> …`.
pub fn matter(call: &Call) -> Reply {
    let command = call.arguments.first().map(String::as_str);
    match command {
        Some("fabric") => fabric(call),
        Some("devices") => crate::matter_devices::devices(call),
        Some("pair") => crate::matter_devices::pair(call),
        Some("remove") => crate::matter_devices::remove(call),
        Some("read") => crate::matter_read::read(call),
        Some("log") => crate::matter_log::log(call),
        Some("simulate") => crate::matter_log::simulate(call),
        Some("share") => crate::matter_devices::share(call),
        Some(other) => {
            let names: Vec<&str> = COMMANDS.iter().map(|value| value.name).collect();
            Reply::failed(arguments(
                format!("`{other}` isn't something `jadpo matter` does"),
                format!(
                    "It does {}.",
                    crate::run::either(&crate::run::quoted(names.iter()))
                ),
                match jadpo_diag::nearest(other, names.iter().copied()) {
                    Some(near) => format!("Use `jadpo matter {near}`"),
                    None => "Run `jadpo matter fabric show` to see the app's fabric".to_string(),
                },
            ))
        }
        None => Reply::failed(arguments(
            "`jadpo matter` needs something to do".to_string(),
            "It makes a fabric's keys, `fabric new`, and shows the running app's, `fabric show`."
                .to_string(),
            "Run `jadpo matter fabric new <setting> --root-key <file>` to make one".to_string(),
        )),
    }
}

fn fabric(call: &Call) -> Reply {
    let action = call.arguments.get(1).map(String::as_str);
    let allowed: &[&str] = match action {
        Some("new") => &["--root-key", "--vendor-id", "--stdout"],
        Some("rotate") => &["--root-key", "--stdout"],
        Some("show") => &["--deployable"],
        _ => &[],
    };
    if let Some(given) = call
        .flags
        .iter()
        .copied()
        .chain(call.values.iter().map(|(flag, _)| *flag))
        .find(|given| !allowed.contains(given))
        && action.is_some_and(|action| FABRIC_ACTIONS.contains(&action))
    {
        let action = action.unwrap_or_default();
        return Reply::failed(arguments(
            format!("`jadpo matter fabric {action}` takes no `{given}`"),
            format!(
                "`jadpo matter fabric {action}` takes {}.",
                crate::run::either(&crate::run::quoted(allowed.iter()))
            ),
            format!("Run `jadpo matter fabric {action}` without `{given}`"),
        ));
    }
    match action {
        Some("new") => new(call),
        Some("show") => show(call),
        Some("rotate") => rotate(call),
        Some(other) => Reply::failed(arguments(
            format!("`{other}` isn't something `jadpo matter fabric` does"),
            "It makes a fabric's keys, `new`, gives it a new intermediate key, `rotate`, and shows the running app's, `show`.".to_string(),
            match jadpo_diag::nearest(other, FABRIC_ACTIONS.iter().copied()) {
                Some(near) => format!("Use `jadpo matter fabric {near}`"),
                None => "Run `jadpo matter fabric show`".to_string(),
            },
        )),
        None => Reply::failed(arguments(
            "`jadpo matter fabric` needs an action".to_string(),
            "It makes a fabric's keys, `new`, gives it a new intermediate key, `rotate`, and shows the running app's, `show`.".to_string(),
            "Run `jadpo matter fabric new <setting> --root-key <file>`, or `jadpo matter fabric show`".to_string(),
        )),
    }
}

// --- fabric new --------------------------------------------------------------

/// `jadpo matter fabric new <setting> --root-key <file>`.
fn new(call: &Call) -> Reply {
    let Some(setting) = call.arguments.get(2) else {
        return Reply::failed(arguments(
            "`jadpo matter fabric new` needs the setting".to_string(),
            "It writes the fabric's keys to one `Matter.Fabric` setting of `config { }`, so it needs to know which.".to_string(),
            "Run `jadpo matter fabric new <setting> --root-key <file>`".to_string(),
        ));
    };
    if call.arguments.len() > 3 {
        return Reply::failed(arguments(
            "`jadpo matter fabric new` takes one setting".to_string(),
            format!("It was given `{}`.", call.arguments[2..].join(" ")),
            format!("Run `jadpo matter fabric new {setting} --root-key <file>`"),
        ));
    }
    let Some(written_path) = call.value("--root-key") else {
        return Reply::failed(arguments(
            "`jadpo matter fabric new` needs `--root-key`".to_string(),
            "The root key signs the fabric's intermediate key and stays off the server, in a file of its own that you keep offline, so it needs to know where.".to_string(),
            format!("Run `jadpo matter fabric new {setting} --root-key <file>`"),
        ));
    };
    let vendor_id = match call.value("--vendor-id") {
        None => jadpo_matter::fabric::TEST_VENDOR_ID,
        Some(written) => match vendor(written) {
            Some(id) => id,
            None => {
                return Reply::failed(arguments(
                    format!("`{written}` isn't a vendor ID"),
                    "A vendor ID is the number the CSA gave your company, from `0x0001` to `0xFFFE`, in hexadecimal with `0x` or in decimal.".to_string(),
                    "Give your company's, such as `--vendor-id 0x1234`, or leave it out for the test one".to_string(),
                ));
            }
        },
    };
    let stdout = call.flag("--stdout");
    if stdout && let Some(refused) = not_a_pipe(call, "new", setting, written_path) {
        return refused;
    }
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("matter");
    };
    let loaded = jadpo_db::load(&root);
    if let Err(problems) = Prepared::load(&loaded.db, loaded.project) {
        return blocked(&loaded, &cwd, problems, "matter stopped");
    }
    let variable = match fabric_setting(&loaded, "new", setting) {
        Ok(variable) => variable,
        Err(reply) => return *reply,
    };
    if !stdout {
        let layered = match Layered::new(&root, &call.environment) {
            Ok(layered) => layered,
            Err(problem) => return Reply::failed(*problem),
        };
        // Replacing a fabric leaves every device paired with it trusting
        // keys no app holds (area 11, "Making a fabric").
        if layered.variable(&variable).is_some() {
            return Reply::failed(
                Diagnostic::new(
                    &rule::CLI_CONFIG_GENERATE_REFUSED,
                    format!("`{variable}` already has a value, so `jadpo matter fabric new` leaves it alone"),
                )
                .reason("Replacing a fabric's setting leaves every device paired with it unreachable until each is reset and paired again.")
                .next_for(
                    format!(
                        "Keep the fabric `{variable}` holds; to start again with no devices, delete its line from `{}` yourself",
                        local::FILE
                    ),
                    Decider::Human,
                ),
            );
        }
    }
    let path = given_path(&cwd, written_path);
    if path.exists() {
        return Reply::failed(root_key_exists(written_path));
    }
    let now = jadpo_host_native::matter::now_unix();
    let (fabric, root_key) = match jadpo_matter::new_fabric(vendor_id, now) {
        Ok(made) => made,
        Err(jadpo_matter::FabricError::Randomness) => {
            return Reply::failed(crate::config::no_randomness());
        }
        Err(error) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    "The fabric's keys couldn't be made",
                )
                .reason(format!("Making them failed: {error}."))
                .next_for("Run the command again", Decider::Agent),
            );
        }
    };
    match root_key.write_new(&path) {
        Ok(()) => {}
        Err(jadpo_matter::RootKeyError::Exists) => {
            return Reply::failed(root_key_exists(written_path));
        }
        Err(error) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    format!("The root key couldn't be written to `{written_path}`"),
                )
                .reason(format!("Writing it failed: {error}."))
                .next_for(
                    "Name a file in a folder that exists and you can write to",
                    Decider::Agent,
                ),
            );
        }
    }
    let text = fabric.to_setting();
    if stdout {
        return Reply::Pipe(format!("{}\n", text.as_str()));
    }
    let args = SetArgs {
        root: root.clone(),
        field: setting.clone(),
        choice: jadpo_term::ColorChoice::Auto,
    };
    if let Err(problem) = crate::config::store(&args, &text) {
        // A root key with no setting signs nothing: a retry starts clean.
        let _ = std::fs::remove_file(&path);
        return Reply::failed(*problem);
    }
    let kept = Kept {
        setting,
        variable: &variable,
        root: &root,
        path: &path,
        home: call.environment.var("HOME"),
    };
    let screen = kept
        .screen(&fabric, ", readable by you only")
        .with(Block::summary(
            Outcome::Success,
            "made",
            vec![Fact::plain(format!("fabric {setting}"))],
        ))
        .with(Block::hint("jadpo matter pair", "pairs its first device"));
    Reply::screen(screen, kept.json(&fabric))
}

/// Why `fabric <action> --stdout` can't write the setting where it was
/// asked to: only into a pipe, and never in a document.
fn not_a_pipe(call: &Call, action: &str, setting: &str, written_path: &str) -> Option<Reply> {
    if call.json {
        return Some(Reply::failed(arguments(
            format!("`jadpo matter fabric {action} --stdout` can't write JSON"),
            "It writes the setting and nothing else into a pipe, and a document wrapping it would be kept by whatever reads it.".to_string(),
            "Leave out `--json`, and pipe it into your secret manager".to_string(),
        )));
    }
    call.environment.stdout_terminal.then(|| {
        Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_GENERATE_REFUSED,
                format!("`jadpo matter fabric {action} --stdout` writes a fabric's keys, and this is a terminal"),
            )
            .reason("The setting holds the keys that sign every device in; on a screen it reaches scrollback, screen shares and a coding agent's context, so `--stdout` writes it only into a pipe.")
            .next_for(
                format!(
                    "Pipe it into your secret manager, `jadpo matter fabric {action} {setting} --root-key {written_path} --stdout | <your secret manager>`, or leave out `--stdout` to keep it in `{}`",
                    local::FILE
                ),
                Decider::Human,
            ),
        )
    })
}

/// Where a fabric's setting and its root key are kept, as `fabric new` and
/// `fabric rotate` say it.
struct Kept<'a> {
    setting: &'a str,
    variable: &'a str,
    /// The project's folder.
    root: &'a Path,
    /// The root key's file.
    path: &'a Path,
    home: Option<&'a str>,
}

impl Kept<'_> {
    /// `fabric`'s id and vendor and where both are, `after` following the
    /// root key's file, with an alert for one that could be committed.
    fn screen(&self, fabric: &jadpo_matter::Fabric, after: &str) -> Screen {
        let summary = fabric.summary();
        let mut screen = Screen::new().with(Block::Fields(vec![
            ("fabric".to_string(), summary.fabric_id.clone()),
            ("vendor".to_string(), vendor_words(summary.vendor_id)),
            (
                "setting".to_string(),
                format!("{} in {}", self.variable, local::FILE),
            ),
            (
                "root key".to_string(),
                format!("{}{after}", home_relative(self.path, self.home)),
            ),
        ]));
        if in_folder(self.path, self.root) {
            screen.push(Block::Alerts(vec![
                "The root key is in the project's folder: move it out, so it is never committed"
                    .to_string(),
            ]));
        }
        screen
    }

    fn json(&self, fabric: &jadpo_matter::Fabric) -> Json {
        let summary = fabric.summary();
        Json::object([
            ("setting", Json::from(self.setting)),
            ("variable", Json::from(self.variable)),
            ("file", Json::from(local::FILE)),
            ("fabric_id", Json::from(summary.fabric_id.as_str())),
            ("vendor_id", Json::from(u32::from(summary.vendor_id))),
            (
                "root_fingerprint",
                Json::from(summary.root_fingerprint.as_str()),
            ),
            (
                "root_key",
                Json::from(self.path.display().to_string().as_str()),
            ),
        ])
    }
}

// --- fabric rotate -----------------------------------------------------------

/// `jadpo matter fabric rotate <setting> --root-key <file>`.
///
/// It asks no device and no app anything: a device trusts the root, which
/// stays, so it answers the old setting and the new, and the only thing
/// that changes hands is the setting. That is written last, whole or not at
/// all ([`local::write`]), so a rotation cut off anywhere leaves a setting
/// every device answers.
fn rotate(call: &Call) -> Reply {
    let Some(setting) = call.arguments.get(2) else {
        return Reply::failed(arguments(
            "`jadpo matter fabric rotate` needs the setting".to_string(),
            "It gives the fabric one `Matter.Fabric` setting holds a new intermediate key, so it needs to know which.".to_string(),
            "Run `jadpo matter fabric rotate <setting> --root-key <file>`".to_string(),
        ));
    };
    if call.arguments.len() > 3 {
        return Reply::failed(arguments(
            "`jadpo matter fabric rotate` takes one setting".to_string(),
            format!("It was given `{}`.", call.arguments[2..].join(" ")),
            format!("Run `jadpo matter fabric rotate {setting} --root-key <file>`"),
        ));
    }
    let Some(written_path) = call.value("--root-key") else {
        return Reply::failed(arguments(
            "`jadpo matter fabric rotate` needs `--root-key`".to_string(),
            "The root key signs the new intermediate key, and only the file `jadpo matter fabric new` wrote holds it.".to_string(),
            format!("Run `jadpo matter fabric rotate {setting} --root-key <file>`"),
        ));
    };
    let stdout = call.flag("--stdout");
    if stdout && let Some(refused) = not_a_pipe(call, "rotate", setting, written_path) {
        return refused;
    }
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("matter");
    };
    let loaded = jadpo_db::load(&root);
    if let Err(problems) = Prepared::load(&loaded.db, loaded.project) {
        return blocked(&loaded, &cwd, problems, "matter stopped");
    }
    let variable = match fabric_setting(&loaded, "rotate", setting) {
        Ok(variable) => variable,
        Err(reply) => return *reply,
    };
    // Read once, so what is written replaces what was rotated: a file
    // saved meanwhile is refused as it is written.
    let mut file = match local::read(&root) {
        Ok(file) => file,
        Err(problem) => return Reply::failed(*problem),
    };
    let process = call
        .environment
        .var(&variable)
        .filter(|value| !value.is_empty());
    if process.is_some() && !stdout {
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_CONFIG_GENERATE_REFUSED,
                format!("`{variable}` is set in the environment, so `jadpo matter fabric rotate` leaves `{}` alone", local::FILE),
            )
            .reason(format!(
                "The app reads the environment before `{}`, so a new value there would go unused.",
                local::FILE
            ))
            .next_for(
                format!(
                    "Write it where the environment's value is kept, `jadpo matter fabric rotate {setting} --root-key {written_path} --stdout | <your secret manager>`"
                ),
                Decider::Human,
            ),
        );
    }
    let held = process.map(str::to_string).or_else(|| {
        file.values()
            .remove(&variable)
            .filter(|value| !value.is_empty())
    });
    let Some(held) = held.map(zeroize::Zeroizing::new) else {
        return Reply::failed(arguments(
            format!("`{variable}` has no value, so there is no fabric to rotate"),
            format!("Neither the environment nor `{}` sets it.", local::FILE),
            format!("Make a fabric with `jadpo matter fabric new {setting} --root-key <file>`"),
        ));
    };
    let now = jadpo_host_native::matter::now_unix();
    let fabric = match jadpo_matter::Fabric::from_setting(&held, now) {
        Ok(fabric) => fabric,
        Err(error) => {
            return Reply::failed(a_persons(
                format!("`{variable}` isn't a fabric `jadpo matter fabric new` made"),
                format!("Reading it failed: {error}."),
                format!(
                    "Give `{variable}` the setting its fabric was made with, from your backup or secret manager"
                ),
            ));
        }
    };
    let path = given_path(&cwd, written_path);
    let root_key = match jadpo_matter::RootKey::read(&path) {
        Ok(root_key) => root_key,
        Err(error) => return Reply::failed(root_key_unread(written_path, &error)),
    };
    if !root_key.is_root_of(&fabric) {
        return Reply::failed(a_persons(
            format!("`{written_path}` holds another fabric's root key"),
            format!(
                "The devices on fabric {} trust its own root key, so they would refuse what this one signs.",
                fabric.summary().fabric_id
            ),
            format!("Name the file `jadpo matter fabric new` wrote when it made `{variable}`"),
        ));
    }
    let rotated = match fabric.rotated(&root_key, now) {
        Ok(rotated) => rotated,
        Err(jadpo_matter::FabricError::Randomness) => {
            return Reply::failed(crate::config::no_randomness());
        }
        Err(error) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    "The fabric's new keys couldn't be made",
                )
                .reason(format!(
                    "Making them failed: {error}. `{variable}` is as it was."
                ))
                .next_for("Run the command again", Decider::Agent),
            );
        }
    };
    let text = rotated.to_setting();
    if stdout {
        return Reply::Pipe(format!("{}\n", text.as_str()));
    }
    file.set(&variable, &text);
    if let Err(problem) = local::write(&root, &file) {
        return Reply::failed(*problem);
    }
    let kept = Kept {
        setting,
        variable: &variable,
        root: &root,
        path: &path,
        home: call.environment.var("HOME"),
    };
    let screen = kept
        .screen(&rotated, "")
        .with(Block::summary(
            Outcome::Success,
            "rotated",
            vec![
                Fact::plain(format!("fabric {setting}")),
                Fact::plain("its devices stay paired"),
            ],
        ))
        .with(Block::hint(
            "jadpo dev",
            "uses the new keys once it is started again",
        ));
    Reply::screen(screen, kept.json(&rotated))
}

/// Why the root key at `written` can't be used, `error` saying what its
/// file is.
fn root_key_unread(written: &str, error: &jadpo_matter::RootKeyError) -> Diagnostic {
    let (message, reason) = match error {
        jadpo_matter::RootKeyError::Encoding => (
            format!("`{written}` holds no root key"),
            "A fabric's root key is a PEM file, `-----BEGIN PRIVATE KEY-----`, as `jadpo matter fabric new` writes it.".to_string(),
        ),
        error => (
            format!("The root key couldn't be read from `{written}`"),
            format!("Reading it failed: {error}."),
        ),
    };
    a_persons(
        message,
        reason,
        "Name the file `jadpo matter fabric new` wrote with `--root-key`".to_string(),
    )
}

/// The variable of `setting`, a `Matter.Fabric` setting of the project's
/// that `fabric <action>` writes, or why it isn't one.
fn fabric_setting(
    loaded: &jadpo_db::Loaded,
    action: &str,
    setting: &str,
) -> Result<String, Box<Reply>> {
    use jadpo_check::types::TypeView;
    let lookup = jadpo_check::lookups::Lookup::new(&loaded.db, loaded.project);
    let model = jadpo_check::config::config(&loaded.db, loaded.project);
    let Some(found) = model.setting(setting) else {
        let fabrics: Vec<String> = model
            .settings
            .iter()
            .filter(|found| {
                lookup.base_prim(&found.ty) == Some(jadpo_check::types::Prim::MatterFabric)
            })
            .map(|found| found.name.clone())
            .collect();
        return Err(Box::new(Reply::failed(arguments(
            format!("`{setting}` isn't a setting"),
            match fabrics.as_slice() {
                [] => "The project declares no `Matter.Fabric` setting.".to_string(),
                _ => format!(
                    "The project's `Matter.Fabric` settings are {}.",
                    crate::run::both(&crate::run::quoted(fabrics.iter()))
                ),
            },
            match fabrics.first() {
                Some(first) => format!("Use `{first}`"),
                None => "Declare one in `config.jadpo`, such as `home_fabric: Matter.Fabric`, and read it from the connection's `fabric:`".to_string(),
            },
        ))));
    };
    if lookup.base_prim(&found.ty) != Some(jadpo_check::types::Prim::MatterFabric) {
        return Err(Box::new(Reply::failed(arguments(
            format!("`{setting}` isn't a `Matter.Fabric` setting"),
            format!(
                "`jadpo matter fabric {action}` writes a fabric's keys to a setting of type `Matter.Fabric`; `{setting}` is `{}`.",
                found.ty
            ),
            "Name the setting the Matter connection's `fabric:` reads".to_string(),
        ))));
    }
    Ok(found.variable.clone())
}

/// Whether the file at `path` is in `folder`, links followed.
fn in_folder(path: &Path, folder: &Path) -> bool {
    let whole = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    whole(path).starts_with(whole(folder))
}

fn root_key_exists(written: &str) -> Diagnostic {
    arguments(
        format!("`{written}` already exists, and a root key is never written over"),
        "The root key is the one way to give the fabric a new intermediate key, so a file that may already hold one is left as it is.".to_string(),
        "Name a new file with `--root-key`".to_string(),
    )
}

/// A vendor ID as written: `0x` and hexadecimal, or decimal, from 1 to
/// 0xFFFE.
fn vendor(written: &str) -> Option<u16> {
    let parsed = match written
        .strip_prefix("0x")
        .or_else(|| written.strip_prefix("0X"))
    {
        Some(hex) => u16::from_str_radix(hex, 16).ok()?,
        None => written.parse::<u16>().ok()?,
    };
    (1..=0xFFFE).contains(&parsed).then_some(parsed)
}

/// How a vendor ID is said: `0xFFF1, a test vendor ID`, or `0x1234`.
fn vendor_words(id: u16) -> String {
    if TEST_VENDORS.contains(&id) {
        format!("0x{id:04X}, a test vendor ID")
    } else {
        format!("0x{id:04X}")
    }
}

/// `written`, from the folder the command runs in when it is relative.
fn given_path(cwd: &Path, written: &str) -> PathBuf {
    let path = Path::new(written);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    }
}

/// `path`, with the home folder written `~`.
fn home_relative(path: &Path, home: Option<&str>) -> String {
    if let Some(home) = home.filter(|home| !home.is_empty())
        && let Ok(rest) = path.strip_prefix(home)
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

// --- fabric show -------------------------------------------------------------

/// `jadpo matter fabric show`.
fn show(call: &Call) -> Reply {
    if call.arguments.len() > 2 {
        return Reply::failed(arguments(
            "`jadpo matter fabric show` takes nothing more".to_string(),
            format!("It was given `{}`.", call.arguments[2..].join(" ")),
            "Run `jadpo matter fabric show`".to_string(),
        ));
    }
    let app = match crate::matter_devices::app(call, "fabric show") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let mut answer = Value::Null;
    if let Err(problem) = crate::matter_devices::ask(
        &app,
        "fabric show",
        &json!({"do": "fabric show"}),
        &mut |value| {
            answer = value;
            false
        },
    ) {
        return Reply::failed(*problem);
    }
    if let Some(code) = answer.get("refused").and_then(Value::as_str) {
        let message = answer
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or(code);
        return Reply::failed(unavailable(
            format!(
                "{} couldn't show its fabric",
                crate::matter_devices::running(&app.whose)
            ),
            format!("{message}."),
            "Run `jadpo matter fabric show` again once it has started".to_string(),
            Decider::Human,
        ));
    }
    let shown = answer.get("fabric").cloned().unwrap_or(Value::Null);
    let setting = app
        .setting
        .clone()
        .unwrap_or_else(|| "<setting>".to_string());
    Reply::screen(
        shown_screen(&shown, &setting),
        crate::telemetry::to_json(&json!({ "fabric": shown })),
    )
}

/// The screen of what the running app said of its fabric, `shown`, whose
/// setting is `setting`.
fn shown_screen(shown: &Value, setting: &str) -> Screen {
    let connection = shown["connection"].as_str().unwrap_or_default();
    let standing = shown["standing"].as_str().unwrap_or_default();
    if standing == jadpo_std::matter::Standing::NoFabric.name() {
        return Screen::new()
            .with(Block::summary(
                Outcome::Success,
                "No fabric",
                vec![Fact::plain(format!("{connection} runs an empty stand-in"))],
            ))
            .with(Block::hint(
                format!("jadpo matter fabric new {setting} --root-key <file>"),
                "makes one",
            ));
    }
    let devices = shown["devices"].as_i64().unwrap_or_default();
    let vendor = shown["vendor_id"]
        .as_u64()
        .and_then(|id| u16::try_from(id).ok())
        .map(vendor_words)
        .unwrap_or_default();
    let fields = vec![
        (
            "fabric".to_string(),
            shown["fabric_id"].as_str().unwrap_or_default().to_string(),
        ),
        ("vendor".to_string(), vendor),
        (
            "root".to_string(),
            shown["root_fingerprint"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
        ),
        (
            "next id".to_string(),
            shown["next_node_id"]
                .as_i64()
                .unwrap_or_default()
                .to_string(),
        ),
        ("devices".to_string(), devices.to_string()),
    ];
    let held = match standing {
        "held" => "held",
        _ => "standby",
    };
    Screen::new()
        .with(Block::Fields(fields))
        .with(Block::summary(
            Outcome::Success,
            format!("fabric {connection}"),
            vec![
                Fact::plain(held),
                Fact::plain(crate::package::plural(
                    usize::try_from(devices).unwrap_or(0),
                    "device",
                    "devices",
                )),
            ],
        ))
}

fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_MATTER_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

/// As [`arguments`], for what only the person who keeps the fabric's keys
/// can put right.
fn a_persons(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_MATTER_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Human)
}

fn unavailable(message: String, reason: String, next: String, decider: Decider) -> Diagnostic {
    Diagnostic::new(&rule::MATTER_UNAVAILABLE, message)
        .reason(reason)
        .next_for(next, decider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vendor_id_is_hexadecimal_or_decimal() {
        assert_eq!(vendor("0xFFF1"), Some(0xFFF1));
        assert_eq!(vendor("0x1234"), Some(0x1234));
        assert_eq!(vendor("4660"), Some(0x1234));
        for not in ["0", "0x0", "0xFFFF", "65535", "0x10000", "acme", "", "0x"] {
            assert_eq!(vendor(not), None, "{not}");
        }
        assert_eq!(vendor_words(0xFFF1), "0xFFF1, a test vendor ID");
        assert_eq!(vendor_words(0x1234), "0x1234");
    }

    #[test]
    fn the_home_folder_is_written_as_a_tilde() {
        assert_eq!(
            home_relative(Path::new("/home/sam/keys/root.pem"), Some("/home/sam")),
            "~/keys/root.pem"
        );
        assert_eq!(
            home_relative(Path::new("/srv/keys/root.pem"), Some("/home/sam")),
            "/srv/keys/root.pem"
        );
    }
}
