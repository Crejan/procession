---
id: a-hand-scripts-copy-under-preserves-identifier-lives-only-for-its-checks
title: A hand script's copy signed under preserve's identifier gets no more than the installed preserve, is removed at every end of its script, and never leaves the operator's Mac; the window it opens is the identity's known limit
date: 2026-12-07
status: accepted
---

# A hand script's copy signed under preserve's identifier gets no more than the installed preserve, is removed at every end of its script, and never leaves the operator's Mac; the window it opens is the identity's known limit

Accepted on 2026-12-07 by the mayor, option B, as working out the accepted
records within the limit they name (row 6 of
[`keys-on-a-mac`](../../crates/p-ledge/doc/keys-on-a-mac.md)); the two checks
under "Checks" are durable. Built with the acceptance, beyond what the context
below found: `bound-run.sh` kept its copy where its clean-up gave up early or
was interrupted, and removes it first now; the session names the work
directory of `sftp-run.sh` too, which holds no such copy.

Sources are `path:line` on procession `agent/main` at `cad5d4c`, and, for
the hand script of preserve's first backup and its tool, on `e5767f3`, which
had not landed when this draft was written. Nothing was built or run for it.

## Context

Three hand scripts sign copies of the checkout's programs with the team's
Developer ID identity under preserve's release identifier
`de.c-it-work.procession.preserve`, with the hardened runtime, read back:

| Script | Copy under preserve's identifier | What it is for | How long it exists |
|---|---|---|---|
| `crates/p-reserve/mac/hand-test/first-backup-run.sh` (`e5767f3`) | `probe-preserve`, from `crates/p-reserve-core/examples/mac-probe.rs` | the account's names, for `mac_account_is_confined_to_its_path` and the provider's snapshots | signed right before one listing, removed right after it (`:720-727`) |
| `crates/p-ledge/mac/hand-test/bound-run.sh` | `drive-preserve`, from `crates/p-ledge/examples/bound-drive.rs` | the control of `bound_service_serves_only_preserve` | the run; removed by its `EXIT` trap (`:128-129`) |
| `crates/p-reserve/mac/hand-test/helper-run.sh` | `preserve` (the checkout's) and `drive-preserve`, from `crates/p-reserve/examples/helper-drive.rs` | the checks H1 to H10 of preserve's snapshot helper | until `--undo`: the script has no trap, and its last line asks for `--undo` (`:162`, `:474-478`) |

All three lie in the person's temporary directory (`first-backup-run.sh:101-102`,
`bound-run.sh:48-49`, `helper-run.sh:53-54`).

### What such a copy obtains from pledge

The requirement pledge's two Mach services judge on each message is Developer
ID of pledge's team, the identifier `de.c-it-work.procession.preserve` and none
of the entitlements that let code in; the hardened runtime is not part of it
(`doc/adr/preserves-bound-key-only-over-xpc.md:185-202`). Every copy above
satisfies it, so while it runs it gets:

- **from the target service**, the site's target: host, port, user, path,
  host key (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:85-95`);
- **from the bound key service**, user authentications signed with
  preserve's bound key, bound to the session and to the bound key's host key
  (`doc/adr/preserves-bound-key-only-over-xpc.md:98-105`): any number of
  logins to the backup account. With the repository password, a 0600 file
  every program of the person reads, a login reads every backup and can
  delete them down to the provider's snapshots (`:55-60`);
- **from the snapshot helper**, what it gives the signed preserve
  (`crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md`).

That is the whole of what the records keep from every other program of the
person; the test copies are judged by it.

### Can another program of the person steer a copy?

- **Code loaded in, a debugger.** Each copy is signed with the hardened
  runtime and no entitlement, read back, or the script stops
  (`first-backup-run.sh:478-489` on `e5767f3`, `bound-run.sh:182-193`,
  `helper-run.sh:235-248`). The system then refuses library injection and
  debugging (`crates/p-ledge/doc/keys-on-a-mac.md:261`, row 4: Apple's
  documentation, no hand check yet).
- **Arguments and environment, by what each copy's code does.**
  - `mac-probe list` logs in as preserve does and prints names only
    (`mac-probe.rs:10-12`, `:192-216` on `e5767f3`). The caller chooses the
    host, user, port, known hosts and directories; host and user are checked
    as words (`crates/p-reserve-core/src/sftp.rs:207-208`), `ssh` runs with
    `-F /dev/null` and an empty environment (`sftp.rs:226`,
    `mac-probe.rs:163-166`), and pledge signs only for the bound key's host
    key. What a caller gains: the names in any directory the account reaches.
    `TMPDIR` chooses where the relay's socket lies; the relay accepts only its
    own `ssh` (`doc/adr/preserves-bound-key-only-over-xpc.md:111-118`).
    `ask-target` gives the target.
  - `bound-drive` sends one request, a signature with a key nobody holds; no
    argument changes it (`crates/p-ledge/examples/bound-drive.rs:7-9`). A
    caller gains nothing.
  - `helper-drive` speaks the helper's verbs (`status`, `take`, `release`,
    `hold`; `crates/p-reserve/examples/helper-drive.rs:4-8`), as preserve's
    backups make the helper do.
  - The checkout's `preserve`, signed by the team, takes the release's form
    (`doc/adr/a-release-build-never-takes-the-development-form.md:133-137`):
    every verb of preserve, with preserve's own question to the person before
    contents are read (`crates/p-reserve/SPEC.md:272`, `:503`). That is what
    the installed `/usr/local/bin/preserve` gives any program of the person
    already. `helper-run.sh` asks the operator to give this copy Full Disk
    Access and to take it away by hand at the end (`helper-run.sh:406`,
    `:474-475`).

So a copy as built, steered by another program, gets names at most beyond
what the installed preserve gives.

### What deletion does not bound

The signature lies in the file. A program of the person that copies the file
while it exists, for instance by watching the person's temporary directory,
keeps a program under preserve's identifier after the script has removed its
own; it stays valid until Apple ends the identity's validity
(`crates/p-ledge/doc/keys-on-a-mac.md:263`, row 6). Whether the missing
`--timestamp` ends it earlier, at the certificate's expiry: not verified.

A program of the person can also put its own code at the path between the
build and `codesign`, or during `cargo build`, where the build scripts of
the dependencies run as the person (`first-backup-run.sh:464-482`,
`bound-run.sh:178-185`, `helper-run.sh:221-239`). The team then signs that
code under preserve's identifier with the hardened runtime; the read-back
checks the flag, not the code. Such a copy has the login: it reads and
deletes. The keychain's prompt, where there is one, names `codesign`, not the
file. The same path is open for every release build signed on that Mac
(`doc/mvp-install.md:703`): it is not the test tools', it is row 6's.

Row 6 records that `codesign` did not ask for the key on the owner's Mac on
2026-12-04 (`keys-on-a-mac.md:263`). Where it does not ask, any program of
the person signs its own code as preserve without any test tool, and the
copies add nothing. Where it asks, a copy taken in the window is the one way
around the prompt, and what it gives is the table above.

### The precedent

The key holder's hand check builds a holder with an identifier of its own
and signs the test tool under it, so that the tool never reaches a person's
keys (`crates/p-ledge/adr/mac-holder-binds-each-request-to-pledge.md:225-231`).
Here pledge's requirement names preserve's release identifier, built in
(`doc/adr/preserves-bound-key-only-over-xpc.md:90-95`), and the checks the
accepted records name are of the person's own installed pledge and account
(`doc/adr/preserves-bound-key-only-over-xpc.md:127-142`,
`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:170-189`,
`doc/adr/a-mac-gets-its-backup-target-from-the-site-bundle.md:264`).

## Decision

### The options

| Option | What it protects | What it costs |
|---|---|---|
| A. As built | the copies' code gives names at most beyond the installed preserve | `helper-run.sh`'s two copies stay until `--undo`, after a stop or a signal too, and its preserve keeps Full Disk Access until the operator takes it away |
| B. As built, with the rules below (recommended) | as A, and no copy outlives the run that made it, whatever ends the run, except at a power loss or `kill -9`, which the session's undo finds | a trap in `helper-run.sh`; one line in the session's end |
| C. B, and drop the listing: the operator judges the confinement and the provider's snapshots at the provider's panel | the one copy whose code is not preserve's and that logs in | the operator's time at the panel at each candidate; the view from preserve's own key is lost; the window of the other two copies stays |
| D. A pledge built for the hand check with an identifier of its own, as the holder's check does | no copy ever reaches the person's key or account | the checks no longer show the installed release pledge, which is what the accepted records ask; a second build of pledge in the session |

### The choice

Option B.

1. **What a copy may do.** A program the team signs under preserve's (or
   pledge's) release identifier for a hand check gets, by its own code, no
   more than the installed program of the same commit gives a caller without
   the person: no write and no delete at the account, no contents read, and
   it prints no signature, no agent answer, no key and no password. Where a
   request can be fixed in the code, it is (`bound-drive`'s key, `mac-probe`'s
   one command). The three copies above hold this as built. *New.*
2. **Where and when.** It is built from the checkout of the commit under
   test and signed on the operator's Mac only, as late as its first use
   allows; a copy used by one step is removed by that step, as
   `first-backup-run.sh` does. *Works out* point 1.
3. **Removed at every end of its script.** An `EXIT` trap and a trap on
   `HUP`, `INT` and `TERM` remove every copy, as `first-backup-run.sh` and
   `bound-run.sh` have it. `helper-run.sh` gains them: its copies go when
   its run ends, not at `--undo`; the Full Disk Access entry stays the
   operator's to remove, and its last line keeps saying so. *New* for
   `helper-run.sh`.
4. **A power loss or `kill -9`.** No trap runs. The session's undo already
   runs a script's `--undo` where its work directory is there
   (`ci/hand-test/session.sh:292-300`); the session's last line names any work
   directory of the three scripts that is still there, with its `--undo`.
   *Works out* `ci/hand-test/README.md:49`.
5. **Never off the Mac, nothing for a release.** No copy goes into a record,
   a package, a commit or another machine: a script keeps text only, and the
   package signs its programs by name from the release build
   (`ci/package/sign-mac.sh:19-20`, `:39`). Nothing changes for a release.
6. **Known limit, row 6's.** Removal bounds the script's copy, not a copy
   another program of the person made in the window, nor code put in place
   before `codesign`. Both are the identity's limit
   (`crates/p-ledge/doc/keys-on-a-mac.md:263`); named, not closed.

### Checks

Named for the mayor; none is a hand check.

- `hand_copy_under_preserves_identifier_is_removed_at_every_end`: in each of
  the three scripts' tests on Linux, with stand-ins, a run ended by `stop`,
  by `INT` and by `TERM` leaves no copy in its work directory.
- `session_names_a_work_directory_left`: the session's tests: a work
  directory of one of the three scripts left from an earlier run is named
  with its `--undo` at the session's end.

Point 1 is a property of each copy's code, judged at review; a test of a
test tool against a stand-in would show nothing of it.

## Consequences

- The hand checks the accepted records name keep their copies under
  preserve's identifier; the window they open is no larger than names in the
  account beyond what the installed preserve gives, while the identity's
  limit stays as row 6 has it.
- `helper-run.sh` removes its copies at its end; its `--undo` still removes
  the rest.
- Whose decision: B works out the accepted records, whose hand checks need a
  program under preserve's identifier, within a limit they already name; it
  is the mayor's. Whether the identity's key on the operator's Mac asks
  before `codesign` uses it is the operator's (secrets, the Mac): row 6 says
  it did not on 2026-12-04, and while it does not, any program of the person
  can sign as preserve or pledge.
