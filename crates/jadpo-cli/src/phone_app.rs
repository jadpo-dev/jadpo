//! `jadpo pages android` (area 22, "An app for Android"; chunk PG24): writes
//! the project of an app that draws the application's pages with an Android
//! phone's own buttons, lists and questions.
//!
//! The app itself is the same for everyone: `android/`, in this crate, whose
//! Kotlin reads any page as data. What is the application's own is written
//! beside it: what a phone knows it by, where its site is, its colours and
//! icon, and its words in each language. So the project needs no Jadpo to
//! build, only Android's own tools.
//!
//! It goes into `build/android`, which is Jadpo's to rewrite. What a build
//! there left behind is kept and a file that hasn't changed isn't touched, so
//! the next build does only what is new.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use jadpo_diag::{Diagnostic, rule};
use jadpo_plan::phone_app::AndroidApp;
use jadpo_std::pages::{AppLinks, PageSegment};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};

use crate::run::{Call, Reply, Text};

// `ANDROID`: each file's path and bytes (build.rs).
include!(concat!(env!("OUT_DIR"), "/android.rs"));

/// Where the project is written, from the application's root.
const FOLDER: &str = "build/android";

/// Where `jadpo dev` serves the pages, and the phone reaches them once it is
/// told to by `adb reverse`.
const DEV: &str = "http://localhost:3000";

/// What a build leaves in the project, and what Android Studio keeps there.
const LEFT: [&str; 6] = [
    ".gradle",
    ".idea",
    ".kotlin",
    "build",
    "app/build",
    "local.properties",
];

const ICON: &str = "app/src/main/res/drawable/app_icon.xml";
const MANIFEST: &str = "app/src/main/AndroidManifest.xml";
const PICTURE: &str = "app/src/main/res/drawable-nodpi/app_picture.png";

fn arguments(
    message: impl Into<String>,
    reason: impl Into<String>,
    next: impl Into<String>,
) -> Diagnostic {
    Diagnostic::new(&rule::CLI_PAGES_ARGUMENTS, message.into())
        .reason(reason.into())
        .next(next.into())
}

/// `jadpo pages android [--site <address>]`.
pub(crate) fn android(call: &Call) -> Reply {
    if let Some(extra) = call.arguments.get(1) {
        return Reply::failed(arguments(
            format!("`jadpo pages android` takes no `{extra}`"),
            "It makes one app, of every page Android has.",
            "Run `jadpo pages android`",
        ));
    }
    let site = match call.value("--site") {
        None => DEV.to_string(),
        Some(given) => match site(given) {
            Some(site) => site,
            None => {
                return Reply::failed(arguments(
                    format!("`{given}` isn't a site an app can be of"),
                    "`--site` is where your pages are served: `https://` and a host, with nothing after it. Only this machine's own `http://localhost` needs no `https://`.",
                    "Write it like `--site https://shop.example.com`",
                ));
            }
        },
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("pages android");
    };
    let loaded = jadpo_db::load(&root);
    let (db, project) = (&loaded.db, loaded.project);
    let problems = jadpo_check::check(db, project);
    if !problems.is_empty() {
        return crate::migrate::blocked(&loaded, &cwd, problems, "pages android stopped");
    }
    if jadpo_check::phone_apps::phone_apps(db, project)
        .android
        .is_none()
    {
        return Reply::failed(arguments(
            "This application has no app for Android",
            "`phone_apps:` in `app.jadpo` says what a phone knows the app by, and there is none.",
            "Add `phone_apps: { android: { application_id: \"com.leaf.shop\" } }` to `application { }`, with your own web address backwards",
        ));
    }
    let plan = jadpo_plan::Plan::build(db, project);
    let Some(app) = jadpo_plan::phone_app::android(db, project, plan.routes()) else {
        return Reply::failed(arguments(
            "Android has no page to open the app on",
            "An app opens on a page whose address has no blank to fill in, and none of those Android has is one.",
            "Add a `page` with `path: /`, or take `supported_platforms:` off one",
        ));
    };
    let made = crate::build::commit_seconds(&root);
    let files = files(&app, &site, made);
    let folder = root.join(FOLDER);
    let changed = match write(&folder, &files) {
        Ok(changed) => changed,
        Err((path, error)) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::PAGES_APP_NOT_WRITTEN,
                    format!("`{FOLDER}/{path}` couldn't be written"),
                )
                .reason(format!("Writing it failed: {error}."))
                .next("Check that `build/` can be written and has room, then run `jadpo pages android` again"),
            );
        }
    };
    let mut screen = Screen::new();
    screen.push(Block::fields(vec![
        ("app", format!("{}  {}", app.name, app.application_id)),
        ("site", site.clone()),
        ("opens", app.start.clone()),
    ]));
    screen.push(Block::summary(
        Outcome::Success,
        format!("Wrote {FOLDER}"),
        [Fact::plain(crate::schedules::plural(
            changed as u64,
            "file changed",
            "files changed",
        ))],
    ));
    screen.push(Block::hint(
        "./gradlew installDebug",
        format!("in {FOLDER}, builds it and puts it on a phone"),
    ));
    if let Some(port) = site.strip_prefix("http://localhost") {
        let port = port.strip_prefix(':').unwrap_or("80");
        screen.push(Block::hint(
            format!("adb reverse tcp:{port} tcp:{port}"),
            "lets the phone reach `jadpo dev` on this machine",
        ));
    }
    Reply::Done {
        text: Text::Screen(screen),
        data: Json::object([
            ("folder", Json::from(FOLDER)),
            ("application_id", Json::from(app.application_id.as_str())),
            ("name", Json::from(app.name.as_str())),
            ("site", Json::from(site.as_str())),
            ("start", Json::from(app.start.as_str())),
            ("changed", Json::from(changed as i64)),
        ]),
    }
}

