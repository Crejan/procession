# Hand-over (2026-11-20)

Written before a restart of the owner's Mac, so that new sessions can take up
the thread. It is a snapshot: check every commit number with git before
relying on it. Decisions are in the documents, not here.

## Roles and standing rules

- **The owner** decides what he wants. He alone merges `integration` into
  `main`. Reply to him in German; agents and the designer are written to in
  English.
- **The orchestrator** (one session) coordinates the agents, owns the
  workspace `Cargo.toml`, `README.md` and `doc/`, writes no code, merges
  agent branches and lands them on `integration`. It never commits to
  `main`, never pushes, never publishes.
- **The designer** (a separate session) settles design and security
  questions. The orchestrator never guesses one. Questions go as one list per
  area; the designer reads the landed text of that area first and answers
  each point "settled" or "not settled".
- **Agents**: each changes only its own crate directory (bounded exceptions
  are granted explicitly, in writing). The specifications are the contract;
  the terms of `doc/approvals.md` section 1 are binding. An agent runs
  nothing with Secure Enclave keys or Touch ID, reads nothing under
  `secrets/` or `.env`, treats the fundament and Atticus repositories as
  read-only, and does not work around a refusal of the sandbox. Tests make
  their directories new and remove them. Test leftovers are deleted only on
  the owner's word.
- **Narrow line**: one finishing line at a time, side work parked; formats
  that are frozen stay frozen.

## How a landing works

1. Agent branches are `agent/<crate>`, each in `.worktrees/<crate>`.
2. Merge them into the scratch branch `check2` (`.worktrees/check2`).
3. Run `sh ci/sweep/sweep.sh`: build, tests under umask 022, 002 and 077
   with `--no-fail-fast`, workspace clippy, the p-act guard run, clippy per
   feature set for p-act and p-ermit. Never edit the script while it runs.
   No agent should run tests beside it: several failures today came from
   load alone.
4. Read the result in one command. Land in a **separate** command, after
   `git merge-base --is-ancestor integration HEAD`, with
   `git merge --ff-only`. Nothing lands on a failed sweep.
5. Give the owner one named commit for his container run
   (`sh ci/linux/run.sh` in `.worktrees/integration`).

The sandbox of an agent session cannot bind a TCP port, cannot open a
pseudo-terminal, cannot reach crates.io and cannot drive the container tool.
What needs those runs only in the owner's container run or by his hand.

## State

`integration` is at the commit that adds this file; the last code commit
that passed a sweep and landed is `cbdd17e`. `main` is at `17c489a`.

