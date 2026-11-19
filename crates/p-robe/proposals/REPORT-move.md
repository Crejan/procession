# The move of the service core, step 1 (p-robe, 2026-11-19)

Feature `service` of `p_act` (blocking, no runtime): `p_act::service`. A pure move: no form, no output byte, no behaviour changed. The golden
files of `tests/golden/` are **unchanged** (`git diff` of them is empty); the only edits to the golden tests are listed below.

## What moved (p-robe file -> p-act file)

| From (`crates/p-robe/src/`) | To (`crates/p-act/src/service/`) | How |
|---|---|---|
| `service.rs` (the core: `Service`, `Settings`, `ToolCall`, `Handled`, `Event`, `decide`, `verify`, the log lines) | `core.rs` | generic over the trait `Actions`; **the four probe-specific calls became trait methods** (see below) |
| `pledge.rs` | `pledge.rs` | verbatim; `submit_and_wait` already takes the clock |
| `store.rs` | `store.rs` | verbatim |
| `outcome.rs` (classes, the pledge and broker code mappings, their tests) | `outcome.rs` | verbatim; `dispatcher()` and its test stay (below) |
| `answer.rs`, `text_rule.rs`, `json.rs` | the same names | verbatim |
| `clock.rs`, `certificate.rs` | the same names | verbatim |
| `setup.rs` | `setup.rs` | the service's name is a parameter (`run`, `run_if_due`) and the command of the note (`note(done, command)`); the principal is `<service>@<host>`, byte-identical for `probe` |
| `audit.rs` (the format, `quote`, `clip`, `line`, `Audit`, `Syslog`, `FileAudit`) | `audit.rs` | `Syslog::new(tag, priority)`: the tag and the sink are the service's |
| `testdir.rs` | `testdir.rs` (cfg test) | copy, for the moved unit tests |
| (new) | `mod.rs`, `tests.rs` | the module, and four tests of the core with a service that is not probe (`Demo`: its own `Actions`, a fake pledge, calls made here) |

p-robe keeps every path: `lib.rs` has `pub use p_act::service::{answer, certificate, clock, json, pledge, store, text_rule};`, and `audit.rs`, `outcome.rs`, `setup.rs`,
`service.rs` are thin facades over the moved code with probe's values (`TAG` = `probe`, `PRIORITY` = `auth.info`, `SERVICE_NAME` = `probe`, the command `probe setup`).

## `Actions`: what a service gives the core

`name()`, `find(action) -> Option<Found{takes_params, host_text}>`, `arguments_ok(params)` (the argument class), `rate(action, params)` (the rating the request is
signed with; `Err` is the words after `params-not-accepted:`), `perform(Approved{rating, host_text}, call_id, until, action, params) -> (Outcome, exact)`.
Probe's implementation is `service::ProbeActions` (table lookup, `rate.rs`, `rules.rs`, the runner and `outcome::dispatcher`). The **one-run-at-a-time lock** is probe's policy and is
inside its `perform` (it was a field of the old `Service`). The catalogue (tools with schema) is not in the trait yet: nothing in step 1 uses it (it is the MCP half, step 2).

## What stayed in p-robe, and why

The verb table, `rate.rs`, `rules.rs`, `dispatch.rs`, `lock.rs`, `runner.rs`, `prover.rs`, `kit.rs`, `testverbs.rs`, `main.rs`, `dispatcher()` of `outcome.rs`, `probe`'s settings struct
(`config.rs`: `/etc/probe.json` keeps every member name, no flatten), `ProbeActions`: probe's. `mcp.rs`, `http.rs` and the listen loop of `serve.rs`: step 2. **Not moved, and why:**
- **The settings checks** (`config.rs`): `Config::checked` and `certificate_path` are written against probe's struct (its member names); a generic check needs a decision about what is shared (the certificate path rule, the host-name rule), which is a change of design, not a move. Reported, not done.
- **`service_tests.rs`** (about 60 tests): they exercise the *probe* service end to end (its table, the real dispatcher in this process, the verbs `sys kit`, `test peak`); moving them would drop that coverage. They stay and now run the moved core through `ProbeActions`; the core has its own tests in p-act (`service/tests.rs`) with a service that is not probe.

## Existing p-act items changed: none

Added only: the feature `service = ["formats"]` in `Cargo.toml` (no new dependency: it uses what `formats` has), the line `pub mod service;` behind it in `lib.rs`, and new files under `src/service/`. No existing code, form, test or default feature was touched.

## Edits to tests (the golden FILES are unchanged)

- `src/service_tests/golden.rs`: `service.runner = ...` -> `service.actions.runner = ...` (the runner is now a field of probe's actions, not of the service); `crate::service::Clock` is re-exported by the facade.
- `src/service_tests.rs` (`make_service`) and `tests/stage1.rs`, `stage1_http.rs`, `stage1_sudo.rs`: the fifth argument of `Service::new` is `ProbeActions::new(Box::new(runner))`, and `service.runner` is `service.actions.runner`. Imports and construction only; no assertion changed.

## Tests that ran

p-robe under umasks 022, 002 and 077 with and without `test-verbs`; p-act default, `--features service`, and the guard set (`pact-tls,toml,guard-preserve-order`, with and without `service`); clippy `--all-targets -D warnings` for both crates: see the commit message and the report to the orchestrator for the results.

## What I would improve, for later (not done: a pure move)

1. `Actions` has no catalogue yet (tools, schema, rating rule, the outside-text mark): step 2 needs it for the MCP half; it will want its own `Tool` type.
2. `ProbeActions::rate` looks the row up again after `find` (the trait could return the found row's handle); harmless, and the table is small.
3. `Found` and `Approved` carry two fields each; a service with more to say will want an associated type.
4. `setup::note` returns a `String` now (it was a `&'static str`), because the command is a parameter.
5. `FileAudit` is compiled always (it was behind `test-verbs`); it is tiny, but it is in a release build of every service.
6. The settings checks, above: decide what the shared rules are (certificate path, host-name characters) and move them with a design.
7. `p-act`'s crate documentation says "no sockets and no I/O beyond running `ssh-keygen`": with `service` that is no longer true of the feature (pledge's `service.sock`); the sentence should say "of the default features". (An existing p-act file: not touched.)
8. The unit tests of the moved modules call the service `"probe"`; they are the same strings as before, and a second name in one of them would test the parameter better.
9. The `initialize` instructions of the MCP layer say "this host's diagnostics service": step 2 must take them as a parameter, byte-identical for probe.
10. `testdir` is duplicated (p-robe and p-act).