/// `given` as the app is told it: `https://` and a host, with any port, or
/// this machine.
fn site(given: &str) -> Option<String> {
    let given = given.strip_suffix('/').unwrap_or(given);
    let (scheme, host) = given.split_once("://")?;
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    let named = name.split('.').all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    });
    let port = port.is_none_or(|port| {
        port.bytes().all(|byte| byte.is_ascii_digit())
            && !port.starts_with('0')
            && port.parse::<u16>().is_ok()
    });
    let safe = match scheme {
        "https" => name.contains('.') || name == "localhost",
        "http" => name == "localhost",
        _ => false,
    };
    (named && port && safe).then(|| given.to_string())
}

/// The whole project, by path.
fn files(app: &AndroidApp, site: &str, made: Option<i64>) -> BTreeMap<String, Vec<u8>> {
    let mut out: BTreeMap<String, Vec<u8>> = ANDROID
        .iter()
        .map(|(path, bytes)| ((*path).to_string(), bytes.to_vec()))
        .collect();
    for (folder, shades) in [("values", &app.light), ("values-night", &app.dark)] {
        let path = format!("app/src/main/res/{folder}/colors.xml");
        if let Some(bytes) = out.get_mut(&path) {
            *bytes = coloured(&String::from_utf8_lossy(bytes), shades).into_bytes();
        }
    }
    for (at, (tag, words)) in app.words.iter().enumerate() {
        // Android names a folder `values-b+zh+Hant+TW`, and what is in no
        // such folder is what a phone in any other language has.
        let own = format!("values-b+{}", tag.replace('-', "+"));
        let text = strings(&app.name, words);
        for folder in std::iter::once(own).chain((at == 0).then(|| "values".to_string())) {
            let path = format!("app/src/main/res/{folder}/strings.xml");
            out.insert(path, text.clone().into_bytes());
        }
    }
    let front = match &app.icon {
        Some(icon) => {
            out.insert(PICTURE.to_string(), icon.clone());
            // A phone cuts a sixth off each side of what it is given.
            "    <background android:drawable=\"@android:color/white\" />\n    <foreground>\n        <inset\n            android:drawable=\"@drawable/app_picture\"\n            android:inset=\"16.67%\" />\n    </foreground>\n"
        }
        None => {
            "    <background android:drawable=\"@color/brand\" />\n    <foreground android:drawable=\"@drawable/no_picture\" />\n"
        }
    };
    let icon = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n{front}</adaptive-icon>\n"
    );
    out.insert(ICON.to_string(), icon.into_bytes());
    if let Some(bytes) = out.get_mut(MANIFEST) {
        let links = app.links.iter().map(|links| opener(links, site));
        let back = app.with_provider.then(|| BACK.to_string());
        let opener = opening(&links.chain(back).collect::<String>());
        *bytes = String::from_utf8_lossy(bytes)
            .replace("        <!-- links -->\n", &opener)
            .into_bytes();
    }
    let links = app.links.iter().flat_map(|links| &links.pages);
    let links: Vec<String> = links
        .map(|(path, has)| format!("{}{}", if *has { '+' } else { '-' }, address(path, "{}")))
        .collect();
    let (code, name) = version(made);
    let own = format!(
        "# Written by `jadpo pages android`, which writes it again each time.\napplication_id={}\nversion_code={code}\nversion_name={name}\nsite={site}\nstart={}\nlinks={}\n",
        app.application_id,
        app.start,
        links.join(" "),
    );
    out.insert("jadpo.properties".to_string(), own.into_bytes());
    out
}