| Branch (worktree) | Head | State |
|---|---|---|
| `agent/p-act` | `d0a1aba` | not landed: `BrokerBlock` (the `broker` block of a service's file, `a72a226`), the test kit `broker-test-support` (`97d5684`), the page `proposals/broker-service-side.md`. Landed before: shared URL rule, `https-client`, TLS for the listener |
| `agent/p-robe` | `f35ae71` | not landed: probe's broker form (the file with one `broker` block; end-to-end tests over the scripted broker). Landed before: `tls_cert`, `tls_key` |
| `agent/p-lace` | `6e3d5c7` | not landed: fixes for the Linux container (the stand-in sudo logs with printf; the socket directory falls back to the temp directory). Phases 1 and 2 are landed |
| `agent/linux-ci-merged` | `148a5cb` | not landed: nodejs in the image, the new step `clippy-sets` (`agent/linux-ci` is `78c9e78`, on an older base) |
| `agent/p-ledge-mac` | `2cb07dd` | not landed: Mac texts, `kcchecks.swift` with the keychain hand checks K1 to K11 and X1 to X4, SPEC section 4 step 6 as one step |
| `agent/p-age` | `6efb409` | not landed, not yet in any sweep: the log line of a signing failure carries ssh-keygen's own words; the fragile test made robust. Its findings on the open finding below are in its report |
| `agent/p-ledge` | `74d7a6d` | landed |
| `agent/p-rover`, `agent/p-reserve` | landed | idle |
| `check2` | `f06e2dc` | scratch: the merge of all the above except p-age; its sweep was running when this was written. If it was not read as passed, run it again |

**Open finding.** In a sweep under load, `crates/p-age/tests/connections.rs`
(line 36) failed once: the broker printed "cannot sign a clearance:
ssh-keygen failed (exit status: 255)" and the service then got the silence
timeout instead of an answer. Asked of p-age: the cause, and what the broker
does today when signing a clearance fails. What it should do is the
designer's to settle.

p-age's answer (`6efb409`): the failed signing could not be reproduced. Its
reasoned reading is that the test failed first (its waiting service said
nothing for longer than the 600 ms silence of the test on a loaded machine,
and was correctly closed with `timeout`); the panic then removed the test's
directory while the broker was still signing, hence exit 255. Today the
product answers a failed clearance signature with `refused` `busy` and holds
that answer, so the person's approval is lost. `busy` is defined as the
broker's own limits only, so this is an open question for the designer:
(a) keep it, (b) the same answer but the approval stays held and a
resubmission signs again, (c) no answer and the approval held, (d) a code of
its own.

**Seen once, not explained.** p-robe's `stage1.rs`
`the_real_parts_against_each_other` ("pledge serve did not start") while
other test runs were going; and, earlier, a p-age test on the owner's Debian
by hand (probably run as root; passes in the container).

## Built, and where it has never run

| What | Has run | Has never run |
|---|---|---|
| p-ermit, p-act, p-age, p-ledge, p-robe tests | here under three umasks; in the Linux container at `807ccc2` (all passed, real TCP included) | the commits after `807ccc2` in the container |
| TLS for the shared listener (`tls_cert`, `tls_key`) | over Unix sockets with a test root | over a real TCP port; on an address off loopback; the 60 s reload at its real interval |
| probe's broker form | the file; calls over the scripted broker on a Unix socket | `probe serve` with TLS and the broker over real TCP; against the real broker (`page`) |
| p-lace core, SQLite, CLI, socket, tokens | here, Unix socket | as another user or as root; beside a running server under load |
| p-lace HTTP API and web UI (htmx) | the router in process; `app.js` under node against stand-ins | any browser; any TCP listener; a real proxy |
| p-lace host side (sync, claim, gate, install) | against the router in process; fixture PAM files | a real network; PAM, sudo, systemd, a real `/etc`; a TLS handshake |
| p-lace fixes for the container | here | the container (the fallback directory, the test under dash) |
| `ci/linux` with nodejs and `clippy-sets` | its own 219 checks | a container |
| the administrators' group on `admin.sock` | the two-account check in the container | |
| pledge on a Mac with keys in key hardware | nothing built | everything; the hand checks are the owner's |
| `sechecks`, `kcchecks` | the owner ran `sechecks` (results in the README table); `kcchecks` is type-checked only | `kcchecks` at all |

## Owed work, in order

1. Land what is unlanded (table above), after a sweep that passed.
2. The owner's container run on that commit.
3. A container step for `probe serve` with TLS and the broker form over
   real TCP.
4. The tty guard in pledge with pty-driven tests (a pseudo-terminal can be
   opened in the container).
5. A script that makes a throwaway root and a host certificate for a given
   name with one command.
6. pledge's Mac side, after the keychain hand checks.
7. p-lace phase 3 only after the owner has tried phases 1 and 2; its
   entrance for agents waits for stage 3.
8. Stage 3 (`page-sync`, check 4's every-group rule, `tls_crl`, the hosts'
   list): not started.

**Owed by p-age, settled by the designer on 2026-11-20 (not built): a failed
clearance signature.**

1. The approval stays held and the broker tries the signature again on its
   1 s sweep, for at most 10 s from the first failure. Nothing is said to the
   service meanwhile; a success is delivered as a normal `approved`.
2. If it still fails after 10 s: `refused`, reason `not-ready`, and the log
   has `approval-lost:sign`. `not-ready` already means "the broker is up and
   cannot vouch for anything"; `busy` keeps its one meaning (the broker's own
   limits) and is no longer used here. No new code in p-act.
3. That answer is held and delivered like any other; the approval is dropped
   with it. The agent is told try-later and a new call gets a new dialog.
4. Each failed attempt is a log line with ssh-keygen's exit status, never
   its output. **This contradicts p-age's commit `6efb409`,** which appends
   ssh-keygen's own words (escaped and bounded) to that log line: p-age takes
   that out again before `6efb409` lands, or the designer is asked once more.
5. In p-age's test the directory must outlive the broker. The reading of
   what happened in the sweep is plausible and needs no more work.

