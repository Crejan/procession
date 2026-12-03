---
id: python-binding-of-p-ermit
title: A Python binding of p-ermit for the adapters of place
date: 2026-12-03
status: accepted
---
# A Python binding of p-ermit for the adapters of place

## Context

The operator decided on 2026-12-03 that procession offers a Python binding
of `p-ermit` (PyO3, the stable ABI `abi3`), not a port of it in Python:
procession is built for Linux and macOS anyway, one implementation cannot
drift, and the binding can offer the functions of the adapter contract of
place, not only checks. Its first user is the `dcv` adapter, which moves to
fundament beside the role `dcv_server`, so that both halves of the seat
protocol live in one repository. This ADR answers four points the operator
asked: which crate holds the binding, what it offers, which Python versions
and platforms, and how it ships and how fundament installs it. Nothing is
built before the operator decides.

What stands, read on `agent/main` on 2026-12-03:

- `p-ermit` checks what may be trusted: a settings file and a secret file by
  owner and mode on the open file, text from elsewhere (`check`, `escape`,
  `escape_bytes`, `escape_clipped`, `unescape`), JSON that refuses a
  repeated key at every depth (feature `json`), TOML settings (feature
  `toml`), a socket's peer and a socket given to a group
  ([`crates/p-ermit/README.md`](../../crates/p-ermit/README.md)). It is libc
  only by default and written so that it could be published
  ([`crates/p-ermit/Cargo.toml`](../../crates/p-ermit/Cargo.toml)). It has
  no `SPEC.md`.
- The adapter contract is section 7 of
  [`crates/p-lace/SPEC.md`](../../crates/p-lace/SPEC.md#7-the-adapter-contract):
  an adapter is an executable the core runs once per question, with the verb
  as its last argument, one JSON object on standard input and one on
  standard output, every object with `schema_version`, every input with
  `config`; the verbs `describe`, `status`, `act` and `event`; exit code 0
  done, 1 refused (stdout `{"message": ...}`), 2 the target cannot be
  reached now, anything else failed; stdout at most 1 MiB. The core checks
  `requires` and validates `params` against the action's JSON Schema before
  it calls `act`; "the adapter checks again what it relies on". It is not
  built (phase 3); building it with a dummy adapter is the next step of the
  seats line, before this binding.
- The section does not say what the core does with a string in an adapter's
  answer that breaks the text rule of `p_ermit::text`. The core shows other
  outside text escaped (sections 6.1 and 9).
- The release (`.github/workflows/release.yml`,
  [`ci/package/README.md`](../../ci/package/README.md)): a pushed tag
  `release-*` builds and tests the workspace in a Debian 13 container on an
  x86_64 runner and publishes one archive with a `SHA256SUMS` of exactly its
  line, with a GitHub attestation. The operator builds the macOS arm64
  archive on their Mac (`ci/package/build-mac.sh`) and publishes it
  unsigned. The operator decided the platforms on 2026-11-27: x86_64 Linux
  and macOS arm64, not Linux aarch64. The repository is public, so a release
  asset is fetched by its address with no credential.
- fundament (read at `origin/agent/main` 0827baee): a role installs from a
  procession archive through `release_archive`, which takes exactly one of
  `path` (on the controller) or `url` (fetched on the host) and the
  `sha256`, and unpacks the archive under `/usr/local/lib/releases`.
  Python programs run in environments of the role `host_kit`: an
  interpreter uv manages, pinned to an exact patch (today 3.14.9), and a
  service environment built from a `pyproject.toml` and a `uv.lock` plus
  wheels from a **directory on the controller**, installed with
  `uv pip install --no-deps --no-index`; nothing resolves at run time
  (fundament `doc/linux.md`, section host_kit; the role `booking` is such a
  service environment). The environments declare `requires-python >=3.12`.
  `host_kit` takes hosts on glibc, x86_64 or aarch64.
- Where the adapter runs: the core runs it (SPEC section 7.2), so on place's
  server, as place's account; section 10.1 gives that account the seat
  protocol's way to the hosts (SSH as the manager's account).

