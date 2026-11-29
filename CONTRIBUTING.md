# Contributing to Jadpo

Jadpo is experimental. Contributions are accepted under the licence of
the part they change: code under the [Apache License 2.0](LICENSE), as its
section 5 provides, and documentation under [CC BY 4.0](docs/LICENSE.md). The
[roadmap](docs/roadmap.md) is the plan; [AGENTS.md](AGENTS.md) has the working
rules for people and agents alike.

## The project's repositories

- [jadpo-dev/jadpo](https://github.com/jadpo-dev/jadpo): the language,
  compiler, runtime, CLI, VS Code extension and their docs. Everything
  that ships is built from here.
- [jadpo-dev/homebrew-tap](https://github.com/jadpo-dev/homebrew-tap): the
  Homebrew formula, written by each release (`brew install jadpo-dev/tap/jadpo`).
- jadpo-dev/jadpo-website (private): the jadpo.dev site, built from this
  repository's docs bundle.

## Setup and checks

Clone [jadpo-dev/jadpo](https://github.com/jadpo-dev/jadpo). The
repository holds the language specification, the plan, the compiler (a Rust
workspace under `crates/`) and the teaching examples. `rustup` installs the
pinned toolchain from `rust-toolchain.toml`. To build `jadpo`:

```sh
cargo build --release -p jadpo-cli
```

The gate needs Python 3 and Rust, `cargo-audit` and `cargo-deny` for its
dependency checks (`cargo install --locked cargo-audit@0.22.2
cargo-deny@0.20.2`), and PostgreSQL's tools (`initdb`,
`pg_ctl`) for its live database tests: it starts one disposable server for
the run, or uses the one `JADPO_TEST_DATABASE_URL` names. It builds once,
runs its steps concurrently and prints `ok` or `FAILED` for each;
`--profile quick` leaves out the live database tests, compiled code and
the wasm32 build, skips `jadpo test` for projects with migrations (saying
so), and needs no PostgreSQL at all; `--group compiled` runs only the
differential run, every example compiled and its tests run both ways:

```sh
python3 tools/verify.py
python3 tools/verify.py --profile quick
python3 tools/verify.py --group compiled
```

Each crate's integration tests are one binary whose modules are the files
in its `tests/` folder; run one file with
`cargo test -p jadpo-cli --test integration queries::`.

The coverage-guided fuzz targets for the parser, the checker and the
request edge are outside the gate; how to run them is in
[security](docs/security.md), "Fuzzing".

A built feature no teaching example uses yet is only noted: the examples
are brought up to date once per phase, by the examples chunk at its end,
which runs `python3 tools/verify.py --require-examples` to make it fail.

To render the language specification as web pages into
`build/language-site/`:

```sh
python3 tools/docs/language_docs.py
```

## Reporting a bug

Use the [bug form](https://github.com/jadpo-dev/jadpo/issues/new?template=bug.yml): the version, what you ran, the smallest project that shows it, the full output and what you expected. A security problem goes to the private route in [SECURITY.md](SECURITY.md).

A feature request or a question uses the [feature form](https://github.com/jadpo-dev/jadpo/issues/new?template=feature.yml).

When it is switched on, an agent answers each new issue and, when a change
settles it, opens a draft pull request, which a maintainer reviews and
which passes the same gate as any other. It can't merge, release or read
the repository's secrets; [security](docs/security.md), "The issue agent",
says what it may do and how a maintainer turns it on.

## Changes

Branch from `main`, keep one roadmap chunk per pull request, and merge when CI
passes. Pull requests merge with squash: the pull request's title becomes the
one commit on `main`, so make it a Conventional Commit for the whole change
(`fix: ...`, `feat: ...`).