/// The address `path` is of, with `blank` for each placeholder.
fn address(path: &[PageSegment], blank: &str) -> String {
    let parts = path.iter().map(|segment| match segment {
        PageSegment::Fixed(text) => text.as_str(),
        PageSegment::Param(_) => blank,
    });
    format!("/{}", parts.collect::<Vec<_>>().join("/"))
}

/// What the manifest says a browser leads back to once a provider has signed
/// someone in. The address is the app's own name, which the link names too.
const BACK: &str = "            <intent-filter>\n                <action android:name=\"android.intent.action.VIEW\" />\n                <category android:name=\"android.intent.category.DEFAULT\" />\n                <category android:name=\"android.intent.category.BROWSABLE\" />\n                <data android:scheme=\"${applicationId}\" android:host=\"signed-in\" />\n            </intent-filter>\n";

/// What the manifest says is opened from outside the app, by each of `filters`.
fn opening(filters: &str) -> String {
    if filters.is_empty() {
        return String::new();
    }
    format!(
        "        <activity\n            android:name=\".LinkActivity\"\n            android:excludeFromRecents=\"true\"\n            android:exported=\"true\"\n            android:taskAffinity=\"\"\n            android:theme=\"@android:style/Theme.NoDisplay\">\n{filters}        </activity>\n"
    )
}

/// What the manifest says opens the links to `site`: each page's address, as
/// Android matches one. Only a site on the web can be asked whether it has
/// this app, which `autoVerify` does when the app is installed.
fn opener(links: &AppLinks, site: &str) -> String {
    let (scheme, host) = site.split_once("://").unwrap_or(("https", site));
    let (host, port) = host.split_once(':').unwrap_or((host, ""));
    let verify = match scheme {
        "https" => " android:autoVerify=\"true\"",
        _ => "",
    };
    let port = match port {
        "" => String::new(),
        port => format!(" android:port=\"{port}\""),
    };
    let paths: String = links
        .pages
        .iter()
        .filter(|(_, has)| *has)
        .map(|(path, _)| {
            let blank = path
                .iter()
                .any(|part| matches!(part, PageSegment::Param(_)));
            let (name, path) = match blank {
                true => ("pathPattern", address(path, ".*")),
                false => ("path", address(path, "")),
            };
            format!(
                "                <data android:{name}=\"{}\" />\n",
                quoted(&path)
            )
        })
        .collect();
    format!(
        "            <intent-filter{verify}>\n                <action android:name=\"android.intent.action.VIEW\" />\n                <category android:name=\"android.intent.category.DEFAULT\" />\n                <category android:name=\"android.intent.category.BROWSABLE\" />\n                <data android:scheme=\"{scheme}\" />\n                <data android:host=\"{host}\"{port} />\n{paths}            </intent-filter>\n"
    )
}

/// What tells a later version from this one, and what people are shown: the
/// minute the commit was made and its day. An application in no git yet has
/// the first of each.
fn version(made: Option<i64>) -> (i32, String) {
    let Some(seconds) = made else {
        return (1, "0.1".to_string());
    };
    let day = i32::try_from(seconds.div_euclid(86_400)).unwrap_or(0);
    let (year, month, day) = jadpo_std::civil_date(day);
    let minutes = i32::try_from(seconds.div_euclid(60)).unwrap_or(1).max(1);
    (minutes, format!("{year}.{month}.{day}"))
}