```mermaid
flowchart LR
  tag["tag release-* (operator)"] --> wf["release workflow<br/>Debian 13, x86_64"]
  wf --> tar["archive .tar.gz"]
  wf --> whl["wheel .whl"]
  mac["build-mac.sh (operator's Mac)"] --> mtar["Mac archive"]
  mac --> mwhl["Mac wheel"]
  whl --> ctl["fundament controller<br/>url + sha256"]
  ctl --> env["host_kit service environment<br/>on place's server"]
  tar --> ra["release_archive<br/>on place's server"]
  ra --> place["place (core)"]
  place -- "stdin JSON, verb" --> ad["dcv adapter (Python)<br/>imports p_ermit"]
  env --> ad
  ad -- "stdout JSON, exit code" --> place
```

## Decision

Proposed; each point names its options and the recommendation. The
questions in their two-minute form follow below.

### Which crate holds the binding

The contract has two sides: the core, which runs an adapter and reads its
answer, and the adapter, which reads a call and writes an answer. The
binding offers the adapter's side to Python. Whether that side exists once
in Rust, shared with the core, decides whether the binding can drift from
place.

| Option | What it costs | What it protects |
|---|---|---|
| **A. Two new crates** (recommended): `crates/p-lace-adapter`, pure Rust, the contract's wire format (the four verbs' input and output, `schema_version`, the exit codes, `describe` read and checked, `params` validated against an action's schema, the answer written by the text rule), used by place's core, by the dummy adapter and by the binding; and `crates/p-ermit-py`, the PyO3 glue only, a `cdylib` over `p-ermit` and `p-lace-adapter` | Two crates; the next step of the seats line builds the contract in `p-lace-adapter` from the start instead of inside `p-lace` | One implementation of the contract for the core, the dummy adapter and every Python adapter: the schema validator, the limits and the text rule are the same code on both sides. `p-ermit` stays libc only and publishable. The wheel holds no server code (no SQLite, no tokio) |
| B. One new crate `crates/p-ermit-py` that holds the PyO3 glue and the adapter's side of the contract itself | One crate | `p-ermit` stays clean, but the contract exists twice in Rust (the core's in `p-lace`, the adapter's here): the drift the operator's decision avoids moves from Python into Rust |
| C. A feature `python` in `p-ermit`, with the contract in `p-ermit` too | No new crate | Nothing more than B, and `p-ermit` gets PyO3 and a contract of place that is not its topic |
| D. The binding as a feature of `p-lace` | No new crate | The contract once, but the wheel would carry the server crate's dependency set |

Recommendation: **A**. The core and every adapter then share one reading of
section 7; what is left to a Python adapter is its own work (the seat
protocol), not the contract.

### What the binding offers

One Python package, import name `p_ermit`, in four modules. Every function
is a thin wrapper of a Rust function that exists for Rust callers too;
errors are Python exceptions that carry the Rust error's text (which names a
path or a key, never a value).

| Module | Functions | From |
|---|---|---|
| `p_ermit.text` | `check(s)`, `escape(s)`, `escape_bytes(b)`, `escape_clipped(s, limit)`, `unescape(s)` | `p_ermit::text` |
| `p_ermit.json` | `loads(s or bytes)` (refuses a repeated key at every depth; the error names the path), `check(s or bytes)` | `p_ermit::json` |
| `p_ermit.settings` | `read_checked(path, limit)` (bytes), `read_json(path, limit)` (checked, then `p_ermit.json`), `read_secret(path)`, `read_secret_optional(path)` | `p_ermit::settings`, `p_ermit::json` |
| `p_ermit.adapter` | `read_call(argv, stdin)` (the verb from the last argument, the object from stdin, at most the contract's limit, no repeated key, `schema_version` checked, returned as an object with `verb`, `config`, `resource`, `reservations`, `action`, `params`, `caller`, `event`); `check_params(describe, action, params)` (the action's schema, the same validator as the core); `answer(obj)` (exit 0), `refuse(message)` (exit 1), `unreachable(message)` (exit 2), each writes one JSON object to stdout by the text rule and ends the process with its code | `p-lace-adapter` (option A) |

