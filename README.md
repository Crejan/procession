# procession

Tools for diagnosing, operating and administering hosts and workstations.
It began with the processes of a realtime Linux host, and most of it is
still about those. Each tool is its own crate and binary; they share one set
of conventions, and the realtime tools one library.

<!-- generated:crates BEGIN -->
| Crate | Binary | Description | Page |
|---|---|---|---|
| `p-act` | `pact` | The formats the approval system's programs share: call, request, approval, clearance, rating, and their signatures | - |
| `p-age` | `page` | The broker of the approval system: checks that a request may be asked, carries it to the person's machine and back, registers delegations | [`crates/p-age/SPEC.md`](crates/p-age/SPEC.md) |
| `p-ermit` | - | Checks a settings file (regular, owned by root or the running user, not writable by group or others, size-limited) and reads who is on the other end of a Unix socket | [`crates/p-ermit/README.md`](crates/p-ermit/README.md) |
| `p-ermit-py` | - | The Python package p_ermit: the checks of p-ermit and the adapter's side of place's adapter contract | [`crates/p-ermit-py/SPEC.md`](crates/p-ermit-py/SPEC.md) |
| `p-lace` | `place` | Resources and who holds them: the register of things people reserve (core) | [`crates/p-lace/SPEC.md`](crates/p-lace/SPEC.md) |
| `p-lace-adapter` | - | The adapter contract of place: its wire format, read and written by the core and by an adapter alike | [`crates/p-lace-adapter/README.md`](crates/p-lace-adapter/README.md) |
| `p-layer` | `player` | A player for realtime hosts: shows the CPUs, threads, IRQs and kernel parameters of a host, and changes a person's own threads | [`crates/p-layer/SPEC.md`](crates/p-layer/SPEC.md) |
| `p-ledge` | `pledge` | Holds a person's keys on their own machine: an SSH agent with a rule per program, and the person's end of the approval system | [`crates/p-ledge/SPEC.md`](crates/p-ledge/SPEC.md) |
| `p-lumber` | `plumber` | A plumber for zero-copy IPC: lists iceoryx2 services, decodes their samples by pattern, measures rate, jitter and loss | [`crates/p-lumber/SPEC.md`](crates/p-lumber/SPEC.md) |
| `p-orter` | `porter` | A general command service of the approval system: compiled catalogues of rated commands, each run under its own account by one sudo rule; the city mail is the first | [`crates/p-orter/SPEC.md`](crates/p-orter/SPEC.md) |
| `p-reserve` | `preserve`, `preserve-helper` | Backups of a host or a workstation into a restic-format repository: runs them, keeps them fresh, browses and restores them | [`crates/p-reserve/SPEC.md`](crates/p-reserve/SPEC.md) |
| `p-reserve-core` | - | Library behind p-reserve: named outcomes, freshness, the ledger and the engine seam | - |
| `p-reserve-gui` | `preserve-gui` | Desktop app of p-reserve: the tray icon and the window onto the daemon | - |
| `p-robe` | `probe` | Diagnostics of a host as a fixed table of rated verbs, offered to agents as a service that asks before it acts | [`crates/p-robe/SPEC.md`](crates/p-robe/SPEC.md) |
| `p-roc` | - | Reads, and where asked writes, what the Linux kernel exposes about CPUs, threads, IRQs, sockets and devices | [`crates/p-roc/SPEC.md`](crates/p-roc/SPEC.md) |
| `p-rover` | `prover` | Diagnoses realtime behaviour of a Linux host: threads, scheduling, IRQs, NICs, clocks, boot configuration; one command per question | [`crates/p-rover/SPEC.md`](crates/p-rover/SPEC.md) |
| `p-usher` | `p-usher` | Keeps unprivileged SCHED_FIFO/SCHED_RR threads off the housekeeping CPUs of a realtime Linux host | [`crates/p-usher/SPEC.md`](crates/p-usher/SPEC.md) |
<!-- generated:crates END -->

Each name reads twice: an usher who seats threads, a rover who
explores (prover), a player on stage (player), a plumber for the pipes
between processes (plumber), a reserve that keeps (preserve), a ledge to hold
on to and a signature given (pledge), a page who carries messages and pages
people (page), a robe and a probe, a place one holds (place), a porter who
takes what is handed in at the door (porter), and `/proc` (p-roc).

