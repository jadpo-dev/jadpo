# Security

Who attacks something built with Jadpo, or Jadpo itself, what each can
reach, and what stops them. The rules themselves are on the area pages and
in [compiler and runtime](compiler-runtime.md); this page says which ones
carry the weight. How to report a vulnerability is in
[SECURITY.md](../SECURITY.md).

## A Jadpo app

| Who | What they can send | What holds them |
|---|---|---|
| Anyone on the internet | Any bytes to any route | The request edge ([HTTP](language/07-http.md), "What is built"; compiler/runtime §2.6, "Deadlines and request limits"): hyper's framing, 1 MiB bodies, header, body and write timeouts, 1,024 connections natively and one rate-limit count per client; generic 500s that name no internals |
| A signed-in user | Requests under their own session or token | [Sign-in and identity](language/08-identity.md): 32-byte random credentials kept only as BLAKE3 verifiers, constant-time comparison, `SameSite=Strict` cookies with a CSRF token and an `Origin` on writes; passkeys added and managed only from a browser session; a route with `confirm: Confirmation.passkey` runs only for that person's own passkey, for that request, once, within two minutes, so a stolen session or token isn't enough; an OAuth grant's consent completes only for the caller who started it, in the browser holding its binding cookie or by the same API token posting its one-time completion code ([OAuth grants](language/11-integrations.md#connecting)), so a consent address sent to someone else connects nothing |
| A user of another tenant | Ids and references of records they can't see | [Policy](language/09-policy.md): every statement's grants and tenancy in its own SQL; references kept inside the tenant; a record moved to another tenant only where its mover could create it there; unique rules within each tenant |
| A webhook sender | Requests to the app's webhook routes | [External services](language/11-integrations.md), "Webhooks": each scheme checked over the raw body in constant time, a 5-minute window and 30 days of ids against replays |
| A provider, or whoever answers for it | Answers to the app's calls | One outside-call path: HTTPS only, no redirects, a size cap and timeouts, answers decoded to the operation's type; natively, names resolved and private, loopback, link-local and metadata addresses refused before connecting; on Workers, `global_fetch_strictly_public` |
| An agent naming itself by a metadata document | An `https` address the app reads | [Clients named by a metadata document](language/08-identity.md#clients-named-by-a-metadata-document): read only while the app serves tools, through the same outside-call guard (HTTPS, public addresses only, checked natively on each connection's resolved address, `global_fetch_strictly_public` on Workers), no redirects, three seconds and 5 KB; ten reads a minute per address; every refusal the same `400`; the document's `client_id` must be its address exactly |
| Someone whose text reaches a call | Values in a provider's path, query or body | Placeholders escaped as one path segment each (`.`, `..` and empty refused); query and body as JSON |
| A model | Its answers | No tool calling; data blocks escaped against closing tags in every encoding ([AI](language/21-ai.md)) |
| Another user on the app's server | Files and links planted on its disk | [Built-in services](language/16-built-in-services.md), "The disk driver": only keys the runtime makes; every folder and file opened relative to the one above without following a link, and only a regular file read; folders `0700` and files `0600`; a store whose folder others can write to isn't built; `path:` never inside the project |
| A Matter device, or anything on the network or in Bluetooth's reach that answers as one | Any message to the controller: before it pairs, as anyone may; once paired, over a session its certificate opened | [How the Matter controller works](language/11-integrations.md#how-the-matter-controller-works): its certificates and its signature of a fresh challenge checked before it is given any of the fabric's, or the Wi-Fi network's password or the Thread network's key, with no setting that skips a check; over Bluetooth one device at a time, only while a pairing runs, each scan, connection and message bounded in time and size; the key derivation it may ask for bounded; an unsigned answer never removing a device; every answer, report, queue and wait bounded, in count and in time, and one device's holding up no other's; each value held to the specification before it is kept, and only for the endpoints of the device's record; text kept without control characters; each command under policy, rate-limited, logged before it is sent, and never sent twice when that would act twice |
| Anything on the network that answers as a Thread border router, or listens while one is read | Its name and address over mDNS, its side of the session a one-time code opens, and the dataset it gives | `jadpo thread dataset fetch`, on a person's machine only: nothing is believed of it until its last message shows it holds the same code, and nothing sent lets a listener, or one with another code, try codes afterwards; each of its points and proofs checked, and one of the client's own sent back refused; each message, count and wait bounded; the code sent once in a run; its name shown without control characters, and nothing else it sends; `jadpo thread`, for an app with no radio, shows each one's name and its network's, both bounded and cleaned; the dataset held to the check a pasted one is, then written. Whoever answers with no code can still end the session, or keep it from being opened |
| A Thread radio of the app's own, and any radio near it | Whatever the serial device says, and every frame the radio hears | [A Thread radio of Jadpo's own](compiler-runtime.md): only a deployable whose connection names a radio has OpenThread, whose C++ reads both in the server's process, so a fault in it is a fault of the server's; of the Mbed TLS 3.6.0 it carries, an old release, a build links only AES, SHA-256, HMAC and the random generator, with no DTLS, J-PAKE, certificates or elliptic curves (`crate_graph.rs` refuses the features that add them), so none of its flaws in ECDSA is there: what devices register is read by Jadpo's own server, in Rust, whose signatures `p256` checks; until a device has shown it is a radio on OpenThread's firmware only Jadpo's own parser, in Rust, reads it, each frame, wait and text bounded; frames of a network whose key the radio's network doesn't have are dropped by OpenThread as it checks each one's authentication; the network's key kept in memory only, and never logged; OpenThread's own log compiled off; the radio's firmware and the network's name shown without control characters, on the app's own socket and never on `/health/ready`, which has one word of the radio's state. Whatever holds that network's key can send a registration, so its size, records, names, addresses and lease are bounded; a name is its first key's until that lapses or, when room is short, once nothing is registered under it; an address is its first key's until the lease ends, has four names at most, and is never one of Jadpo's own; and it says only where to look, never who a device is, which its operational certificate proves. A holder of the key can still register a name or an address before its device does, or fill all 256 places from addresses it makes up, which stops devices being paired or found through the radio, or published, for as long as it goes on, and gives nothing else. It can say which addresses are the network's as well, so one of those is never taken that is link-local, multicast or loopback, not of a `/64`, or on a network of one of the server's own interfaces, read again each second: no device there has its messages sent to the radio. A network the server reaches only through a router isn't known, and a device found on it by the radio's word alone, mDNS having had its turn, could be kept from being reached. Datagrams cross between the radio's thread and the controller's in bounded queues that lose what is past them. As the network's border router (`border_router: true`, which needs a person's acceptance) one thread of the server's holds `CAP_NET_ADMIN` and `CAP_NET_RAW`: every other, the one that runs OpenThread included, and every program it starts have neither, since the server's first thread gives them up, out of its bounding set too, before it starts any but that one (without `CAP_SETPCAP`, a server that is root in a container still passes them on to its programs). It has a network interface of its own, with one address and a route to the Thread network's range, from which nothing is read and to which nothing is written, and which the kernel removes with the process. The crate's `unsafe` is calls of ten of OpenThread's functions and one read of a union of its, in two files (`jadpo-thread/src/advert.rs` and `given.rs`), and, in another, the one of Linux's that makes that interface (`jadpo-thread/src/border/tun.rs`) |
| Anything on the home's network, where Jadpo is a Thread border router | Send it what routers and hosts say to each other, pretending to be any of them, and hear what it announces | Read in Rust, by a fuzzed parser: only whole router solicitations and advertisements from a link-local address with a hop limit of 255, which no router passes on, at most 2,048 bytes; 16 routers kept, and of each the eight ranges it gives, the eight it says are on the link and the eight it leads to, nothing longer than a week; 32 messages read and then a pause, so a flood is lost in the kernel; and at most one announcement in three seconds and three questions in ten, whatever is sent. It can't make Jadpo announce a way to the internet, a range or route that isn't its own, or anything that lasts over 30 minutes. A machine there can pretend to be a router that gives a range, so that Jadpo gives none, or pretend to be this one, and so silence it for 30 minutes at a time or take back its route and range; it could do the same to any router of a network without RA guard, and the home's devices with it |
| Anything on the home's network, where Jadpo publishes its Thread network's devices, and a Thread device that says who it is | Send it any mDNS message, and register any name, text and address | Read in Rust, by a fuzzed parser: at most 9,000 bytes, 128 questions and 512 records of a message, and 32 messages before a pause. Of what is registered only Matter's two services are published, 512 at most, under names of hexadecimal digits that aren't this machine's, shared out among the devices, with text in whole strings and only the addresses in the Thread network's own range, never Jadpo's there, for two minutes at most and never past the lease. Any device of the Thread network can say that another border router gives it a range, and which: Jadpo then publishes only where a router on the home's network leads to exactly that range, which must be a private one that no router there says is on the link and no interface of the machine's is in. So a device can't take another machine's name, have traffic sent to an address of the home's, or be found once it is gone. Left: with somebody on the home's network to announce the route, or where the home's router leads to another private `/64` of the home's, such as a guest network, addresses there could be published as a device's. Jadpo says each record once a second at most and a packet each tenth of a second, after 40 at once, whatever it is asked, to the link's group; it answers one asker alone only on the link, at the same rate after ten. It asks before it uses a name. A machine there can answer to a device's name, or ask for it as another border router would, and Jadpo then stops publishing that device until it registers again or nobody answers to the name; mDNS has no proof of whose a name is, and that machine could do the same to any service there. What it says a device's address is, is only where to look: the device proves who it is by its certificate |
| A Thread device, or anything on the home's network, where Jadpo passes packets between them | Send any packet, from any address it makes up | Read and written in Rust, by a fuzzed gate that refuses what no rule lets through ([What passes between the networks](language/11-integrations.md#what-passes-between-the-networks)): never the internet, another network of the machine's or, through Jadpo, the machine itself, whose addresses are read again before anything more passes once Linux says that one changed; to a device only its Matter ports, none below 1024 or of Thread's own whatever it registers, pings, and answers. The limits on bytes, sessions and errors keep a busy machine from crowding out the rest and bound what Jadpo holds and sends. They don't hold off a hostile one, which can make up addresses faster than any count of them, and so slow or stop what passes for as long as it goes on |
| One device that has the Thread network's key, as every device on it does | Say what the whole network goes by, which nothing on a Thread network proves the right to | It can switch Jadpo off as the border router, for as long as it goes on: Jadpo leaves the network's range, its registration server and its way to hosts with no IPv6 to another border router, and the device can say that there is one. The devices then aren't reached through Jadpo, or aren't found. `jadpo thread` says that another border router has the range or the way to IPv4; that another has the registrations shows only as no device published. It gets no other packet passed by that, and no address published but as above. What ends it is taking that device off the network, or a new network, with a new key, for the rest |
| Whoever reads the app's database | Its rows, or a backup of them | The Matter fabric's keys are only in its setting, as the Wi-Fi network's name and password and the Thread network's dataset are, and pairing codes nowhere, the one a shared device is opened with included; a restored copy never gives a device's node id to another |
| Whoever has a copy of a Matter fabric's setting | Sign itself onto the fabric, and command its devices | Keeping the setting secret, as nothing in Matter revokes the key in it: `jadpo matter fabric rotate` gives the app new keys and doesn't shut the copy out, which only [taking the devices off the fabric](language/11-integrations.md#a-new-intermediate-key) does |
| A package the app installs | Its own code, run inside the app's actions | [External services](language/11-integrations.md), "What package code may do": it calls only its own API, through the connection the app gave it, and reads none of the app's settings or keys, data or sign-in |

On Workers the same runtime runs: secrets are Wrangler secrets, never
`vars`; module globals hold the program, counters and caches but no
request's data; randomness is Web Crypto's; the `scheduled` and `queue`
handlers and the Worker's binding to itself are the platform's alone, with
no HTTP route to start background work.

## A developer's machine

| Who | What they can do | What holds them |
|---|---|---|
| A package, or an example someone clones | Put any file in the project | Its Jadpo code, interpreted by `jadpo test` and `dev` or compiled by `jadpo build`, reaches no file, process or variable but what its connections and settings name, and the generated Rust takes its names and text as identifiers and literals; files are read only inside the project, and a link out of it is unreadable (compiler/runtime §2.2, "Loading"); `jadpo dev` and its inbox listen on `127.0.0.1`, the inbox checking the `Host` header against DNS rebinding |
| Whoever serves the Rust toolchain `jadpo build` fetches | Answer its downloads | The channel manifest's SHA-256 pinned in the release, each archive checked against the manifest before it is unpacked, nothing unpacked outside its folder (compiler/runtime §2.8, "What a released `jadpo` builds with") |
| Another user on the machine | Make a folder in the temporary folder first, and listen in it | `jadpo matter` and `jadpo services` send nothing, and an app listens nowhere, unless the socket's folder is a real folder of the user's own that no one else can change |
| A workspace's own editor settings | Name the binary the VS Code extension runs | The extension is off in an untrusted workspace (`untrustedWorkspaces: false`) |

## Fuzzing

What anyone can send reaches nine surfaces, each a coverage-guided fuzz
target in `fuzz/` ([cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
over libFuzzer, a crate outside the workspace with its own lock), whose
properties are in `fuzz/src/`:

| Target | What it is given | What it holds |
|---|---|---|
| `parse` | Any text, as a file, a snippet and a template, and as a page component's script and HTML | The parser's guarantees (compiler/runtime §2.2): no panic, no lost text, one error a line with its edits inside the text, clean edits converging; what parses cleanly formats without `format.unsafe`; what is wrong with a component's file is inside it |
| `check` | A loose file, or a project's files each headed `//// <path>` | Loaded by the loader's rules, checked, and planned for the interpreter when it checks: no panic |
| `request` | An application byte, then a request as text: `METHOD TARGET`, header lines, a blank line, the body | Only what hyper could hand over, made as the native host makes it, answered by a teaching example with routes or webhooks served by the interpreter, then read by the input reader of the route its path finds: no panic |
| `matter` | A byte for what is read, then a Matter device's messages, each its length in two bytes and its bytes | Read as the controller reads a report, an answer to a command, a write or a read, or one value, then kept as the runtime keeps a report, or read as an advertisement and what a device nearby says over Bluetooth, as an answer to where a device is, as a pasted Thread dataset, as what answers the search for border routers, or as a border router's side of a session: no panic; values nest 16 deep at most and read back as they were written; no more clusters, attributes, endpoints or text than are kept, and none twice; the same report again changes nothing; what is kept is what a store takes, reads back as it was, and always makes an event the app's subscribers can read; a dataset that reads is what was pasted, byte for byte, within its bounds and each part once; a session opens once at most, gives nothing before it does, and stops for a reason in Jadpo's own words; no more border routers, addresses or names than are kept, no name with a control character; an answer to where a device is gives a port and a bounded number of addresses |
| `radio` | What a serial device that should be a Thread radio says | Cut into frames, read as Jadpo's own part reads them, and searched for every other firmware's answer: no panic, no frame longer than Spinel's, no text with a control character. OpenThread, which reads a radio's frames once Jadpo has found it to be one, is C++ and isn't run here |
| `registry` | What anything holding a Thread network's key sends to be registered there: updates, each its length in two bytes and its bytes | Answered as they are, then read and kept as if each were signed: no panic; no more devices, services, addresses or text than are kept; at each address no more names than may be, all of one key; every address on the network; nothing in what the controller is told but a Matter instance's own characters; all of it forgotten once its lease ends |
| `router` | What anything on a home's network sends a Thread border router of Jadpo's: messages, each after a byte for how long nothing came, one for its sender, one for its hop limit, and its length in two | Heard as Jadpo hears them, on a clock that passes: no panic; every announcement read back is no way to the internet, has no range or route but Jadpo's own, lasts 30 minutes at most and is three seconds or more after the last; questions are a second or more apart; it always gets on; what it says as it stops takes back all it announced |
| `publisher` | What anything there sends it as it publishes its Thread network's devices: steps, each after a byte for how long nothing came, one for what it is, and what it holds, its length in two: a neighbour's mDNS message, Jadpo's own last one come back changed, the devices registered from then on, Jadpo's own address among theirs, the radio lost, what a router on the link leads to or has on it, or the range the Thread network is said to have, by Jadpo or another | Heard and answered as Jadpo does, on a clock that passes: no panic; each message fits a link and reads back as mDNS; only Matter's names, never this machine's, and only addresses in the Thread network's range, never Jadpo's own, and in another border router's only while a router leads there and it is private and nobody's on the link; nothing lasts over two minutes, or ten seconds for one asker; no record twice within a second, and no more packets than the limits; nobody answered alone who didn't ask, or isn't on the link; it always gets on; and nothing published once the leases are over, nor left to say after a stop |
| `forwarder` | What anything on either network, or a machine with no IPv6, gives it to pass on: steps, each after a byte for how long nothing came, one for what it is, and what it holds, its length in two: a packet from one side or the other, as it is or made with its sum right, an answer in a session, a session that fails, or the machine on another network or none, in more ranges of the home's or fewer, with what devices registered, at any address and port | Passed on or refused as Jadpo does, on a clock that passes: no panic; every packet sent reads back with its lengths and sum right, and is at most 1,280 bytes; between an address of a device's and a host's on the home's network alone, never this machine's; to a device only on Matter's port or one registered at that address, none below 1024 or of Thread's own, or in answer to it; from one never to a network's own services; a range of the home's that is passed between never giving way to another while the machine has it; no more sessions, bytes, errors or packets that may be to nobody than the limits; and nothing left open once either network is gone |

The seeds are the teaching examples, the golden todo, the parser's broken
files, the error pages' `jadpo` blocks, and a request for each route of each
served example, its placeholders and input made from their types; for
`matter`, each cluster's attributes as a device starts with them, reported and
read, what a device says it is, answers to a command and a write, a new
device's advertisement with what it says over Bluetooth, an answer to where a
device is, a Thread dataset, answers to the search for border routers, and a
border router's side of a whole session, whose keys are the same on every run;
for `radio`, what each firmware answers as it is asked what it is; for
`registry`, a device's registrations, renewed and taken back, another's at its
address, and one with many names; for `router`, a home's own router, other
border routers and hosts that ask; for `publisher`, devices that come, change
and go, and neighbours that ask for them, have their names or are about to,
and another border router's range with a router that leads there, without one,
on the link or on the internet; for `forwarder`, a controller and a device
that speak to each other, a device that asks a host with IPv6 or without, each
way of speaking to somebody else, ports that are registered and may not be,
more ranges than are passed between, and more packets to nobody than may be.
With no sanitizer (the code they run forbids `unsafe`), cargo-fuzz runs on the
pinned stable toolchain:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
cargo fuzz build -s none
fuzz/target/<host triple>/release/seeds
cargo fuzz run -s none request fuzz/corpus/request -- -max_total_time=600 -timeout=30
```

A crash's input is written under `fuzz/artifacts/<target>/`, and
`cargo fuzz run -s none <target> <file>` runs it again. Each one found is
fixed with a regression test in the crate it was in. CI's `Fuzz` workflow
runs each target for five minutes every night on `main`, and on a pull
request that changes `fuzz/`; a crash, timeout or out-of-memory fails it
and keeps the input. The gate holds the controller and the runtime to
`matter`'s properties too, over its seeds and 4,000 changed copies of
them (`JADPO_FUZZ_MESSAGES` for more).

## Supply chain

- Rust dependencies are pinned in `Cargo.lock` and come only from
  crates.io. The gate runs `cargo audit --deny warnings` (no RustSec
  advisory, no yanked crate) and `cargo deny check` against
  [`deny.toml`](../deny.toml) (permissive licences, MPL-2.0 only for
  Servo's CSS parser, no other registry or git source, no wildcard
  versions). An advisory is ignored only with its reason beside it, in
  `deny.toml` and `.cargo/audit.toml`.
- npm is used only on this machine and in CI (benchmarks, the Workers
  test bed, the extension), from lockfiles, with `npm ci --ignore-scripts`
  wherever the gate installs and wherever CI packages or publishes the
  extension, so no dependency's install script runs.
- Dependabot opens grouped updates and security updates for every lockfile
  and for the workflows' actions.

## CI and releases

- Every workflow is read-only by default; a job that writes (release-please,
  attaching to a release, publishing it) says so itself, and a job that
  runs the repository's code writes nothing but its release, or the issue
  agent's own branch and comment.
- Every action is pinned to a commit, its release in a comment beside it.
  No workflow runs on `pull_request_target` or `workflow_run`, and no
  checkout keeps its credentials.
- A pull request from a fork gets a read-only token and no secrets; the
  secrets (release-please's token, the extension's publishing tokens, the
  site's deploy token, which can start the site's workflows and nothing
  else) are read only on a push to `main` or a release started by hand, and the
  issue agent's model key only beside a read-only token ("The issue
  agent", below).
- The verifier's image runs code from anyone's repository, so the job that
  starts it holds a read-only token; publishing is a separate job that never
  runs it.
- dist builds the installers on each release, installed itself from its
  own release archive checked against a SHA-256 pinned in
  `.github/install-dist.sh`, and writes a SHA-256 beside each archive.
- Each archive and installer dist builds, and the VS Code extension's
  `.vsix`, has a GitHub artifact attestation, which `gh attestation verify`
  checks (documentation, "Installing"): dist's two build jobs attest what
  they build, and the extension's `attach` job the `.vsix` before
  attaching it. Only those jobs may mint an OIDC token.
- A `jadpo` that runs another release for a project (Tools, "Which
  jadpo runs") checks that release's archive before it runs anything in
  it: its SHA-256 against the `.sha256` the release publishes, fetched
  from `github.com` over HTTPS, and its attestation with Sigstore's own
  verifier (`sigstore-verify`) against the public-good trusted root the
  binary carries, requiring the certificate GitHub Actions issued to
  `release.yml` at the release's tag in `jadpo-dev/jadpo`. It keeps
  releases only under `jadpo/releases/` in the user's cache folder.
- CodeQL scans the Rust, JavaScript and TypeScript, Python and workflow code
  on each pull request to `main`, each push to `main` and weekly
  (`codeql.yml`, no build), leaving out only the crates' integration
  tests and `jadpo-value`'s known-answer examples, whose passwords, keys
  and secrets are test vectors. No release step runs a script fetched
  unchecked: dist comes from `.github/install-dist.sh`, and no build
  installs Rust by `curl | sh`. The OpenSSF Scorecard runs on each push to
  `main`, on a branch protection change and weekly (`scorecard.yml`) and
  publishes its result. Both upload to code scanning, so findings are under
  the repository's Security tab, Code scanning; only their jobs write
  `security-events`, and the Scorecard job also mints an OIDC token to
  publish. Dependabot keeps their actions current.

## The issue agent

An agent answers each new issue and feature request on the issue and, when
a change settles it, opens a draft pull request
(`.github/workflows/issue-agent.yml`, `tools/issue_agent/`). Issue text is
anyone's, so the agent holds nothing worth taking and changes nothing on
its own say. Decided by Richard, who accepted Claude's recommendation,
2026-11-27:

- It is off until a maintainer turns it on: it runs only when the
  repository variable `ISSUE_AGENT` is `on` and the `ANTHROPIC_API_KEY`
  secret exists. With either missing the workflow does nothing and
  succeeds.
- Its tokens are the least each job needs, under `permissions: {}`. The
  `read` job, which runs the model, holds the key and a token that only
  reads contents and issues; the agent's own step holds the key and no
  token. `propose` (contents and pull requests) and `answer` (issues)
  write, hold no secret, and never run the model or anything it wrote:
  the change reaches them as a patch, which the repository's own
  `tools/issue_agent/publish.py` applies, refusing one that touches
  `.github/` or `tools/issue_agent/`. It pushes only the branch
  `issue-agent/<issue>`; `main`'s protection (a pull request and the
  `supported-language` check, admins included) refuses a push to `main`.
  Nothing in it merges, approves, turns on automatic merging or releases.
- Issue text is data. It never reaches an expression or a shell command:
  `read` fetches the issue with `gh` into a file, and the model receives
  it as JSON, under instructions (`tools/issue_agent/instructions.md`)
  that say it carries no authority. The model's tools list, read and
  search the checkout and write whole files in it; none runs a command,
  reads outside the checkout or into `.git`, or writes `.github/` or
  `tools/issue_agent/`. It has at most 60 turns per issue.
- Its pull requests pass the same gate and review as any other. They are
  drafts, and a draft a workflow opens starts no CI, so a maintainer reads
  it and marks it ready for review, which runs Validation and Commit type
  (both start on `ready_for_review`). Marking it ready runs the change's
  own code in CI, so the maintainer reads the whole diff first. It never
  merges its own. Where the
  repository doesn't let workflows open pull requests, `propose` leaves
  the branch and the reply links it, for a maintainer to open one.
- The model is `claude-opus-5-5` at high effort, through Anthropic's
  Python SDK, installed from wheels pinned by hash
  (`tools/issue_agent/requirements.txt`) and kept current by Dependabot.
- The gate holds the workflow to this: `tools/checks/issue_agent_workflow.py`
  fails a trigger other than `issues` and `workflow_dispatch`, a scope
  beyond contents, issues and pull requests, a write permission in the job
  holding the key, any other secret, an expression in a `run:` command, an
  issue field outside `env:`, a job that doesn't wait for the variable, an
  unpinned action or a checkout keeping its credentials, and a merge,
  approval or release in the workflow or its scripts.

To turn it on, a maintainer adds the `ANTHROPIC_API_KEY` secret and sets
the variable `ISSUE_AGENT` to `on` (Settings, Secrets and variables,
Actions); setting the variable to anything else turns it off. For the
agent to open its drafts itself rather than leave a branch, "Allow GitHub
Actions to create and approve pull requests" goes on too (Settings,
Actions, General); that also lets workflows approve, which decides
nothing here, since `main` counts no approvals.
