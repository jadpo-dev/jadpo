//! Path IDs on requests (area 16, "Path IDs"; chunk E1). A lobby whose
//! action refuses to welcome nobody and asks a function for its
//! salutation answers three requests in `jadpo dev`, interpreted here and compiled
//! natively in `deployable.rs`: each request's root span carries its path
//! and its key, its failure's event the same, `jadpo trace` shows them
//! and `jadpo traces --path` chooses by them; `jadpo path <build>
//! <path>` draws from the number alone the way
//! each went, the same from either executor, and refuses a number or a
//! build that isn't one.

use std::path::Path;

use jadpo_cli::run;
use jadpo_term::Environment;
use serde_json::Value;

use super::http::{Dev, tempdir};

/// The lobby's files.
pub(crate) fn project_at(root: &Path, application: &str) {
    let files = [
        ("app.jadpo", application),
        ("config.jadpo", "config {\n    collector: Url\n}\n"),
        (
            "policy.jadpo",
            "use lobby\n\npolicy {\n    actions: {\n        lobby.welcome_guest: [Access.public]\n    }\n}\n",
        ),
        (
            "domains/lobby/types/guest_name.jadpo",
            "/// What a guest is called.\ntype GuestName = Text {}\n",
        ),
        (
            "domains/lobby/types/reception.jadpo",
            "use lobby/types { GuestName }\n\n/// What a guest is told.\ntype Reception = Output {\n    salutation: GuestName\n}\n",
        ),
        (
            "domains/lobby/types/doorbell.jadpo",
            "use lobby/types { GuestName }\n\n/// Who rang.\ntype Doorbell = Input {\n    name: GuestName\n}\n",
        ),
        (
            "domains/lobby/failures/no_guest.jadpo",
            "/// No one rang.\ntype NoGuest = Failure {\n    kind: FailureKind.invalid_value\n    message: \"No one rang.\"\n}\n",
        ),
        ("domains/lobby/actions/welcome_guest.jadpo", WELCOME),
        (
            "domains/lobby/routes/lobby.jadpo",
            "use lobby/types { Doorbell, Reception }\nuse lobby/actions { welcome_guest }\n\n/// The lobby.\nroutes Lobby {\n    prefix: /lobby\n\n    /// Welcomes a guest.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: Doorbell\n        output: Reception\n        run: welcome_guest(input)\n    }\n}\n",
        ),
    ];
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(text) {
            std::fs::write(&path, text).expect("written");
        }
    }
}

/// The action and the function it asks: area 16's example.
const WELCOME: &str = "use lobby/types { Doorbell, GuestName, Reception }
use lobby/failures { NoGuest }

/// The salutation a guest called `name` gets.
function salutation_for(name: GuestName) -> GuestName {
    if (name == \"Ada Lovelace\") {
        return \"Welcome back\"
    }
    return name
}

/// Welcomes whoever rings.
action welcome_guest(guest: Doorbell) fails NoGuest -> Reception {
    if (guest.name == \"Nemo\") {
        reject NoGuest
    }
    return Reception {
        salutation: salutation_for(guest.name)
    }
}
";

/// The application `jadpo dev` runs: nowhere to send telemetry, which it
/// keeps on the machine all the same.
pub(crate) const APPLICATION: &str = "application {}\n";

/// The application a native deployable runs: its telemetry sent to the
/// collector its setting names, each request on a new path sent whole.
pub(crate) const SENDING: &str =
    "application {\n    telemetry: {\n        endpoint: config.collector\n    }\n}\n";