What spans several tools has a document of its own:
[`doc/approvals.md`](doc/approvals.md), how a service learns that a person
agrees to an action their agent asked for. `p-ledge`, `p-age` and `p-robe`
are its three parts, and `p-act` is what they share.

## Conventions

- License MIT OR Apache-2.0; edition 2024; MSRV 1.91. A crate whose
  `Cargo.toml` does not say `publish = false` is published on crates.io, so
  `cargo install <crate>` needs nothing but cargo.
- Linux at runtime; p-lumber also on macOS. Readers take a root (`/proc`,
  `/sys`) so tests run against fixture trees on any OS.
- Configuration: two classes of settings file, by who writes them. A file
  that a roll-out renders and that carries trust decisions (keys, anchors,
  who may connect) is JSON: `pledge`, `probe`, `page`. A file a person
  writes by hand for a tool, with lists that want comments, is TOML in
  `/etc/<crate>.toml`: `p-usher`, `preserve`, `prover`. Every key optional;
  defaults work. The strictness does not differ: a regular file, owned by
  root or the running user, no group or other write bit, an unknown key
  refused, a key given twice refused, a size limit, and error texts that
  carry no value from the file. Secrets are never in a settings file: a path
  to a file of mode 0600, or the key store.
- Strings from outside. No program writes a string that came from outside
  (a file another writer could have touched counts as outside) into JSON or
  text without the rule of `p-ermit` (`p_ermit::text`): by validation where
  it enters, or by the escape form where it is put out. A JSON writer's own
  escaping is not that rule: it covers U+0000 to U+001F and lets other
  control characters and bidirectional marks through. Each program has one
  test that feeds a C1 control character and a bidirectional mark through
  every output it has. A state file of a program's own that fails
  validation when read back is refused whole.
- Repeated keys. A reader of JSON that is signed, checked or decided on
  refuses an object with a repeated key; it never takes the first or the
  last. A derived struct does that by itself; whatever is read through a
  map or a generic value (the arguments of a call, `_meta`, a `settings`
  object, a `members` object, a register) needs the one reader that does.
- Errors. An error names the file, the member and what was wrong with it,
  and never repeats the offending value, except through the escape form
  with a length bound where an operator needs to see it. The stderr of a
  program that was run is never forwarded to anyone but a log, escaped and
  bounded.
- Tests. A test never asserts on the result of an operation on a socket or
  pipe whose other end the test's subject may already have closed (a write,
  a flush, a shutdown, setting a timeout), unless that result is the thing
  under test. A test that cannot run where it is run says SKIPPED and has a
  strict mode in which that is a failure. A test's files and directories
  get their modes explicitly, never from the umask. A test waits for an
  event or moves its own clock, never for the machine:
  [the record](doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md). A
  test's directory is made new (creating it fails if the name exists, so a
  test never starts in what an earlier process left) and is removed when
  the test ends, also when it fails; nothing a test run makes stays behind
  in the temporary directory.
- A `health` or `status` verb meant for a monitor documents its exit codes
  in a table in the program's SPEC and never uses one code for two meanings.
- Machine output: `--format json` with `schema_version`, one record type per
  observed object.
- Every change a tool makes to a thread, an IRQ or a NIC is a `Change` from
  `p-roc`: it carries the value it replaces, so it can be checked before it
  is applied and reverted afterwards.
- Each crate is versioned and released on its own; tags `<crate>-v<version>`.

## Layout

- `Cargo.toml`: the workspace; its `members` are the crates that build.
- `crates/<crate>/`: one directory per crate (the table above), with the
  crate's own pages beside the code: `SPEC.md`, `README.md`, `doc/`, `adr/`.
- `doc/`: what spans several crates; `doc/generated/` is written by
  `docslint generate`.
- `ci/`: the sweep (`ci/sweep/sweep.sh`) and the Linux test run
  ([`ci/linux/README.md`](ci/linux/README.md)).
- `mac/apps/`: the Mac front ends, one Swift package
  ([`mac/apps/README.md`](mac/apps/README.md)).

## Build

```sh
cargo build
cargo test
```