The text of `doc/approval-connections.md` gains this rule when it is built
(the orchestrator writes it).

## Waiting for the owner

1. The container run: `cd .worktrees/integration && sh ci/linux/run.sh`,
   then the path of `RESULT.txt`.
2. The keychain hand checks K1 to K11 (X1 to X4 if he has time):
   `crates/p-ledge/proposals/stage2-mac-checks/`, README section 8 (on
   `agent/p-ledge-mac` until landed). In every keychain dialog: Deny.
3. Mac checks still open: 11 (`ssh localhost`), 16 (right after a restart:
   `./sechecks sign plain` and `./sechecks sign touch`), `sign touch` with
   the lid closed, 7c.
4. Trying p-lace by hand: `crates/p-lace/proposals/TRYOUT.md`.
5. p-lace `proposals/spec-changes.md`: `params_order`, how place knows
   stage 3, B7 to B20.
6. Whether certificate checking is to be switchable off for tests.
7. The two `find` commands that delete the test leftovers in
   `/tmp/claude-501` and `/tmp/claude` (the sandbox refuses them to an
   agent; he said yes to deleting).

## After a restart

The agent sessions lose their context; branches and worktrees stay. A new
agent reads its crate's `SPEC.md`, `doc/`, and its crate's
`proposals/REPORT.md`. The orchestrator's memory directory has a note
`orchestrator-handover` that points here.

## The designer's open points (2026-11-20)

Role: a separate session is the designer. The orchestrator sends design questions as one list per area; the designer reads the landed text of that area first, answers each point "settled" or "not settled", and reports each round to the owner in German with a recommendation where the owner must decide. Decisions are in the documents, not in this section: approvals.md, approval-formats.md, approval-connections.md, the crates' SPEC.md files, crates/p-ledge/doc/keys-on-a-mac.md, doc/fundament-approvals-note.md.

Waiting for the owner:
- The keychain hand checks K1–K8 (and X1–X4 if he has time), crates/p-ledge/proposals/stage2-mac-checks/, README section 8. Way A (handle as a keychain item with an access list naming pledge's signature) is taken if K1, K2, K4, K5, K6 come out as expected; then the three requirements in stage2-mac.md enter the SPEC and keys-on-a-mac.md loses its reservations. If K5 shows a dialog: sign with an explicit requirement and repeat K1 and K5 before judging.
- Whether a throwaway certificate authority from one command is enough for his tests, or whether he wants certificate checking switchable off. The designer's recommendation: no switch; if he insists, a build-time feature no release build has. The script for the throwaway authority is owed either way.
- The next container run (ci/linux/run.sh) after the Linux test fixes; with it the tty guard in pledge and the pty-driven tests become possible.
- His word on deleting the test leftovers in the sandbox's temporary directory; the crates for p-lace's SQLite step if still missing; Mac checks 7c, 8, 9, 11, 13, 16.
- Merging integration into main is his.

Decided by the owner in this stretch, to be found in the texts: host certificates under one certificate authority per site, from fundament (no pinned keys); a revocation list handed on by the broker (stage 3, optional per site); user presence (finger or password) for the three asking keys; handles in the keychain and pledge signed with his developer identity; one step for a confirmed approval (dialog and prompt together, the touch is the yes).

Owed by the designer or likely to come back as questions:
- What the broker does when signing a clearance fails (p-age saw ssh-keygen exit 255 once under load, the approved request then got no answer until the silence timeout). First thought, not a decision: it must end in an answer the service can act on at once, never in silence.
- The revocation list's messages and the bundle's new optional member `tls_crl` when stage 3 is taken up.
- Stage 3 texts: check 4's rule that every group a delegation names must be a group the person is in; the hosts' list; `page directory extend`.
- p-lace: its agents' entrance is built on the broker form and switched on at a site only from stage 3; SPEC 6.1 changes (a `-` stays in a tool name; a purpose over MCP is at most 200 characters or 512 bytes; adapter tools fixed at start).
- Fundament: the list in doc/fundament-approvals-note.md; the port's orchestrator (session fundament-port-d0, beads in ~/dev/ws/fundament-port) was given twelve items from it on 2026-11-20.

Note by the orchestrator on two lines of that section, as of this writing: his word on deleting the test leftovers is given (yes), and the crates for p-lace's SQLite step are fetched and in use.