The text rule of an answer, proposed: `answer`, `refuse` and `unreachable`
check every key and every string of what they write with
`p_ermit::text::check`; a string that breaks it raises an exception that
names its JSON path and nothing is written. An adapter that passes on text
it did not write (a host's message, a session name) passes it through
`escape` first. A `secret-url` result is written like any other; the core
keeps it from logs and MCP (section 7.2).

Not offered, until an adapter needs it: TOML settings (settings files are
JSON, an earlier decision of the operator), a socket's peer and a socket
given to a group (an adapter talks over stdin and stdout), the test support
(`probe`, `pty`).

JSON numbers: `p_ermit::json` reads into `serde_json`'s values, so an
integer beyond 64 bits or a float that needs more than a double is not kept
as Python's `json` would keep it. The contract carries no such number; the
binding refuses one rather than round it (proposed).

### Python versions and platforms

| Option | Runs on | What it leaves out |
|---|---|---|
| **abi3, 3.12 and later** (recommended) | fundament's pinned interpreter (3.14.9 today, `requires-python >=3.12`), Debian 13's system Python (3.13), Ubuntu 24.04's (3.12), a Python 3.12 or later on a Mac | The system Python of Debian 12 (3.11), Ubuntu 22.04 (3.10), RHEL 9 and the Mac's command line tools (3.9); free-threaded builds (abi3 does not cover them) |
| abi3, 3.9 and later | Also those older system interpreters | Nothing the first user needs; PyO3 functions of later stable ABIs are not available |
| No abi3, one wheel per Python version | Exactly the versions built | Contradicts the operator's `abi3`; one wheel per version and platform |

Platforms follow the release (operator, 2026-11-27): **x86_64 Linux on
glibc**, built in the release container, so it needs a glibc at least as
new as Debian 13's, the same bound as the archive's programs; and **macOS
arm64**, built by `build-mac.sh` on the operator's Mac with the archive's
deployment target, unsigned like the Mac archive. Not Linux aarch64, not
musl, not Windows. Place's server and so the first user is Linux; the Mac
wheel has no user yet, and the operator's reason ("built for Linux and
macOS anyway") is why it is in the recommendation.

### How it ships and how fundament installs it

The wheel is built with `maturin` (a build tool pinned by version and
digest, like uv in fundament) from the tag's commit, after the workspace
tests, from the same fetched crates and offline. Its version carries the
commit, so that two builds never share a file name.

| Option | What it costs | What it protects |
|---|---|---|
| **A. The wheel as its own asset of the release** (recommended), a second line in the release's `SHA256SUMS`, attested like the archive; fundament fetches it on the controller by `url` and `sha256` into the service environment's wheel directory, and `host_kit` installs it as it installs every wheel | The workflow's check of "exactly one line" in `SHA256SUMS` changes; a site states a second pin (the wheel's address and digest) beside the archive's; fundament needs a fetch to the controller with a digest | `host_kit` stays as built: it takes wheels from a controller directory, names the build by their digests and installs nothing from an index. The wheel is checked by its digest before it reaches a host |
| B. The wheel inside the archive (`python/<wheel>`), unpacked by `release_archive` on the host | One pin per release for a site | `host_kit` would have to take a wheel from a path on the host, which its environment routine does not do today (it lists controller files): a change to fundament's core role |
| C. On PyPI | Publishing, a name, a token in the workflow (a secret the operator makes) | Anyone could install it with pip; nobody needs that now, and `host_kit` installs from no index anyway |

Recommendation: **A**. How fundament fetches to the controller and where
the service environment of the adapters lives is fundament's to design in
its service type for place; this ADR names only what procession hands
over: a wheel at a fixed address of the release with its digest in
`SHA256SUMS`. The dcv adapter then runs as
`<prefix>/envs/<name>/current/venv/bin/python -I -m <module>` (fundament's
rule for a program others start), which is the `command` fundament writes
into place's configuration.

### Questions to the operator

**Q1. Where does the adapter's side of the contract live?**
Options: (a) a crate of its own, `p-lace-adapter`, shared by place's core,
the dummy adapter and the binding, with the binding's glue in `p-ermit-py`;
(b) the binding crate holds the adapter's side itself; (c) a feature of
`p-ermit`. Recommendation: (a). Consequence: (a) means the next step of the
seats line (the contract and the dummy adapter) builds the contract in the
new crate from the start, one implementation for both sides; (b) gives two
implementations in Rust that can drift; (c) puts PyO3 and place's contract
into `p-ermit`. Blocked: the build of the contract (it is the next step and
should know the answer before it starts) and the build of the binding.

**Q2. Which Python versions and platforms?**
Options: (a) abi3 from 3.12, x86_64 Linux and macOS arm64; (b) the same
from 3.9; (c) (a) for Linux only, the Mac wheel when a Mac user exists.
Recommendation: (a). Consequence: (a) covers fundament's pinned interpreter
and current system Pythons, not Debian 12, Ubuntu 22.04, RHEL 9 or the
Mac's command line tools; (b) also those; (c) saves the Mac build of the
wheel now. Blocked: the build of the binding.