/// The requests each host is sent: a returning visitor, a new one and
/// nobody, each with what `jadpo path` draws for its path below its
/// headline.
pub(crate) const REQUESTS: [(&str, u16, &str); 3] = [
    (
        "Ada Lovelace",
        200,
        "  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == \"Nemo\") {  no condition held
    function  salutation_for          domains/lobby/actions/welcome_guest.jadpo:5
      if        :6  if (name == \"Ada Lovelace\") {
      return    :7  return \"Welcome back\"
    return    :17  return Reception {
",
    ),
    (
        "Grace Hopper",
        200,
        "  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == \"Nemo\") {  no condition held
    function  salutation_for          domains/lobby/actions/welcome_guest.jadpo:5
      if        :6  if (name == \"Ada Lovelace\") {  no condition held
      return    :9  return name
    return    :17  return Reception {
",
    ),
    (
        "Nemo",
        422,
        "  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == \"Nemo\") {
    stopped   :15  reject NoGuest
",
    ),
];

/// Runs `jadpo` in `root`: its code, output and error.
pub(crate) fn jadpo(root: &Path, args: &[&str]) -> (u8, String, String) {
    let env = Environment::empty().with_cwd(root);
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let output = run(&args, &env);
    (output.code, output.stdout, output.stderr)
}

/// An attribute's text in an OTLP attribute list.
pub(crate) fn attribute(list: &Value, key: &str) -> Option<String> {
    list.as_array()?
        .iter()
        .find(|attribute| attribute["key"] == key)
        .and_then(|attribute| attribute["value"]["stringValue"].as_str())
        .map(str::to_string)
}

/// Every root span in OTLP trace payloads.
pub(crate) fn roots(payloads: &[Value]) -> Vec<Value> {
    payloads
        .iter()
        .flat_map(|payload| {
            payload["resourceSpans"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .flat_map(|resource| {
            resource["scopeSpans"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .flat_map(|scope| scope["spans"].as_array().cloned().unwrap_or_default())
        .filter(|span| span["kind"] == 2)
        .collect()
}

/// The path and key of each request in `roots`, in the order of
/// [`REQUESTS`], found by the request ids `ids` its answers carried, in
/// that order: a collector may be sent the traces in another.
pub(crate) fn paths_of(roots: &[Value], ids: &[String]) -> Vec<(String, String)> {
    ids.iter()
        .map(|id| {
            let span = roots
                .iter()
                .find(|span| {
                    attribute(&span["attributes"], "jadpo.request_id").as_ref() == Some(id)
                })
                .unwrap_or_else(|| panic!("no root span for {id}"));
            (
                attribute(&span["attributes"], "jadpo.path").expect("a path"),
                attribute(&span["attributes"], "jadpo.path_key").expect("a key"),
            )
        })
        .collect()
}

/// What `jadpo path <build> <path>` draws below its headline, whose
/// path, key and build it checks.
pub(crate) fn drawn(root: &Path, build: &str, (path, key): &(String, String)) -> String {
    let (code, out, err) = jadpo(root, &["path", build, path]);
    assert_eq!(code, 0, "{out}{err}");
    let (headline, rest) = out.split_once('\n').expect("a headline");
    assert_eq!(
        headline,
        format!("POST /lobby  path {path} · {key} · build {build}"),
        "{out}"
    );
    rest.to_string()
}

/// Each request's path draws the way it went, and its `--json` holds the
/// same frames.
pub(crate) fn each_draws_its_way(root: &Path, build: &str, paths: &[(String, String)]) {
    for ((name, _, expected), id) in REQUESTS.iter().zip(paths) {
        assert_eq!(&drawn(root, build, id), expected, "{name}");
    }
    let (code, out, _) = jadpo(root, &["path", build, &paths[2].0, "--json"]);
    assert_eq!(code, 0, "{out}");
    let document: Value = serde_json::from_str(&out).expect("JSON");
    let data = &document["data"];
    assert_eq!(data["key"], paths[2].1.as_str());
    assert_eq!(data["route"]["id"], "route POST /lobby");
    assert_eq!(data["frame"]["callable"], "action welcome_guest");
    let steps = data["frame"]["steps"].as_array().expect("steps");
    assert_eq!(steps[0]["step"], "if");
    assert_eq!(steps[0]["went"], "arm");
    assert_eq!(steps[1]["step"], "stopped");
    assert_eq!(steps[1]["kind"], "reject");
}

/// `jadpo dev` keeps each request's path and key on its root span, its
/// failure's event and its timeline, and `jadpo path dev` draws each.
#[test]
fn jadpo_dev_s_paths_draw_the_way_each_request_went() {
    let dir = tempdir::Dir::new("path-ids-dev");
    project_at(dir.path(), APPLICATION);
    // Nothing is sent: the setting only has to be there.
    std::fs::write(
        dir.path().join(".env.local"),
        "COLLECTOR=http://127.0.0.1:9\n",
    )
    .expect("written");
    let (code, out, err) = jadpo(dir.path(), &["records", "update"]);
    assert_eq!(code, 0, "{out}{err}");
    let dev = Dev::start_without_database(dir.path());
    let mut ids = Vec::new();
    for (name, status, _) in REQUESTS {
        let answered = dev.send("POST", "/lobby", &[], &format!("{{\"name\": \"{name}\"}}"));
        assert_eq!(answered.status, status, "{name}");
        ids.push(answered.header("x-request-id").expect("an id").to_string());
    }
    let kept = dir.path().join("build/dev/telemetry/traces.jsonl");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let payloads = loop {
        let payloads: Vec<Value> = std::fs::read_to_string(&kept)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if roots(&payloads).len() >= 3 {
            break payloads;
        }
        assert!(
            std::time::Instant::now() < until,
            "three traces weren't kept"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let paths = paths_of(&roots(&payloads), &ids);
    // Three ways, three paths and three keys.
    assert_ne!(paths[0], paths[1]);
    assert_ne!(paths[1], paths[2]);
    for (_, key) in &paths {
        assert!(key.starts_with("pk_") && key.len() == 19, "{key}");
    }
    // The refusal's event carries its path too.
    let logs = std::fs::read_to_string(dir.path().join("build/dev/telemetry/logs.jsonl"))
        .expect("logs kept");
    assert!(logs.contains(&paths[2].1), "{logs}");
    // And `jadpo trace` shows it.
    let traces = std::fs::read_to_string(dir.path().join("build/dev/timelines.jsonl"))
        .expect("timelines kept");
    let last: Value =
        serde_json::from_str(traces.lines().last().expect("a timeline")).expect("JSON");
    assert_eq!(last["pathId"], paths[2].0.as_str());
    let id = last["requestId"].as_str().expect("an id").to_string();
    let (code, out, _) = jadpo(dir.path(), &["trace", &id]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains(&format!("  path      {} · {}", paths[2].0, paths[2].1)),
        "{out}"
    );
    // `jadpo traces --path` chooses a request by its path or its key.
    for chosen in [&paths[2].0, &paths[2].1] {
        let (code, out, _) = jadpo(dir.path(), &["traces", "--path", chosen, "--json"]);
        assert_eq!(code, 0, "{out}");
        let document: Value = serde_json::from_str(&out).expect("JSON");
        let traces = document["data"]["traces"].as_array().expect("traces");
        assert_eq!(traces.len(), 1, "{out}");
    }
    drop(dev);
    each_draws_its_way(dir.path(), "dev", &paths);
}

/// A number that isn't a path of the build, a build this source doesn't
/// make, and something that isn't a number, are each refused, saying why.
#[test]
fn a_path_or_a_build_that_isnt_one_is_refused() {
    let dir = tempdir::Dir::new("path-ids-refused");
    project_at(dir.path(), APPLICATION);
    let (code, out, err) = jadpo(dir.path(), &["records", "update"]);
    assert_eq!(code, 0, "{out}{err}");
    for (args, said) in [
        (vec!["path"], "`jadpo path` takes a build and a path"),
        (vec!["path", "dev", "forty"], "`forty` isn't a path"),
        (
            vec!["path", "dev", "123456789012345678901234567890"],
            "`123456789012345678901234567890` isn't a path of `dev`",
        ),
        (
            vec!["path", "b_000000000000", "1"],
            "`b_000000000000` isn't a build of this source",
        ),
    ] {
        let (code, out, err) = jadpo(dir.path(), &args);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        let text = format!("{out}{err}");
        assert!(text.contains(said), "{args:?}: {text}");
        assert!(text.contains("cli.path_arguments"), "{args:?}: {text}");
    }
}
