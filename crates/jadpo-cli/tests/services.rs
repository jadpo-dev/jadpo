//! Services run by Jadpo (area 11, "Running a service in a container" and
//! "Services"; area 18, "Acceptances"; area 17, "Packages and services
//! that need a person"; chunk K11): a package's `runs:` with its image
//! pinned by digest, the port it listens on and the hosts it asks for; a
//! connection's `outbound:` granting them; the network record listing the
//! service and its grants, so a new or changed image needs
//! `PackageChange.service_image` and a new grant `NetworkChange.host_added`;
//! and `jadpo dev` starting the service through the Docker-compatible API,
//! on a private network with no way out, and handing the connection its
//! address. The engine is a double on a Unix socket
//! ([`crate::support::fake_engine`]), so nothing is pulled or run.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::{Output, run};
use jadpo_term::Environment;

use crate::acceptances::{edit, git, write};
use crate::http::{Dev, wait_for};
use crate::support::fake_engine::FakeEngine;

/// The image every test's package runs, pinned by its digest.
const IMAGE: &str =
    "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b";
/// The same image at another digest: an upgrade's.
const NEWER: &str =
    "acme/pdf:1@sha256:9f8e7d6c5b4a39281706f5e4d3c2b1a09f8e7d6c5b4a39281706f5e4d3c2b1a0";

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("services-k11-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temporary folder");
    dir
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &Environment::empty().with_cwd(cwd))
}

