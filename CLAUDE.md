# procession

Tools for diagnosing, operating and administering hosts and workstations, one
Rust crate each in `crates/`; the crate table is in `README.md`.

## Docs

- The doc check, from the repository root: `docslint check`. Before a doc
  commit: `docslint generate`, then `docslint check`. The config is
  `docslint.toml`; `doc/generated/` is written by the generator only.
- A page or a decision lives in the lowest directory that contains every
  crate it concerns. One crate: `crates/<crate>/SPEC.md`, its `README.md`,
  `crates/<crate>/doc/<topic>.md`, ADRs in `crates/<crate>/adr/`. Several
  crates: `doc/<topic>.md`, ADRs in `doc/adr/`.
- A `SPEC.md` is its crate's contract, including what is not built yet.

## Tracker

- Comment on an item: `bd comments add <id> -f <file>`.
- File a new item: `bd create "<title>" -l proj:procession --body-file <file>`
  (only the orchestrator files).

## Code changes

A test that breaks on an intended change and held only words or internals (the
wording of a message nobody parses, a private function, the shape of a task) is
deleted, not repaired; the notes of the bead name it. A format someone reads
(an exit code, the audit line, MCP bytes, anything a SPEC names) stays.

Run the sweep in the foreground: at landing `sh ci/sweep/sweep.sh --since <commit>` (the crates changed since the start commit); the full set, `sh ci/sweep/sweep.sh`, is the operator's, before a rollout.
