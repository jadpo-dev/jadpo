//! `jadpo config push --workers <program>` (area 10, "Values on Workers";
//! chunk T9) against a stand-in for Wrangler on `PATH`, which records the
//! arguments and the standard input it is given and answers `secret list`
//! from what it holds: no network and no Cloudflare. Each value reaches
//! Wrangler on its standard input alone, never as an argument, and nothing
//! printed holds one.

use std::fs;
use std::path::{Path, PathBuf};

use jadpo_cli::config_push::{PushArgs, Setting, Standing, push_with};
use jadpo_cli::{Output, Session, run};
use jadpo_term::{Environment, Screen, Style};

use crate::support;

/// The values typed in these tests; never printed.
const REDIS: &str = "rediss://default:s3cr3t-pass@cache.example.test:6380";
const EMAIL: &str = "librarian@example.test";

/// A catalogue with a Workers program and a server program: a database
/// reached through Hyperdrive, the key its sealed titles are read with, a
/// plain required setting, one with a default, and the secret address of
/// the Redis its rate limits are counted in.
const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        "application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
    rate_limits: {
        store: cache
    }
    field_encryption_key: config.field_encryption_key
    deployables: {
        web: {
            serves: [main]
            runs: [Trigger.schedules]
            target: Target.wasm
        }
        server: {
            serves: [main]
        }
    }
}
",
    ),
    (
        "config.jadpo",
        "use books/types { ListSize }

config {
    database_url: PostgresUrl
    field_encryption_key: EncryptionKey
    librarian_email: Email
    page_size: ListSize {
        default: 25
    }
    redis_url: RedisUrl
}
",
    ),
    (
        "policy.jadpo",
        "use books\n\npolicy {\n    actions: {\n        books.shelf: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/books/types/list_size.jadpo",
        "type ListSize = Int {\n    min: 1\n    max: 100\n}\n",
    ),
    (
        "domains/books/types/shelf_view.jadpo",
        "use books/types { ListSize }\n\n/// How the catalogue lists books.\ntype ShelfView = Output {\n    contact: Email\n    page_size: ListSize\n}\n",
    ),
    (
        "domains/books/entities/book.jadpo",
        "/// A book the library lends.
entity Book {
    id: Uuid
    title: Text {
        min_length: 1
        max_length: 200
        encrypted: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
",
    ),
    (
        "domains/books/actions/shelf.jadpo",
        "use books/types { ShelfView }

/// How the catalogue lists books.
action shelf() -> ShelfView {
    return ShelfView {
        contact: config.librarian_email
        page_size: config.page_size
    }
}
",
    ),
    (
        "domains/books/routes/books.jadpo",
        "use books/actions { shelf }
use books/types { ShelfView }

/// The library's catalogue.
routes Books {
    prefix: /books

    /// How the catalogue lists books.
    GET /shelf {
        authentication: RouteAuthentication.none
        output: ShelfView
        run: shelf()
    }
}
",
    ),
];

/// The stand-in for Wrangler. It appends each command line to `argv` and
/// each standard input to `stdin`, in `$FAKE_STATE`; `secret list` gives
/// the names in `secrets` as Wrangler's JSON, or Wrangler's "not found"
/// when `missing` is there, or fails as a signed-out Wrangler does when
/// `signed-out` is; `secret bulk` adds the names it is given to `secrets`,
/// unless `drops` is there.
const FAKE: &str = r#"#!/bin/sh
state="$FAKE_STATE"
printf '%s\n' "$*" >> "$state/argv"
printf '%s\n' "$WRANGLER_LOG_SANITIZE" > "$state/sanitize"
case "$1 $2" in
  "secret list")
    if [ -f "$state/signed-out" ]; then
      echo '✘ [ERROR] In a non-interactive environment, it'"'"'s necessary to set a CLOUDFLARE_API_TOKEN environment variable for wrangler to work. Please go to https://developers.cloudflare.com/fundamentals/api/get-started/create-token/ for instructions on how to create an api token, and assign its value to CLOUDFLARE_API_TOKEN.' >&2
      exit 1
    fi
    if [ -f "$state/missing" ]; then
      name=$(printf '%s\n' "$*" | sed -n 's/.*--name \([^ ]*\).*/\1/p')
      echo "✘ [ERROR] Worker \"$name\" not found." >&2
      exit 1
    fi
    printf '['
    first=1
    if [ -f "$state/secrets" ]; then
      while read -r name; do
        [ -z "$name" ] && continue
        [ $first = 1 ] || printf ','
        first=0
        printf '{"name":"%s","type":"secret_text"}' "$name"
      done < "$state/secrets"
    fi
    printf ']\n'
    ;;
  "secret bulk")
    cat > "$state/batch"
    cat "$state/batch" >> "$state/stdin"
    if [ ! -f "$state/drops" ]; then
      grep -o '"[A-Z0-9_]*":' "$state/batch" | tr -d '":' >> "$state/secrets"
      rm -f "$state/missing"
    fi
    rm -f "$state/batch"
    echo "Finished processing secrets file:"
    ;;