**Q3. How does the wheel ship?**
Options: (a) its own release asset with its line in `SHA256SUMS`, fetched
by fundament on the controller by url and sha256; (b) inside the archive,
installed from the host; (c) PyPI. Recommendation: (a). Consequence: (a)
changes the release workflow's one-line check and gives a site a second
pin; `host_kit` stays as built; (b) needs a change to fundament's
`host_kit`; (c) needs a token and a public package. Blocked: the build of
the binding and fundament's service type for place.

**Q4. What does the answer writer do with a string that breaks the text
rule?**
Options: (a) it raises and writes nothing; the adapter escapes outside text
itself; (b) it escapes every string on its own; (c) no check in the writer;
the core escapes what it shows. Recommendation: (a). Consequence: (a) a
programming error shows at the adapter as an exception, and the core's own
escaping stays as a second line; (b) hides such an error and changes a
value the adapter meant (a link, a login); (c) lets an adapter's answer
carry control characters as far as the core. Section 7 of the SPEC should
then say the same of the core's side. Blocked: the build of the binding
and the text of section 7.

### Decided by the operator

On 2026-12-03, in their words: "Q1 a, Q2 a, Q3 a, Q4 a." The options and
what each costs stand above.

- Q1 (a): the adapter's side of the contract is a crate of its own,
  `p-lace-adapter`, shared by place's core, the dummy adapter and the
  binding; the binding's glue is `p-ermit-py`.
- Q2 (a): abi3 from Python 3.12, x86_64 Linux and macOS arm64.
- Q3 (a): the wheel is an asset of the release of its own, with its line in
  `SHA256SUMS`.
- Q4 (a): the answer writer raises and writes nothing for a string that
  breaks the text rule; the adapter escapes outside text itself, and the
  core's own escaping stays as a second line.

## Consequences

- With Q1 (a), section 7 of `crates/p-lace/SPEC.md` names the crate that
  holds the contract, and `crates/p-ermit-py` gets a `SPEC.md` of its own:
  what the Python package offers and what it does not.
- The workspace gets PyO3 and, through the contract, `jsonschema`; neither
  is in the guest's cargo registry today (looked for on 2026-12-03), so the
  operator fetches them before a build, as for every new crate.
- The release workflow and `build-mac.sh` build the wheel after the tests;
  the release container gets `maturin` and, if `maturin` needs one for an
  abi3 build, a Python interpreter.
- A fault in the binding's native code ends the adapter process only; the
  crash isolation of section 7.1 holds.

### Security

- **What is protected:** the seat protocol's way to the hosts (the
  manager's account, its key or ticket, the two sudo helpers), which the
  adapter holds on place's server; and the caller's view, which shows what
  the adapter answers.
- **From whom, by which path:** a person or an agent who can run an action
  sends `params` through the UI, the API or MCP; the core checks `requires`
  and the schema; the adapter builds the helper's command line from them.
  The trust boundary is crossed twice: from the caller into the core, and
  from the core into the adapter, which runs as place's account with the
  protocol's credentials.
- **What the binding closes:** the adapter's second check uses the core's
  own validator (Q1 (a)), so a schema the core accepts and the adapter reads
  differently is not possible; a repeated key cannot make the core and the
  adapter see two different values of one parameter; what goes back to a
  page passes the text rule (Q4).
- **What stays open:** the binding is native code in the adapter's process,
  built from the release's crates: its supply chain is the release's
  (attested on Linux, the operator's own build on the Mac). The command
  line the adapter builds from checked parameters is the adapter's code in
  fundament, not the binding's. A Python adapter can still bypass the
  binding (read stdin with `json` itself); nothing in the core can tell.

### Not verified

- That PyO3 builds an abi3 extension in the release container without a
  Python interpreter, and with `maturin` offline from fetched crates; how
  the workspace's `cargo test` treats a `cdylib` with PyO3's
  `extension-module` setting. Nothing of PyO3 or `maturin` was run here.
- That a wheel with only the linker's ad-hoc signature loads on the
  operator's Mac from a downloaded file.
- That the glibc bound of a wheel built on Debian 13 matches the archive's
  programs exactly; that uv takes a wheel tagged for that glibc.
- Which host is place's server at dai and which distribution it runs.
- fundament was read, not asked: how its service type fetches to the
  controller is its decision.