/// `text`, a `colors.xml`, with each of `shades` in place of its own.
fn coloured(text: &str, shades: &[(&str, String)]) -> String {
    let line = |line: &str| {
        let held = shades.iter().find_map(|(name, shade)| {
            let start = format!("<color name=\"{name}\">");
            line.trim_start()
                .starts_with(&start)
                .then(|| format!("    {start}{shade}</color>"))
        });
        held.unwrap_or_else(|| line.to_string()) + "\n"
    };
    text.lines().map(line).collect()
}

/// A `strings.xml`.
fn strings(name: &str, words: &[(String, String)]) -> String {
    let mut out = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n".to_string();
    let all = std::iter::once(("app_name", name));
    for (key, text) in all.chain(
        words
            .iter()
            .map(|(key, text)| (key.as_str(), text.as_str())),
    ) {
        out.push_str(&format!(
            "    <string name=\"{key}\">\"{}\"</string>\n",
            quoted(text)
        ));
    }
    out.push_str("</resources>\n");
    out
}

/// `text` as it is written between quotes in Android's XML, where a
/// backslash and a quote mean something more.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            letter if letter.is_control() => {}
            letter => out.push(letter),
        }
    }
    out
}

/// Makes `folder` hold `files` and what a build left there, and says how many
/// it changed. A failure says which.
fn write(
    folder: &Path,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<usize, (String, std::io::Error)> {
    let mut changed = 0;
    let mut held = Vec::new();
    within(folder, "", &mut held).map_err(|error| (String::new(), error))?;
    for path in held {
        if !files.contains_key(&path) {
            std::fs::remove_file(folder.join(&path)).map_err(|error| (path, error))?;
            changed += 1;
        }
    }
    for (path, bytes) in files {
        let to = folder.join(path);
        if std::fs::read(&to).is_ok_and(|held| held == *bytes) {
            continue;
        }
        let failed = |error| (path.clone(), error);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&to, bytes).map_err(failed)?;
        if path == "gradlew" {
            runnable(&to).map_err(failed)?;
        }
        changed += 1;
    }
    Ok(changed)
}