esac
"#;

struct Fixture {
    root: PathBuf,
    state: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    /// The project, and a Wrangler on `PATH` holding `secrets`.
    fn new(name: &str, secrets: &[&str]) -> Fixture {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("config-push-{name}"));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("books");
        for (path, text) in FILES {
            let path = root.join(path);
            fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            fs::write(path, text).expect("write");
        }
        for args in [
            &["migrate", "new", "initial"][..],
            &["records", "update"][..],
        ] {
            let output = jadpo(&root, Environment::empty(), args);
            assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
        }
        let bin = base.join("bin");
        fs::create_dir_all(&bin).expect("bin");
        let wrangler = bin.join("wrangler");
        fs::write(&wrangler, FAKE).expect("fake wrangler");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&wrangler, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let state = base.join("state");
        fs::create_dir_all(&state).expect("state");
        fs::write(state.join("secrets"), secrets.join("\n") + "\n").expect("secrets");
        Fixture { root, state, bin }
    }

    fn environment(&self) -> Environment {
        Environment::empty()
            .with_var("PATH", &format!("{}:/usr/bin:/bin", self.bin.display()))
            .with_var("FAKE_STATE", &self.state.display().to_string())
    }

    fn at_terminal(&self) -> Environment {
        self.environment().with_terminals(true, true, true)
    }

    fn push(&self, args: &[&str]) -> Output {
        let mut all = vec!["config", "push"];
        all.extend_from_slice(args);
        jadpo(&self.root, self.environment(), &all)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.state.join(file)).unwrap_or_default()
    }

    fn mark(&self, file: &str) {
        fs::write(self.state.join(file), "").expect("mark");
    }

    /// The prompts' session for `args`, at a terminal.
    fn session(&self, args: &[&str]) -> PushArgs {
        let mut all = vec!["config", "push"];
        all.extend_from_slice(args);
        let output = jadpo(&self.root, self.at_terminal(), &all);
        match output.session {
            Some(Session::ConfigPush(args)) => *args,
            other => panic!("no prompts: {other:?}\n{}{}", output.stdout, output.stderr),
        }
    }
}

fn jadpo(cwd: &Path, env: Environment, args: &[&str]) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut output = run(&args, &env.with_cwd(cwd));
    output.stdout = support::without_run_time(&output.stdout);
    output
}

fn plain(screen: &Screen) -> String {
    screen.render(&Style::new(jadpo_term::Mode::Plain))
}

/// Answers each prompt with the next of `answers`, recording which
/// variables were asked for.
fn answering<'a>(
    answers: &'a [&'a str],
    asked: &'a mut Vec<String>,
) -> impl FnMut(&Setting) -> Result<String, String> + 'a {
    let mut next = answers.iter();
    move |setting: &Setting| {
        asked.push(setting.variable.clone());
        next.next()
            .map(|answer| answer.to_string())
            .ok_or_else(|| "No more answers.".to_string())
    }
}

// --- seeing how things stand ----------------------------------------------------------

