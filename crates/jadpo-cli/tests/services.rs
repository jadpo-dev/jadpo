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
pub(crate) const IMAGE: &str =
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
pub(crate) fn desk(name: &str, runs: &str, connection: &str) -> PathBuf {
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

pub(crate) fn runs(image: &str, asks: &str) -> String {
    format!("        image: \"{image}\"\n        port: 3000\n{asks}")
}

pub(crate) const ASKS: &str = "        asks: [\"fonts.example.com\"]\n";
pub(crate) const GRANTS: &str = "            outbound: [\"fonts.example.com\"]\n";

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
    // No raw sockets, so it can't send as another container's address.
    assert_eq!(host["CapDrop"], serde_json::json!(["NET_RAW"]));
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
/// until an acceptance lists it; accepted, it starts with the gateway that
/// takes it to the host it is granted, and nothing needs saying.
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
    assert_eq!(
        listening["data"]["services"][0]["alert"],
        serde_json::Value::Null,
        "{listening}"
    );
    assert_eq!(engine.containers().len(), 3, "{:?}", engine.containers());
    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
}

/// A service granted hosts reaches them through the app's egress gateway
/// (area 11, "How a service reaches the hosts it is granted"; chunk K11c):
/// `jadpo dev` starts the gateway and its way out from this release's
/// image before the service, on the app's network and a network of their
/// own with a way out; the gateway holds the granted name on the app's
/// network and is the service's DNS; neither has a capability, a writable
/// disk or forwarding; and stopping removes them and their network.
#[test]
fn jadpo_dev_starts_the_gateway_to_the_hosts_a_service_is_granted() {
    let root = desk("gateway", &runs(IMAGE, ASKS), GRANTS);
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let engine = FakeEngine::start("gateway", r#"{"text": "Rendered by the service"}"#);
    let dev = Dev::start_in(
        &root,
        Environment::empty().with_var("DOCKER_HOST", &engine.host),
        Vec::new(),
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    let service = &listening["data"]["services"][0];
    assert_eq!(service["state"], "running", "{listening}");
    assert_eq!(service["alert"], serde_json::Value::Null, "{listening}");
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");

    let requests = engine.requests();
    let made: Vec<serde_json::Value> = requests
        .iter()
        .filter(|request| request.path == "/networks/create")
        .map(|request| request.json())
        .collect();
    let network = made[0]["Name"].as_str().expect("a name").to_string();
    let egress = format!("{network}--egress");
    // The egress network is a plain bridge, which reaches beyond the
    // machine; the app's has no address translation out.
    assert_eq!(made[1]["Name"], egress.as_str());
    assert_eq!(made[1]["Options"], serde_json::Value::Null);
    let (gateway, way_out, pdfs) = (
        format!("{network}--gateway"),
        format!("{network}--way-out"),
        format!("{network}-pdfs"),
    );
    assert_eq!(
        engine.containers(),
        [gateway.clone(), way_out.clone(), pdfs.clone()]
    );
    let grant = format!("{pdfs}=fonts.example.com");
    let image = format!("ghcr.io/jadpo-dev/gateway:{}", env!("CARGO_PKG_VERSION"));
    for (name, command, sysctls) in [
        (
            &gateway,
            serde_json::json!(["--through", way_out, grant]),
            serde_json::json!({
                "net.ipv4.ip_forward": "0",
                "net.ipv4.ip_unprivileged_port_start": "0",
            }),
        ),
        (
            &way_out,
            serde_json::json!(["--from", gateway, grant]),
            serde_json::json!({ "net.ipv4.ip_forward": "0" }),
        ),
    ] {
        let created = engine.created(name);
        assert_eq!(created["Image"], image.as_str(), "{name}");
        assert_eq!(created["Cmd"], command, "{name}");
        let host = &created["HostConfig"];
        assert_eq!(host["NetworkMode"], egress.as_str(), "{name}");
        assert_eq!(host["Privileged"], false, "{name}");
        assert_eq!(host["CapDrop"], serde_json::json!(["ALL"]), "{name}");
        assert_eq!(host["ReadonlyRootfs"], true, "{name}");
        assert_eq!(
            host["SecurityOpt"],
            serde_json::json!(["no-new-privileges:true"]),
            "{name}"
        );
        assert_eq!(host["Sysctls"], sysctls, "{name}");
        assert_eq!(host["Binds"], serde_json::json!([]), "{name}");
        assert_eq!(host["PortBindings"], serde_json::Value::Null, "{name}");
    }
    // Only the gateway joins the app's network, holding the granted name
    // there.
    let joined: Vec<serde_json::Value> = requests
        .iter()
        .filter(|request| request.path.ends_with("/connect"))
        .map(|request| {
            assert_eq!(request.path, format!("/networks/{network}/connect"));
            request.json()
        })
        .collect();
    assert_eq!(
        joined,
        [serde_json::json!({
            "Container": gateway,
            "EndpointConfig": { "Aliases": ["fonts.example.com"] },
        })]
    );
    // The service asks the gateway for names, and is made after it.
    let address = engine.address(&gateway, &network).expect("an address");
    assert_eq!(
        engine.created(&pdfs)["HostConfig"]["Dns"],
        serde_json::json!([address])
    );
    let order: Vec<&str> = requests
        .iter()
        .filter_map(|request| request.path.strip_prefix("/containers/create?name="))
        .collect();
    assert_eq!(order, [way_out.as_str(), gateway.as_str(), pdfs.as_str()]);
    // The release's image, pulled by its version, since the engine didn't
    // hold it.
    assert!(
        requests.iter().any(|request| request.path
            == format!(
                "/images/create?fromImage=ghcr.io%2Fjadpo-dev%2Fgateway&tag={}",
                env!("CARGO_PKG_VERSION")
            )),
        "{:?}",
        requests
            .iter()
            .map(|request| &request.path)
            .collect::<Vec<_>>()
    );

    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
    assert_eq!(engine.networks(), Vec::<String>::new());
}

/// A gateway that can't start leaves the service running, reaching none
/// of its hosts, and the screen says why; `JADPO_GATEWAY_IMAGE` names the
/// gateway's image in place of the release's.
#[test]
fn a_gateway_that_cant_start_is_said() {
    let root = desk("no-gateway", &runs(IMAGE, ASKS), GRANTS);
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let engine = FakeEngine::start("no-gateway", r#"{"text": "Rendered by the service"}"#);
    let dev = Dev::start_in(
        &root,
        Environment::empty()
            .with_var("DOCKER_HOST", &engine.host)
            .with_var(
                "JADPO_GATEWAY_IMAGE",
                "registry.example.com/gateway:unpublished",
            ),
        Vec::new(),
    );
    let listening = wait_for(&dev, "\"listening\"");
    let listening: serde_json::Value = serde_json::from_str(&listening).expect("JSON");
    let service = &listening["data"]["services"][0];
    assert_eq!(service["state"], "running", "{listening}");
    assert_eq!(
        service["alert"],
        "`pdfs`'s service can't reach `fonts.example.com`: its gateway didn't start: pulling `registry.example.com/gateway:unpublished` failed: manifest for registry.example.com/gateway:unpublished not found",
        "{listening}"
    );
    let containers = engine.containers();
    assert_eq!(containers.len(), 1, "{containers:?}");
    assert_eq!(
        engine.created(&containers[0])["HostConfig"]["Dns"],
        serde_json::json!([])
    );
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");
    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
}

/// A folder for the control sockets of one test, short enough for a
/// socket's path.
fn sockets(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("jk11b-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
}

/// Everything a command printed.
fn said(output: &Output) -> String {
    format!("{}{}", output.stdout, output.stderr)
}

/// `jadpo` with `env`, in `cwd`.
fn jadpo_in(cwd: &Path, env: &Environment, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(&args, &env.clone().with_cwd(cwd))
}

/// `jadpo ... --json`'s data.
fn data(output: &Output) -> serde_json::Value {
    let document: serde_json::Value = serde_json::from_str(&output.stdout)
        .unwrap_or_else(|_| panic!("JSON: {}{}", output.stdout, output.stderr));
    document["data"].clone()
}

/// Waits up to ten seconds for `ready`.
fn until(what: &str, ready: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{what} in time"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// `jadpo services` asks the running `jadpo dev`, never the engine: it
/// lists the service with its package, image, state, CPU, memory, restarts
/// and uptime; reads what it wrote; and stops, starts and restarts it.
/// One that stops by itself is started again and counted; a call while it
/// is stopped answers as a provider that is down; a call to it is a
/// provider call in the request's trace (chunk K11b).
#[test]
fn jadpo_services_manages_what_jadpo_dev_runs() {
    let root = desk("services", &runs(IMAGE, ""), "");
    assert_eq!(jadpo(&root, &["records", "update"]).code, 0);
    let engine = FakeEngine::start("services", r#"{"text": "Rendered by the service"}"#);
    let folder = sockets("services");
    let env = Environment::empty()
        .with_var("DOCKER_HOST", &engine.host)
        .with_var("JADPO_SERVICES_SOCKETS", &folder.display().to_string());

    // Nothing answers before `jadpo dev` runs.
    let unstarted = jadpo_in(&root, &env, &["services"]);
    assert_eq!(unstarted.code, 1);
    assert!(
        said(&unstarted).contains("No `jadpo dev` is running for this project"),
        "{}",
        said(&unstarted)
    );
    assert!(
        said(&unstarted).contains("services.unavailable"),
        "{}",
        said(&unstarted)
    );

    let dev = Dev::start_in(&root, env.clone(), Vec::new());
    wait_for(&dev, "\"listening\"");
    let container = engine.containers()[0].clone();
    let first = jadpo_in(&root, &env, &["services", "--json"]);
    let listed = data(&first);
    let service = &listed["services"][0];
    assert_eq!(first.code, 0, "{}", said(&first));
    assert_eq!(service["service"], "pdfs", "{listed}");
    assert_eq!(service["package"], "AcmePdf.v1");
    assert_eq!(service["image"], IMAGE);
    assert_eq!(service["state"], "running");
    assert_eq!(service["cpu_percent"], "4.0");
    assert_eq!(service["memory_bytes"], 48_000_000);
    assert_eq!(service["restarts"], 0);
    assert!(service["uptime_s"].is_number(), "{listed}");
    assert!(
        service["address"]
            .as_str()
            .is_some_and(|address| address.starts_with("http://127.0.0.1:")),
        "{listed}"
    );
    let screen = jadpo_in(&root, &env, &["services"]);
    assert_eq!(screen.code, 0, "{}", said(&screen));
    for shown in [
        "pdfs",
        "AcmePdf.v1",
        "running",
        "1 service",
        "jadpo services logs pdfs",
    ] {
        assert!(said(&screen).contains(shown), "{shown}: {}", said(&screen));
    }

    // What it wrote, and a call to it in the request's trace.
    engine.say(&container, "rendered page 1");
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");
    let logs = jadpo_in(&root, &env, &["services", "logs", "pdfs"]);
    assert_eq!(logs.code, 0, "{}", said(&logs));
    assert_eq!(logs.stdout, "listening\nrendered page 1\n");
    let logged = data(&jadpo_in(
        &root,
        &env,
        &["services", "logs", "pdfs", "--json"],
    ));
    assert_eq!(logged["lines"][1]["line"], "rendered page 1");
    assert_eq!(logged["lines"][1]["stream"], "stdout");
    let traces = data(&jadpo_in(&root, &env, &["traces", "--json"]));
    let trace = traces["traces"]
        .as_array()
        .and_then(|traces| traces.iter().find(|trace| trace["route"] == "/pages"))
        .unwrap_or_else(|| panic!("the request's trace: {traces}"));
    assert!(
        trace["spans"]
            .as_array()
            .is_some_and(|spans| spans.iter().any(|span| span["kind"] == "call"
                && span["name"]
                    .as_str()
                    .is_some_and(|name| name.contains("pdfs")))),
        "{trace}"
    );

    // Followed, each line as it is written, until the service stops.
    let socket = jadpo_host_native::control::socket(&folder, container.trim_end_matches("-pdfs"));
    let (lines, read) = std::sync::mpsc::channel();
    let following = {
        let socket = socket.clone();
        std::thread::spawn(move || {
            jadpo_host_native::control::ask(
                &socket,
                &serde_json::json!({"do": "logs", "service": "pdfs", "follow": true}),
                &mut |value| {
                    let end = value.get("end").is_some();
                    let _ = lines.send(value);
                    !end
                },
            )
        })
    };
    let wait = |wanted: &str| loop {
        let value = read
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a line in time");
        if value["line"] == wanted || (wanted == "end" && value.get("end").is_some()) {
            break;
        }
    };
    wait("rendered page 1");
    engine.say(&container, "rendered page 2");
    wait("rendered page 2");

    // A service that stops by itself is started again, and counted.
    engine.crash(&container, 137);
    wait("end");
    following.join().expect("joined").expect("read");
    until("the service started again", || engine.running(&container));
    let listed = data(&jadpo_in(&root, &env, &["services", "--json"]));
    assert_eq!(listed["services"][0]["state"], "running", "{listed}");
    assert_eq!(listed["services"][0]["restarts"], 1, "{listed}");
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Again"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");

    // Stopped by hand, it stays stopped and its calls answer as a
    // provider that is down, until it is started.
    let stopped = jadpo_in(&root, &env, &["services", "stop", "pdfs"]);
    assert_eq!(stopped.code, 0, "{}", said(&stopped));
    assert!(
        said(&stopped).contains("Stopped `pdfs`"),
        "{}",
        said(&stopped)
    );
    assert!(
        said(&stopped).contains("jadpo services start pdfs"),
        "{}",
        said(&stopped)
    );
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert!(!engine.running(&container));
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 503, "{printed:?}");
    let listed = data(&jadpo_in(&root, &env, &["services", "--json"]));
    assert_eq!(listed["services"][0]["state"], "stopped", "{listed}");
    let started = data(&jadpo_in(
        &root,
        &env,
        &["services", "start", "pdfs", "--json"],
    ));
    assert_eq!(started["service"]["state"], "running", "{started}");
    let printed = dev.send("POST", "/pages", &[], r#"{"line": "Hello"}"#);
    assert_eq!(printed.status, 200, "{printed:?}");
    let restarted = jadpo_in(&root, &env, &["services", "restart", "pdfs"]);
    assert_eq!(restarted.code, 0, "{}", said(&restarted));
    assert!(
        said(&restarted).contains("Restarted `pdfs`"),
        "{}",
        said(&restarted)
    );
    let listed = data(&jadpo_in(&root, &env, &["services", "--json"]));
    assert_eq!(listed["services"][0]["restarts"], 2, "{listed}");

    // A service it doesn't run is named with those it does.
    let unknown = jadpo_in(&root, &env, &["services", "logs", "ocr"]);
    assert_eq!(unknown.code, 2);
    assert!(
        said(&unknown).contains("There is no service `ocr`: the app runs `pdfs`"),
        "{}",
        said(&unknown)
    );
    assert!(
        said(&unknown).contains("cli.services_arguments"),
        "{}",
        said(&unknown)
    );

    // A shell is the engine's own command line, in its container.
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).expect("a folder");
    let written = folder.join("said");
    let docker = bin.join("docker");
    fs::write(
        &docker,
        format!(
            "#!/bin/sh\necho \"$DOCKER_HOST $*\" > '{}'\n",
            written.display()
        ),
    )
    .expect("written");
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&docker, fs::Permissions::from_mode(0o755)).expect("executable");
    }
    let shell_env = env.clone().with_var("PATH", &bin.display().to_string());
    let shell = jadpo_in(&root, &shell_env, &["services", "shell", "pdfs"]);
    let Some(jadpo_cli::Session::ServiceShell(args)) = shell.session else {
        panic!("a shell: {}", said(&shell));
    };
    assert_eq!(jadpo_cli::services::open_shell(&args, &shell_env), 0);
    assert_eq!(
        fs::read_to_string(&written).expect("said"),
        format!("{} exec -it {container} sh\n", engine.host)
    );
    let json = jadpo_in(&root, &shell_env, &["services", "shell", "pdfs", "--json"]);
    assert_eq!(json.code, 2, "{}", said(&json));

    drop(dev);
    assert_eq!(engine.containers(), Vec::<String>::new());
    let ended = jadpo_in(&root, &env, &["services"]);
    assert!(
        said(&ended).contains("No `jadpo dev` is running for this project"),
        "{}",
        said(&ended)
    );
    let _ = fs::remove_dir_all(&folder);
}

/// An app whose packages run nothing has no services, and a deployable
/// that isn't running here can't be asked (chunk K11b).
#[test]
fn jadpo_services_says_what_it_cant_ask() {
    let root = folder("none-run");
    write(&root, "app.jadpo", "application {}\n");
    let env = Environment::empty();
    let listed = jadpo_in(&root, &env, &["services"]);
    assert_eq!(listed.code, 0, "{}", said(&listed));
    assert!(said(&listed).contains("No services"), "{}", said(&listed));
    let named = jadpo_in(&root, &env, &["services", "logs", "pdfs"]);
    assert_eq!(named.code, 2);
    assert!(
        said(&named).contains("There is no service `pdfs`: the app runs none"),
        "{}",
        said(&named)
    );
    let unknown = jadpo_in(&root, &env, &["services", "reboot"]);
    assert!(
        said(&unknown).contains("`reboot` isn't something `jadpo services` does"),
        "{}",
        said(&unknown)
    );
    let unnamed = jadpo_in(&root, &env, &["services", "restart"]);
    assert!(
        said(&unnamed).contains("`jadpo services restart` needs the service"),
        "{}",
        said(&unnamed)
    );
    let since = jadpo_in(
        &root,
        &env,
        &["services", "logs", "pdfs", "--since", "yesterday"],
    );
    assert!(
        said(&since).contains("`yesterday` isn't a time `--since` reads"),
        "{}",
        said(&since)
    );
    let shell = jadpo_in(
        &root,
        &env,
        &["services", "shell", "pdfs", "--deployable", "app"],
    );
    assert!(
        said(&shell).contains("`jadpo services shell` takes no `--deployable`"),
        "{}",
        said(&shell)
    );

    // Hosted elsewhere, as on Workers, its connection gives `host:` and
    // Jadpo runs nothing for it.
    let root = desk(
        "hosted",
        &runs(IMAGE, ""),
        "            host: config.pdf_url\n",
    );
    write(&root, "config.jadpo", "config {\n    pdf_url: Url\n}\n");
    assert_eq!(problems(&root), Vec::<String>::new());
    let hosted = jadpo_in(&root, &env, &["services"]);
    assert!(said(&hosted).contains("No services"), "{}", said(&hosted));

    let root = desk("not-running", &runs(IMAGE, ""), "");
    let folder = sockets("not-running");
    let env =
        Environment::empty().with_var("JADPO_SERVICES_SOCKETS", &folder.display().to_string());
    let elsewhere = jadpo_in(&root, &env, &["services", "--deployable", "app"]);
    assert_eq!(elsewhere.code, 1);
    assert!(
        said(&elsewhere).contains("`app` isn't running on this machine"),
        "{}",
        said(&elsewhere)
    );
    let undeclared = jadpo_in(&root, &env, &["services", "--deployable", "kiosk"]);
    assert!(
        said(&undeclared).contains("`kiosk` isn't one of the app's deployables"),
        "{}",
        said(&undeclared)
    );
}