/// Every file in `folder`, by its path from there, but for what a build left.
fn within(folder: &Path, under: &str, out: &mut Vec<String>) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(folder.join(under)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = match under {
            "" => name,
            under => format!("{under}/{name}"),
        };
        if LEFT.contains(&path.as_str()) {
            continue;
        }
        // A link is a file here, whatever it leads to.
        if entry.file_type()?.is_dir() {
            within(folder, &path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(unix)]
fn runnable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn runnable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_of_one_safe_site() {
        for (given, is) in [
            ("https://shop.example.com", "https://shop.example.com"),
            ("https://shop.example.com/", "https://shop.example.com"),
            (
                "https://shop.example.com:8443",
                "https://shop.example.com:8443",
            ),
            ("http://localhost:3000", "http://localhost:3000"),
        ] {
            assert_eq!(site(given).as_deref(), Some(is), "{given}");
        }
        for given in [
            "",
            "shop.example.com",
            "http://shop.example.com",
            "https://shop",
            "https://shop.example.com/orders",
            "https://someone@shop.example.com",
            "https://shop.example.com:0",
            "https://SHOP.example.com",
            "https://shop.example.com\nstart=/x",
            "ftp://shop.example.com",
            "http://localhost.example.com",
        ] {
            assert_eq!(site(given), None, "{given}");
        }
    }

    /// An opener names the app's own pages and no other.
    #[test]
    fn only_the_apps_pages_open_in_it() {
        let fixed = |text: &str| PageSegment::Fixed(text.to_string());
        let blank = || PageSegment::Param("id".to_string());
        let links = AppLinks {
            application_id: "com.leaf.shop".to_string(),
            certificates: Vec::new(),
            passkeys: false,
            pages: vec![
                (Vec::new(), true),
                (vec![fixed("orders"), fixed("all")], false),
                (vec![fixed("orders"), blank()], true),
            ],
        };
        let all = opener(&links, "https://shop.example.com:8443");
        for line in [
            "android:autoVerify=\"true\"",
            "android:host=\"shop.example.com\" android:port=\"8443\"",
            "android:path=\"/\"",
            "android:pathPattern=\"/orders/.*\"",
        ] {
            assert!(all.contains(line), "{line}: {all}");
        }
        assert!(!all.contains("/orders/all"), "{all}");
        assert!(!opener(&links, "http://localhost:3000").contains("autoVerify"));
        for (address, opens) in [
            ("/", true),
            ("/orders/all", false),
            ("/orders/7?paid=1", true),
            ("/orders/", false),
            ("/orders", false),
            ("/orders/7/more", false),
            ("orders/7", false),
        ] {
            assert_eq!(links.opens(address), opens, "{address}");
        }
    }

    #[test]
    fn a_later_commit_is_a_later_version() {
        let (first, named) = version(Some(1_798_850_000));
        let (second, _) = version(Some(1_798_850_060));
        assert!(second > first);
        assert_eq!(named, "2027.1.2");
        assert_eq!(version(None), (1, "0.1".to_string()));
    }

    /// What someone writes in their own words stays words.
    #[test]
    fn words_are_written_as_android_reads_them() {
        assert_eq!(
            quoted("Tom & \"Jo\"'s <b>"),
            "Tom &amp; \\\"Jo\\\"'s &lt;b&gt;"
        );
        assert_eq!(quoted("a\\n@string/x"), "a\\\\n@string/x");
    }

    #[test]
    fn the_brand_takes_the_place_of_jadpos_own() {
        let text = "<resources>\n    <color name=\"brand\">#0b7a63</color>\n    <color name=\"on_brand\">#ffffff</color>\n</resources>\n";
        let made = coloured(text, &[("brand", "#112233".to_string())]);
        assert_eq!(made, text.replace("#0b7a63", "#112233"));
    }

    /// The app's colours are the web's, so a change to one is made to both.
    #[test]
    fn the_app_has_the_colours_of_the_look() {
        let look = include_str!("../../jadpo-runtime/src/http/look.css");
        let light = look.split(":root{").nth(1).expect("the light colours");
        let dark = look.split(":root{").nth(2).expect("the dark ones");
        let css = |block: &str, name: &str| -> Option<String> {
            let block = block.split('}').next()?;
            let (_, rest) = block.split_once(&format!("--{}:", name.replace('_', "-")))?;
            let shade = rest.split([';', '}']).next()?;
            Some(match shade {
                "#fff" => "#ffffff".to_string(),
                shade => shade.to_string(),
            })
        };
        for (folder, block) in [("values", light), ("values-night", dark)] {
            let path = format!("app/src/main/res/{folder}/colors.xml");
            let (_, bytes) = ANDROID.iter().find(|(held, _)| *held == path).expect("it");
            let text = String::from_utf8_lossy(bytes);
            let mut read = 0;
            for line in text
                .lines()
                .filter_map(|line| line.trim().strip_prefix("<color name=\""))
            {
                let (name, rest) = line.split_once("\">").expect("a colour");
                let shade = rest.trim_end_matches("</color>");
                let of = css(block, name).or_else(|| css(light, name));
                assert_eq!(of.as_deref(), Some(shade), "{folder} {name}");
                read += 1;
            }
            assert!(read >= 10, "{folder} has {read}");
        }
    }

    #[test]
    fn a_second_write_changes_nothing_and_keeps_what_a_build_left() {
        let folder = crate::releases::tests::tempdir::Dir::new();
        let root = folder.path().join("android");
        let files = BTreeMap::from([
            ("gradlew".to_string(), b"#!/bin/sh\n".to_vec()),
            ("app/a.kt".to_string(), b"one".to_vec()),
        ]);
        assert_eq!(write(&root, &files).expect("written"), 2);
        std::fs::create_dir_all(root.join("app/build")).expect("a build");
        std::fs::write(root.join("app/build/out"), "x").expect("its output");
        std::fs::write(root.join("app/old.kt"), "x").expect("an old file");
        assert_eq!(write(&root, &files).expect("written"), 1);
        assert!(root.join("app/build/out").exists());
        assert!(!root.join("app/old.kt").exists());
        assert_eq!(write(&root, &files).expect("written"), 0);
    }
}