/// The rules and messages `jadpo check --json` reports.
fn problems(root: &Path) -> Vec<String> {
    let output = jadpo(root, &["check", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    document["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .map(|d| {
            format!(
                "{}: {}",
                d["rule"].as_str().unwrap_or(""),
                d["message"].as_str().unwrap_or("")
            )
        })
        .collect()
}

/// The `next` line of the one diagnostic `jadpo check --json` reports.
fn next_step(root: &Path) -> String {
    let output = jadpo(root, &["check", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    document["diagnostics"][0]["next"]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// A print desk whose own integration, Acme's PDF service, runs as a
/// container beside the app: `runs` is the package's `runs:` block and
/// `connection` the connection's keys after `package:` and `domains:`.
fn desk(name: &str, runs: &str, connection: &str) -> PathBuf {
    let root = folder(name);
    write(
        &root,
        "app.jadpo",
        &format!(
            "application {{\n    connections: {{\n        pdfs: {{\n            package: AcmePdf.v1\n            domains: [printing]\n{connection}        }}\n    }}\n}}\n"
        ),
    );
    write(
        &root,
        "policy.jadpo",
        "use printing\n\npolicy {\n    actions: {\n        printing.render: [Access.public]\n    }\n}\n",
    );
    write(
        &root,
        "shared/providers/acme_pdf/v1/package.jadpo",
        "/// Acme's PDF service.\npackage AcmePdf.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    );
    write(
        &root,
        "shared/providers/acme_pdf/v1/provider.jadpo",
        &format!(
            "/// Acme's PDF service, run beside the app.\nprovider {{\n    protocol: Protocol.json_http\n    runs: {{\n{runs}    }}\n}}\n"
        ),
    );
    write(
        &root,
        "shared/providers/acme_pdf/v1/types/page_text.jadpo",
        "/// A page's text.\npublic type PageText = Text {\n    max_length: 200\n}\n",
    );
    write(
        &root,
        "shared/providers/acme_pdf/v1/types/sheet.jadpo",
        "/// A sheet.\npublic type Sheet = Object {\n    text: PageText {\n        personal: PersonalData.identifying\n    }\n}\n",
    );
    write(
        &root,
        "shared/providers/acme_pdf/v1/resources/documents.jadpo",
        "/// Rendered documents.\npublic resource documents {\n    render: {\n        method: HttpMethod.post\n        path: \"/render\"\n        input: Sheet\n        output: Sheet\n        source: PackageSource.written\n    }\n}\n",
    );
    write(
        &root,
        "domains/printing/types/line.jadpo",
        "/// A line of text.\ntype Line = Text {\n    max_length: 200\n}\n",
    );
    write(
        &root,
        "domains/printing/types/words.jadpo",
        "use printing/types { Line }\n\n/// What is printed.\ntype Words = Input {\n    line: Line\n}\n",
    );
    write(
        &root,
        "domains/printing/types/printed.jadpo",
        "use printing/types { Line }\n\n/// What the service rendered.\ntype Printed = Output {\n    line: Line\n}\n",
    );
    write(
        &root,
        "domains/printing/actions/render.jadpo",
        "use app { pdfs }\nuse printing/types { Line, Printed, Words }\nuse shared/providers/acme_pdf\n\n/// Renders the words through the service.\naction render(input: Words) -> Printed {\n    var sheet: AcmePdf.Sheet = pdfs.documents.render(AcmePdf.Sheet {\n        text: AcmePdf.PageText(input.line)\n    })\n    return Printed {\n        line: Line(sheet.text)\n    }\n}\n",
    );
    write(
        &root,
        "domains/printing/routes/pages.jadpo",
        "use printing/actions { render }\nuse printing/types { Printed, Words }\n\n/// Pages.\nroutes Pages {\n    prefix: /pages\n\n    /// Renders a page.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: Words\n        output: Printed\n        run: render(input)\n    }\n}\n",
    );
    root
}

fn runs(image: &str, asks: &str) -> String {
    format!("        image: \"{image}\"\n        port: 3000\n{asks}")
}

const ASKS: &str = "        asks: [\"fonts.example.com\"]\n";
const GRANTS: &str = "            outbound: [\"fonts.example.com\"]\n";

/// A service's image is pinned by its digest, so an upgrade can't swap in
/// another image unseen; its port is one a container listens on; each host
/// it asks for is a host's name alone.
#[test]
fn a_service_is_pinned_by_its_digest_and_asks_for_hosts_by_name() {
    let root = desk("pinned", &runs("acme/pdf:1", ""), "");
    assert_eq!(
        problems(&root),
        ["package.provider_invalid: `acme/pdf:1` isn't pinned by its digest"]
    );
    let root = desk(
        "port",
        "        image: \"acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b\"\n        port: 70000\n        asks: [\"https://fonts.example.com/css\"]\n",
        "",
    );
    assert_eq!(
        problems(&root),
        [
            "package.provider_invalid: `port:` must be a port from 1 to 65535",
            "package.provider_invalid: `https://fonts.example.com/css` isn't a host's name",
        ]
    );
    let root = desk(
        "unported",
        "        image: \"acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b\"\n",
        "",
    );
    assert_eq!(
        problems(&root),
        ["package.provider_invalid: `runs:` doesn't give `port:`"]
    );
}

/// A connection grants only hosts its package's service asks for, and only
/// a package Jadpo runs takes `outbound:`; each host asked for and not
/// granted is named, with the line that grants it.
#[test]
fn outbound_grants_the_hosts_a_service_asks_for() {
    let root = desk(
        "unasked",
        &runs(IMAGE, ASKS),
        "            outbound: [\"fonts.example.com\", \"tracker.example.com\"]\n",
    );
    assert_eq!(
        problems(&root),
        [
            "connection.value_invalid: `pdfs` grants `tracker.example.com`, which `AcmePdf.v1`'s service doesn't ask for"
        ]
    );
    let root = desk("ungranted", &runs(IMAGE, ASKS), "");
    assert_eq!(
        problems(&root),
        [
            "connection.asks_not_granted: `AcmePdf.v1`'s service asks to reach `fonts.example.com`, which `pdfs` doesn't grant"
        ]
    );
    assert_eq!(
        next_step(&root),
        "Grant it with `outbound: [\"fonts.example.com\"]` on `pdfs` once a person agrees the service may reach it, or write `decline connection.asks_not_granted: \"<why>\"` above it if this is deliberate"
    );
    let root = desk("granted", &runs(IMAGE, ASKS), GRANTS);
    assert_eq!(problems(&root), Vec::<String>::new());
    // A declined ask keeps the service from the host, with the reason.
    let root = desk("declined", &runs(IMAGE, ASKS), "");
    edit(
        &root,
        "app.jadpo",
        "        pdfs: {\n",
        "        decline connection.asks_not_granted: \"Pages use the fonts the image carries.\"\n        pdfs: {\n",
    );
    assert_eq!(problems(&root), Vec::<String>::new());
}

/// The network record lists each service by its image and each host its
/// connection grants it, and the report a row for each.
#[test]
fn the_network_record_lists_a_service_and_the_hosts_it_is_granted() {
    let root = desk("record", &runs(IMAGE, ASKS), GRANTS);
    let checked = jadpo(&root, &["check"]);
    assert_eq!(checked.code, 0, "{}", checked.stdout);
    let record = fs::read_to_string(root.join("network.jadpo_record")).expect("the record");
    assert_eq!(
        record,
        format!(
            "// Generated by Jadpo from the hosts the app can reach; update it with `jadpo records update`, never by hand.\nrecord network 1\n\nconnection pdfs\n    for AcmePdf.v1\n    service {IMAGE}\n    host fonts.example.com\n"
        )
    );
    let report = fs::read_to_string(root.join("build/report/network.md")).expect("the report");
    assert!(
        report.contains(&format!(
            "| `pdfs` | `fonts.example.com` | always | `AcmePdf.v1`'s service | `printing` |\n| `pdfs` | the service Jadpo runs from `{IMAGE}` | always | `AcmePdf.v1` | `printing` |\n"
        )),
        "{report}"
    );
    let json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("build/report/network.json")).expect("JSON"),
    )
    .expect("JSON");
    assert_eq!(json["hosts"][0]["address"], "fonts.example.com");
    assert_eq!(json["hosts"][0]["granted_to"], IMAGE);
    assert_eq!(json["hosts"][1]["service"], IMAGE);
}

/// A service run from an image the default branch didn't run waits for a
/// person's acceptance, as does each host newly granted to it; a new
/// digest of the same image is a changed image.
#[test]
fn a_new_or_changed_image_and_a_new_grant_need_a_person() {
    let root = desk("accepted", &runs(IMAGE, ASKS), GRANTS);
    let empty = "application {\n    connections: {\n    }\n}\n";
    let app = fs::read_to_string(root.join("app.jadpo")).expect("app");
    write(&root, "app.jadpo", empty);
    fs::remove_file(root.join("domains/printing/actions/render.jadpo")).expect("removed");
    fs::remove_file(root.join("domains/printing/routes/pages.jadpo")).expect("removed");
    write(&root, "policy.jadpo", "policy {\n}\n");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "The desk"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    let fresh = desk("accepted-source", &runs(IMAGE, ASKS), GRANTS);
    for path in [
        "domains/printing/actions/render.jadpo",
        "domains/printing/routes/pages.jadpo",
        "policy.jadpo",
    ] {
        write(
            &root,
            path,
            &fs::read_to_string(fresh.join(path)).expect("read"),
        );
    }
    write(&root, "app.jadpo", &app);
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    assert_eq!(
        problems(&root),
        [
            "acceptance.missing: a new outside host the app can send data to needs a person: pdfs",
            "acceptance.missing: a service's new or changed image needs a person before it runs: pdfs",
        ]
    );
    assert_eq!(jadpo(&root, &["acceptance", "new", "print_pages"]).code, 0);
    let files: Vec<PathBuf> = fs::read_dir(root.join("acceptances"))
        .expect("acceptances")
        .map(|entry| entry.expect("entry").path())
        .collect();
    let text = fs::read_to_string(&files[0]).expect("read");
    assert_eq!(
        text,
        "acceptance {\n    changes: {\n        pdfs: NetworkChange.host_added\n        pdfs: PackageChange.service_image\n    }\n}\n"
    );
    fs::write(
        &files[0],
        format!("/// Sam agreed the desk renders pages with Acme's PDF service.\n{text}"),
    )
    .expect("written");
    assert_eq!(problems(&root), Vec::<String>::new());
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "Pages"]);
    git(&root, &["checkout", "-q", "main"]);
    git(&root, &["merge", "-q", "change"]);
    git(&root, &["checkout", "-q", "-b", "upgrade"]);
    // The same image at a new digest.
    edit(
        &root,
        "shared/providers/acme_pdf/v1/provider.jadpo",
        IMAGE,
        NEWER,
    );
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    assert_eq!(
        problems(&root),
        [
            "acceptance.missing: a service's new or changed image needs a person before it runs: pdfs"
        ]
    );
    let approval = jadpo(&root, &["approval"]);
    assert!(
        approval.stdout.contains(&format!(
            "`pdfs` runs a new image, `{NEWER}`, which may reach `fonts.example.com`"
        )),
        "{}",
        approval.stdout
    );
}

/// Each line `jadpo dev --json` has written so far.
fn lines(dev: &Dev) -> Vec<serde_json::Value> {
    dev.log()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// `jadpo dev` starts the service through the engine `DOCKER_HOST` names,
/// on a network of the app's own with no way out, never privileged and with
/// none of the machine's disk; hands the connection the loopback port the
/// engine published; and the app's call reaches it. Stopping removes what
/// it started.
#[test]
fn jadpo_dev_starts_the_service_and_the_app_calls_it() {
    let root = desk("dev", &runs(IMAGE, ""), "");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let engine = FakeEngine::start("dev", r#"{"text": "Rendered by the service"}"#);
    let dev = Dev::start_in(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &engine.host),
        Vec::new(),
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    let services = &listening["data"]["services"];
    assert_eq!(services[0]["connection"], "pdfs");
    assert_eq!(services[0]["image"], IMAGE);
    assert_eq!(services[0]["state"], "running");
    let address = services[0]["address"].as_str().expect("an address");
    assert!(address.starts_with("http://127.0.0.1:"), "{address}");

    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");
    assert_eq!(printed.json()["line"], "Rendered by the service");
    let containers = engine.containers();
    assert_eq!(containers.len(), 1, "{containers:?}");
    let calls = engine.calls(&containers[0]);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/render");
    assert_eq!(calls[0].json()["text"], "Hello");
    let line = wait_for(&dev, "\"POST\"");
    let line: serde_json::Value = serde_json::from_str(&line).expect("JSON");
    assert_eq!(line["data"]["calls"][0]["source"], "service");

    let requests = engine.requests();
    let network = requests
        .iter()
        .find(|request| request.path == "/networks/create")
        .expect("a network")
        .json();
    assert_eq!(
        network["Options"]["com.docker.network.bridge.enable_ip_masquerade"],
        "false"
    );
    let network = network["Name"].as_str().expect("a name").to_string();
    let created = requests
        .iter()
        .find(|request| request.path.starts_with("/containers/create"))
        .expect("a container")
        .json();
    assert_eq!(created["Image"], IMAGE);
    assert_eq!(created["ExposedPorts"], serde_json::json!({"3000/tcp": {}}));
    let host = &created["HostConfig"];
    assert_eq!(host["Privileged"], false);
    assert_eq!(host["Binds"], serde_json::json!([]));
    assert_eq!(host["Mounts"], serde_json::json!([]));
    assert_eq!(host["NetworkMode"], network.as_str());
    assert_eq!(
        host["PortBindings"],
        serde_json::json!({"3000/tcp": [{"HostIp": "127.0.0.1", "HostPort": ""}]})
    );
    assert_eq!(
        host["SecurityOpt"],
        serde_json::json!(["no-new-privileges:true"])
    );
    // Pulled, by its digest, since the engine didn't hold it.
    assert!(
        requests.iter().any(|request| request.path
            == "/images/create?fromImage=acme%2Fpdf&tag=sha256%3A4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b"),
        "{:?}",
        requests.iter().map(|request| &request.path).collect::<Vec<_>>()
    );

    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
    assert_eq!(engine.networks(), Vec::<String>::new());
}

/// With no engine to start it, the service's calls answer as a provider
/// that is down, and `jadpo dev` says how to install one; `--fake` keeps a
/// service's calls faked and starts nothing.
#[test]
fn without_an_engine_jadpo_dev_says_how_to_get_one() {
    let root = desk("no-engine", &runs(IMAGE, ""), "");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let missing = std::env::temp_dir().join("jk11-none.sock");
    let dev = Dev::start_in(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &format!("unix://{}", missing.display())),
        Vec::new(),
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    assert_eq!(listening["data"]["services"][0]["state"], "no_engine");
    assert!(
        listening["data"]["services"][0]["alert"]
            .as_str()
            .unwrap_or_default()
            .starts_with("`pdfs`'s service isn't running: no container engine answers at "),
        "{listening}"
    );
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 503, "{printed:?}");
    drop(dev);

    let engine = FakeEngine::start("faked", r#"{"text": "Rendered by the service"}"#);
    let dev = Dev::start_in(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &engine.host),
        vec!["pdfs".to_string()],
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    assert_eq!(listening["data"]["services"][0]["state"], "faked");
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");
    assert!(engine.requests().is_empty(), "{:?}", engine.requests());
    let _ = lines(&dev);
    drop(dev);
}

/// A service whose image the default branch didn't run isn't started
/// until an acceptance lists it, and a host granted to a service isn't
/// reached yet, which the screen says.
#[test]
fn jadpo_dev_starts_no_service_a_person_has_not_accepted() {
    let root = desk("unaccepted", &runs(IMAGE, ASKS), GRANTS);
    let app = fs::read_to_string(root.join("app.jadpo")).expect("app");
    let render =
        fs::read_to_string(root.join("domains/printing/actions/render.jadpo")).expect("read");
    let pages = fs::read_to_string(root.join("domains/printing/routes/pages.jadpo")).expect("read");
    let policy = fs::read_to_string(root.join("policy.jadpo")).expect("read");
    write(
        &root,
        "app.jadpo",
        "application {\n    connections: {\n    }\n}\n",
    );
    fs::remove_file(root.join("domains/printing/actions/render.jadpo")).expect("removed");
    fs::remove_file(root.join("domains/printing/routes/pages.jadpo")).expect("removed");
    write(&root, "policy.jadpo", "policy {\n}\n");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "The desk"]);
    git(&root, &["checkout", "-q", "-b", "change"]);
    write(&root, "app.jadpo", &app);
    write(&root, "domains/printing/actions/render.jadpo", &render);
    write(&root, "domains/printing/routes/pages.jadpo", &pages);
    write(&root, "policy.jadpo", &policy);
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);

    let engine = FakeEngine::start("unaccepted", r#"{"text": "Rendered by the service"}"#);
    let env = || Environment::empty().with_var("DOCKER_HOST", &engine.host);
    let dev = Dev::start_in(&root, env(), Vec::new());
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    assert_eq!(listening["data"]["services"][0]["state"], "waiting");
    assert!(
        listening["data"]["services"][0]["alert"]
            .as_str()
            .unwrap_or_default()
            .starts_with("`pdfs`'s service waits for a person to accept its image"),
        "{listening}"
    );
    assert_eq!(engine.containers(), Vec::<String>::new());
    drop(dev);

    write(
        &root,
        "acceptances/2026-12-02_print_pages.jadpo",
        "/// Sam agreed the desk renders pages with Acme's PDF service.\nacceptance {\n    changes: {\n        pdfs: NetworkChange.host_added\n        pdfs: PackageChange.service_image\n    }\n}\n",
    );
    let dev = Dev::start_in(&root, env(), Vec::new());
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    assert_eq!(listening["data"]["services"][0]["state"], "running");
    assert!(
        listening["data"]["services"][0]["alert"]
            .as_str()
            .unwrap_or_default()
            .starts_with("`pdfs`'s service can't reach `fonts.example.com` yet"),
        "{listening}"
    );
    assert_eq!(engine.containers().len(), 1);
    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
}
