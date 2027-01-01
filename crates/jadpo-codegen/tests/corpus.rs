//! The generator over the specification corpus (roadmap chunks 8.1f to
//! 8.1i): every language page's project and teaching example that checks
//! is written as a crate whose every file parses as Rust. Since chunk 8.1i
//! none is refused; a form the generator didn't compile would be named
//! where it is written. Nothing panics, and no file is written that isn't
//! Rust.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use jadpo_codegen::deployable::{Deployable, Drivers, Host, Stamp, workspace};
use jadpo_codegen::{Error, Options, generate};
use jadpo_db::{Database, File, Layout, Project};
use jadpo_plan::Plan;
use jadpo_std::parts::Part;

use crate::syntax_examples as examples;

/// How one project went.
enum Went {
    /// It has errors, so nothing runs it.
    Unchecked,
    /// Compiled, with the parts its Worker is built without.
    Compiled(Vec<Part>),
    /// Refused: each form refused, with where.
    Refused(Vec<jadpo_codegen::Refusal>),
    Problem(String),
}

/// What generating `files`'s crate gives.
fn generated(files: &[(String, String)], options: &Options) -> Went {
    let db = Database::default();
    let mut sorted = files.to_vec();
    sorted.sort();
    let inputs: Vec<File> = sorted
        .iter()
        .map(|(path, text)| File::new(&db, path.clone(), text.clone()))
        .collect();
    let layout = if files.iter().any(|(path, _)| path == "app.jadpo") {
        Layout::Project
    } else {
        Layout::Loose
    };
    let project = Project::new(
        &db,
        inputs,
        Vec::new(),
        layout,
        Default::default(),
        Vec::new(),
    );
    if jadpo_check::check(&db, project)
        .iter()
        .any(jadpo_check::blocks_running)
    {
        return Went::Unchecked;
    }
    let plan = Plan::build(&db, project);
    match std::panic::catch_unwind(|| generate(&plan, options)) {
        Ok(Ok(_)) => Went::Compiled(left_out(&plan)),
        Ok(Err(Error::Refused(refusals))) => Went::Refused(refusals),
        Ok(Err(error)) => Went::Problem(error.to_string()),
        Err(_) => Went::Problem("the generator panicked".into()),
    }
}

/// The parts a Worker of `plan` is built without, as its manifest says.
fn left_out(plan: &Plan) -> Vec<Part> {
    let stores = BTreeMap::new();
    let written = workspace(
        plan,
        &Deployable {
            name: "api",
            app: "corpus",
            host: Host::Workers(Drivers::default()),
            stamp: Stamp {
                build: "b_000000000000",
                commit: None,
                modified: false,
                compiler: "0.0.0",
                target: "wasm",
            },
            stores: &stores,
            runtime: "../crates",
            toolchain: "",
            lock: b"",
        },
    )
    .expect("a Worker");
    let manifest = String::from_utf8_lossy(&written.files["deployable/Cargo.toml"]).into_owned();
    Part::ALL
        .iter()
        .copied()
        .filter(|part| manifest.contains(&format!("\"{}\"", part.without())))
        .collect()
}

/// What a project writes only where it uses `part`: found in its own
/// source, so a use the plan and the compiler's search both miss is still
/// caught.
fn says(part: Part) -> &'static [&'static str] {
    match part {
        Part::Pages => &["\npage ", "\ncomponent "],
        Part::Passkeys => &["passkey: {"],
        Part::MagicLinks => &["magic_link: {"],
        Part::SignInProviders => &["providers: ["],
        Part::Grants => &["grants: {"],
        Part::Privacy => &["\n    privacy: {"],
        Part::OAuthProvider => &["oauth_provider: {", "oauth: {"],
        Part::Mcp => &["mcp: {"],
        Part::Emails => &["\nemail "],
        Part::Batches => &["\nbatch "],
        Part::Receiving => &["\nwebhook ", "\nqueue ", "receive: {"],
        Part::Files => &["Driver.s3", "Driver.disk"],
        Part::Erasure => &["erasure: {"],
        Part::Search => &["Driver.typesense", "Driver.meilisearch"],
        Part::Caches => &["\n        cache: {"],
        Part::Redis => &["store: redis"],
        Part::Telemetry => &["telemetry: {"],
        Part::Analytics => &["analytics: true"],
        Part::Geo => &["geo."],
        Part::Markup => &[": Html", ": Markdown", ": RichText"],
    }
}