#[test]
fn a_dry_run_lists_how_each_setting_stands_on_cloudflare_and_asks_nothing() {
    let fixture = Fixture::new(
        "dry-run",
        &["FIELD_ENCRYPTION_KEY", "REDIS_URL", "OLD_TOKEN"],
    );
    let output = fixture.push(&["--workers", "web", "--dry-run"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(
        output.stdout,
        "Settings for books-web
  field_encryption_key  set      FIELD_ENCRYPTION_KEY
  librarian_email       missing  LIBRARIAN_EMAIL
  page_size             default  PAGE_SIZE
  redis_url             set      REDIS_URL

Not declared by the app
  OLD_TOKEN  left as it is

dry run: 1 to ask for, 2 set, 1 default

next: jadpo config push --workers web  asks for it and stores it
"
    );
    // The database's address is a Hyperdrive binding, not a secret, and a
    // dry run only lists.
    assert!(!output.stdout.contains("DATABASE_URL"), "{}", output.stdout);
    assert_eq!(
        fixture.read("argv"),
        "secret list --format json --name books-web\n"
    );
    assert_eq!(fixture.read("stdin"), "");
}

#[test]
fn a_dry_run_as_json_says_whether_the_worker_is_ready() {
    let fixture = Fixture::new(
        "dry-run-json",
        &["FIELD_ENCRYPTION_KEY", "LIBRARIAN_EMAIL", "REDIS_URL"],
    );
    let output = fixture.push(&["--workers", "web", "--dry-run", "--json"]);
    assert_eq!(output.code, 0, "{}", output.stdout);
    let document: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    let data = &document["data"];
    assert_eq!(data["worker"], "books-web");
    assert_eq!(data["exists"], true);
    assert_eq!(data["ready"], true);
    assert_eq!(
        data["settings"],
        serde_json::json!([
            {"name": "field_encryption_key", "variable": "FIELD_ENCRYPTION_KEY", "secret": true, "state": "set"},
            {"name": "librarian_email", "variable": "LIBRARIAN_EMAIL", "secret": false, "state": "set"},
            {"name": "page_size", "variable": "PAGE_SIZE", "secret": false, "state": "default"},
            {"name": "redis_url", "variable": "REDIS_URL", "secret": true, "state": "set"},
        ])
    );
    assert_eq!(data["undeclared"], serde_json::json!([]));
}

#[test]
fn a_reset_set_and_environment_are_shown_and_handed_to_wrangler() {
    let fixture = Fixture::new(
        "flags",
        &[
            "FIELD_ENCRYPTION_KEY",
            "FIELD_ENCRYPTION_KEY_PREVIOUS",
            "LIBRARIAN_EMAIL",
            "REDIS_URL",
        ],
    );
    let output = fixture.push(&[
        "--workers",
        "web",
        "--env",
        "staging",
        "--reset",
        "librarian_email",
        "--reset",
        "field_encryption_key",
        "--set",
        "page_size",
        "--dry-run",
    ]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stdout.contains(
            "Settings for books-web-staging
  field_encryption_key  reset    FIELD_ENCRYPTION_KEY
  librarian_email       reset    LIBRARIAN_EMAIL
  page_size             missing  PAGE_SIZE
"
        ),
        "{}",
        output.stdout
    );
    // A rotating key's `_PREVIOUS` is the app's, so it isn't listed as
    // undeclared.
    assert!(!output.stdout.contains("Not declared"), "{}", output.stdout);
    assert!(
        output.stdout.contains(
            "next: jadpo config push --workers web --env staging --set page_size --reset librarian_email --reset field_encryption_key"
        ),
        "{}",
        output.stdout
    );
    assert_eq!(
        fixture.read("argv"),
        "secret list --format json --name books-web --env staging\n"
    );
}

#[test]
fn a_worker_not_on_cloudflare_yet_lacks_everything() {
    let fixture = Fixture::new("no-worker", &[]);
    fixture.mark("missing");
    let output = fixture.push(&["--workers", "web", "--dry-run"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output
            .stdout
            .contains("field_encryption_key  missing  FIELD_ENCRYPTION_KEY"),
        "{}",
        output.stdout
    );
    assert!(
        output
            .stdout
            .contains("dry run: 2 to ask for, 1 to make, 1 default, no Worker yet"),
        "{}",
        output.stdout
    );
}

// --- pushing -------------------------------------------------------------------------

#[test]
fn values_are_checked_then_reach_wrangler_on_its_standard_input_only() {
    let fixture = Fixture::new("push", &["OLD_TOKEN"]);
    let args = fixture.session(&["--workers", "web"]);
    assert_eq!(args.worker, "books-web");
    assert_eq!(
        args.settings
            .iter()
            .map(|s| (s.variable.as_str(), s.standing))
            .collect::<Vec<_>>(),
        vec![
            ("FIELD_ENCRYPTION_KEY", Standing::Missing),
            ("LIBRARIAN_EMAIL", Standing::Missing),
            ("PAGE_SIZE", Standing::Default),
            ("REDIS_URL", Standing::Missing),
        ]
    );
    let mut asked = Vec::new();
    let mut prompts = Vec::new();
    // The first email breaks `Email` and is asked for again; the key is
    // made, never asked for.
    let answers = ["not-an-email", EMAIL, REDIS];
    let screen = push_with(
        &args,
        &mut answering(&answers, &mut asked),
        &mut prompts,
        &Style::new(jadpo_term::Mode::Plain),
    )
    .unwrap_or_else(|problem| panic!("{problem:?}"));
    assert_eq!(asked, ["LIBRARIAN_EMAIL", "LIBRARIAN_EMAIL", "REDIS_URL"]);
    let prompts = String::from_utf8(prompts).expect("text");
    assert!(prompts.contains("? Enter REDIS_URL  hidden"), "{prompts}");
    assert!(!prompts.contains("FIELD_ENCRYPTION_KEY"), "{prompts}");
    assert!(
        prompts.contains("? Enter LIBRARIAN_EMAIL  visible"),
        "{prompts}"
    );
    assert!(
        prompts.contains("rule: configuration.value_invalid"),
        "{prompts}"
    );
    assert!(prompts.contains("breaks `format`"), "{prompts}");
    let shown = plain(&screen);
    assert_eq!(
        shown,
        "Not declared by the app
  OLD_TOKEN  left as it is

Stored 3 settings on books-web
    worker   books-web
    stored   LIBRARIAN_EMAIL, REDIS_URL
    made     FIELD_ENCRYPTION_KEY, a new key no one has seen
    default  PAGE_SIZE

next: npx wrangler deploy  from build/target/web, so the Worker runs with them
"
    );
    // Every value went in one `secret bulk`, as JSON on its standard input.
    let stdin: serde_json::Value = serde_json::from_str(&fixture.read("stdin")).expect("JSON");
    let key = stdin["FIELD_ENCRYPTION_KEY"]
        .as_str()
        .expect("a key")
        .to_string();
    // 32 random bytes as unpadded Base64url.
    assert_eq!(key.len(), 43, "{key}");
    assert_eq!(
        stdin,
        serde_json::json!({
            "FIELD_ENCRYPTION_KEY": key,
            "LIBRARIAN_EMAIL": EMAIL,
            "REDIS_URL": REDIS,
        })
    );
    let argv = fixture.read("argv");
    assert_eq!(
        argv,
        "secret list --format json --name books-web
secret bulk --name books-web
secret list --format json --name books-web
"
    );
    for value in [key.as_str(), EMAIL, REDIS, "not-an-email"] {
        assert!(!argv.contains(value), "{argv}");
        assert!(!shown.contains(value), "{shown}");
        assert!(!prompts.contains(value), "{prompts}");
    }
    // Wrangler's debug log is kept from writing request bodies.
    assert_eq!(fixture.read("sanitize"), "true\n");
    // Nothing on Cloudflare is deleted: no `null` and no `secret delete`.
    assert!(!fixture.read("stdin").contains("null"));
    assert!(!argv.contains("delete"), "{argv}");
}

#[test]
fn a_value_that_keeps_breaking_its_type_stops_with_nothing_stored() {
    let fixture = Fixture::new("invalid", &["FIELD_ENCRYPTION_KEY", "REDIS_URL"]);
    let args = fixture.session(&["--workers", "web", "--set", "page_size"]);
    let mut asked = Vec::new();
    let answers = [EMAIL, "500", "0", "101"];
    let problem = push_with(
        &args,
        &mut answering(&answers, &mut asked),
        &mut Vec::new(),
        &Style::new(jadpo_term::Mode::Plain),
    )
    .expect_err("refused");
    assert_eq!(problem.rule.id, "configuration.value_invalid");
    assert!(problem.message.contains("`page_size`"), "{problem:?}");
    assert_eq!(
        asked,
        ["LIBRARIAN_EMAIL", "PAGE_SIZE", "PAGE_SIZE", "PAGE_SIZE"]
    );
    assert_eq!(fixture.read("stdin"), "");
    assert!(!fixture.read("argv").contains("bulk"));
}

#[test]
fn a_bulk_that_stores_nothing_is_caught_by_listing_again() {
    let fixture = Fixture::new("dropped", &["FIELD_ENCRYPTION_KEY", "REDIS_URL"]);
    fixture.mark("drops");
    let args = fixture.session(&["--workers", "web"]);
    let mut asked = Vec::new();
    let problem = push_with(
        &args,
        &mut answering(&[EMAIL], &mut asked),
        &mut Vec::new(),
        &Style::new(jadpo_term::Mode::Plain),
    )
    .expect_err("refused");
    assert_eq!(problem.rule.id, "cli.config_push_failed");
    assert!(
        format!("{problem:?}").contains("`LIBRARIAN_EMAIL`"),
        "{problem:?}"
    );
}

#[test]
fn nothing_to_push_needs_no_terminal() {
    let fixture = Fixture::new(
        "nothing",
        &["FIELD_ENCRYPTION_KEY", "LIBRARIAN_EMAIL", "REDIS_URL"],
    );
    let output = fixture.push(&["--workers", "web"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert_eq!(
        output.stdout,
        "Nothing to push to books-web
    worker   books-web
    kept     FIELD_ENCRYPTION_KEY, LIBRARIAN_EMAIL, REDIS_URL
    default  PAGE_SIZE
"
    );
}

#[test]
fn without_a_terminal_it_refuses_naming_what_it_would_ask_for() {
    let fixture = Fixture::new("no-terminal", &["FIELD_ENCRYPTION_KEY", "REDIS_URL"]);
    let output = fixture.push(&["--workers", "web"]);
    assert_eq!(output.code, 2, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stderr.contains("rule: cli.config_tty_required"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains("`LIBRARIAN_EMAIL`"),
        "{}",
        output.stderr
    );
    assert!(
        output
            .stderr
            .contains("Ask the person to run `jadpo config push --workers web` themselves"),
        "{}",
        output.stderr
    );
    assert!(!fixture.read("argv").contains("bulk"));
}

#[test]
fn prompts_refuse_json() {
    let fixture = Fixture::new("json", &[]);
    let output = jadpo(
        &fixture.root,
        fixture.at_terminal(),
        &["config", "push", "--workers", "web", "--json"],
    );
    assert_eq!(output.code, 2, "{}", output.stdout);
    assert!(
        output.stdout.contains("cli.config_arguments"),
        "{}",
        output.stdout
    );
    assert!(output.session.is_none());
}

#[test]
fn the_field_key_is_reset_only_once_the_worker_holds_its_previous_one() {
    let fixture = Fixture::new(
        "reset-key",
        &["FIELD_ENCRYPTION_KEY", "LIBRARIAN_EMAIL", "REDIS_URL"],
    );
    let output = fixture.push(&["--workers", "web", "--reset", "field_encryption_key"]);
    assert_eq!(output.code, 2, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stderr.contains("rule: cli.config_reset_refused"),
        "{}",
        output.stderr
    );
    assert!(
        output
            .stderr
            .contains("npx wrangler secret put FIELD_ENCRYPTION_KEY_PREVIOUS --name books-web"),
        "{}",
        output.stderr
    );

    fs::write(
        fixture.state.join("secrets"),
        "FIELD_ENCRYPTION_KEY\nFIELD_ENCRYPTION_KEY_PREVIOUS\nLIBRARIAN_EMAIL\nREDIS_URL\n",
    )
    .expect("secrets");
    // A new key is made, so it needs no terminal: an agent can rotate it.
    let output = fixture.push(&["--workers", "web", "--reset", "field_encryption_key"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output
            .stdout
            .contains("made     FIELD_ENCRYPTION_KEY, a new key no one has seen"),
        "{}",
        output.stdout
    );
    let stdin: serde_json::Value = serde_json::from_str(&fixture.read("stdin")).expect("JSON");
    let keys: Vec<&String> = stdin.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["FIELD_ENCRYPTION_KEY"]);
}

// --- what it refuses ---------------------------------------------------------------

#[test]
fn wrangler_missing_or_signed_out_is_reported_with_nothing_stored() {
    let fixture = Fixture::new("no-wrangler", &[]);
    let empty = fixture.state.join("empty-bin");
    fs::create_dir_all(&empty).expect("empty");
    let output = jadpo(
        &fixture.root,
        Environment::empty().with_var("PATH", &empty.display().to_string()),
        &["config", "push", "--workers", "web", "--dry-run"],
    );
    assert_eq!(output.code, 2, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stderr.contains("rule: cli.config_push_failed"),
        "{}",
        output.stderr
    );
    assert!(output.stderr.contains("`npx`"), "{}", output.stderr);

    fixture.mark("signed-out");
    let output = fixture.push(&["--workers", "web", "--dry-run"]);
    assert_eq!(output.code, 2, "{}{}", output.stdout, output.stderr);
    assert!(
        output.stderr.contains("rule: cli.config_push_failed"),
        "{}",
        output.stderr
    );
    assert!(
        output.stderr.contains(
            "stopped: In a non-interactive environment, it's necessary to set a CLOUDFLARE_API_TOKEN environment variable for wrangler to work. Nothing was stored."
        ),
        "{}",
        output.stderr
    );
}

#[test]
fn bad_arguments_are_config_argument_errors() {
    let fixture = Fixture::new("arguments", &[]);
    for (args, says) in [
        (&["--dry-run"][..], "needs `--workers <program>`"),
        (
            &["--workers", "wbe", "--dry-run"][..],
            "Did you mean `web`?",
        ),
        (
            &["--workers", "server", "--dry-run"][..],
            "isn't built for Workers",
        ),
        (
            &[
                "--workers",
                "web",
                "--reset",
                "librarian_emial",
                "--dry-run",
            ][..],
            "Did you mean `librarian_email`?",
        ),
        (
            &["--workers", "web", "--reset", "database_url", "--dry-run"][..],
            "through Hyperdrive",
        ),
        (
            &["--workers", "web", "--env", "two words", "--dry-run"][..],
            "isn't a Wrangler environment's name",
        ),
    ] {
        let output = fixture.push(args);
        assert_eq!(
            output.code, 2,
            "{args:?}: {}{}",
            output.stdout, output.stderr
        );
        assert!(
            output.stderr.contains("rule: cli.config_arguments"),
            "{args:?}: {}",
            output.stderr
        );
        assert!(output.stderr.contains(says), "{args:?}: {}", output.stderr);
    }
    // None of them reached Wrangler.
    assert_eq!(fixture.read("argv"), "");
}

#[test]
fn the_pinned_wrangler_is_the_one_the_workers_tools_install() {
    let package: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/workers/package.json"),
        )
        .expect("the Workers tools' package.json"),
    )
    .expect("JSON");
    assert_eq!(
        package["dependencies"]["wrangler"],
        jadpo_cli::config_push::WRANGLER_RELEASE
    );
}