#[test]
fn every_corpus_project_is_compiled_or_refused_by_name() {
    let options = Options {
        name: "jadpo-compiled".into(),
        runtime: "../crates".into(),
    };
    let projects = examples::projects();
    // The projects shared out over a thread per core, each checking its
    // own in a database of its own.
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut went: Vec<(usize, String, Went)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, files)) = projects.get(at) else {
                            break;
                        };
                        done.push((at, name.clone(), generated(files, &options)));
                    }
                    done
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("a worker"))
            .collect()
    });
    went.sort_by_key(|(at, _, _)| *at);
    let mut compiled = 0;
    let mut checked = 0;
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    // Each project refused, with the forms it is refused for.
    let mut refused_projects = Vec::new();
    let mut problems = Vec::new();
    // How many projects leave each part out, and how many keep it.
    let mut tallies: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    let mut wrongly = Vec::new();
    for (at, name, went) in went {
        match went {
            Went::Unchecked => {}
            Went::Compiled(without) => {
                checked += 1;
                compiled += 1;
                let written: String = projects[at]
                    .1
                    .iter()
                    .filter(|(path, _)| path.ends_with(".jadpo"))
                    .map(|(_, text)| text.as_str())
                    .collect();
                for part in Part::ALL {
                    let left = without.contains(part);
                    let tally = tallies.entry(part.without()).or_insert((0, 0));
                    if left {
                        tally.0 += 1;
                    } else {
                        tally.1 += 1;
                    }
                    // A project that writes what only this part does; one with
                    // no routes has nobody to sign in and nothing to count.
                    let uses: Vec<&str> = says(*part)
                        .iter()
                        .copied()
                        .filter(|word| written.contains(word))
                        .collect();
                    if left && !uses.is_empty() && written.contains("\nroutes ") {
                        wrongly.push(format!("{name}: {} but writes {uses:?}", part.without()));
                    }
                }
            }
            Went::Refused(refusals) => {
                checked += 1;
                let mut forms: Vec<&str> = refusals.iter().map(|r| r.form.as_str()).collect();
                forms.sort_unstable();
                forms.dedup();
                refused_projects.push(format!("{name}: {}", forms.join(", ")));
                assert!(!refusals.is_empty(), "{name}: refused for nothing");
                for refusal in refusals {
                    assert!(
                        refusal.line > 0 && !refusal.file.is_empty(),
                        "{name}: {refusal}"
                    );
                    *refused.entry(refusal.form).or_default() += 1;
                }
            }
            Went::Problem(problem) => {
                checked += 1;
                problems.push(format!("{name}: {problem}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // What is left, the forms most often refused first: `cargo test -p
    // jadpo-codegen corpus -- --nocapture` shows it.
    let mut left: Vec<(usize, String)> = refused
        .into_iter()
        .map(|(form, count)| (count, form))
        .collect();
    left.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    println!("compiled: {compiled} of {checked} projects that check; refused forms:");
    for (count, form) in &left {
        println!("{count:>6}  {form}");
    }
    println!("refused projects:");
    for project in &refused_projects {
        println!("  {project}");
    }
    assert!(compiled > 200, "no project compiled");
    println!("parts, left out and kept: {tallies:#?}");
    assert!(wrongly.is_empty(), "{}", wrongly.join("\n"));
    // Most projects use few of them. The parts no project here uses are
    // `deployable::a_worker_keeps_each_part_its_plan_names`'.
    for (part, (left, _)) in &tallies {
        assert!(*left > 0, "{part}: every project keeps it");
    }
    for part in [Part::Geo, Part::Markup] {
        assert!(
            tallies[part.without()].1 > 0,
            "{part:?}: no project keeps it"
        );
    }
    assert!(tallies.values().filter(|(_, kept)| *kept > 0).count() >= 10);
    assert!(
        refused_projects.is_empty(),
        "refused: {}",
        refused_projects.join("\n")
    );
}
