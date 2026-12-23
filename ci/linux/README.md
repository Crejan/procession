# The Linux test run, on the Mac

*Runbook.*

One command, a fresh container each time, the build kept between runs, one result:

```
sh ci/linux/run.sh                 # tests the commit of the checkout this script lies in: the default run, with the build cache
sh ci/linux/run.sh /path/CHECKOUT  # or of another checkout
sh ci/linux/run.sh --fresh --full  # every step, built from nothing: required before a release
sh ci/linux/run.sh --help
```

(On the Linux guest, with no container tool, the release's test part has a run of its own: `sh ci/linux/overlay-run.sh`, see
"The test part of the release, in the guest".)

It needs Apple's `container` tool with its services started (`container system start`), and network (see "Network").
Exit code 0 only if every step of the run passed; 1 if a step failed or was not run; 2 if it could not start (a `STOP:` line
says why). The result is `RESULT.txt` in the result directory (default: a new directory under `$TMPDIR`, printed in the first
line; `--out DIR` to choose): PASS, SKIP or FAIL per step, the commit, the image, the build cache, kernel and architecture, and
every log whole. The logs are also files in `logs/`.

It was written where the tool answers "Operation not permitted". The owner has since run it (from 2026-11-20; see "What has
run, and what never has" at the end). The build cache, the step limits, `--full`, `--drop-cache` and the interrupt handling
were added after those runs and have not run with the real tool.

## What a run does

The default run is the lean one: the steps marked `--full` in the table are not part of it, and `RESULT.txt` and the screen
name them as "not part of this run". They are not `SKIP` and not `NOT-RUN`, and they count for nothing: a default run whose
steps all passed is `RESULT: PASSED`. `--full` adds them; it is required before a release, together with `--fresh`.

| Step | Who | What |
|---|---|---|
| `image` | Mac | `container build` from `Containerfile`: Debian 13 (trixie), Rust by rustup in one named version, the tools |
| `start` | Mac | the work volume (the build cache, or with `--fresh` a new one of `--work-size`, default 60g) and a fresh container (`--cpus`, default 6; `--memory`) |
| `copy-in`, `unpack` | Mac, root | the commit as a git bundle, the scripts of `inside/` and the cache's key, one tar file, copied in and unpacked |
| `prepare` | root | checks the image tool by tool, makes the build cache ready (`inside/cache.sh`), brings the checkout to the commit as the user `builder` (a kept one moved by git, or a clone), writes kernel, architecture and versions |
| `fetch` | builder | `cargo fetch --locked`: the only step inside that uses the network |
| `test-umask-022`; `-002`, `-077` with `--full` | builder | `cargo test --workspace --offline --no-fail-fast -- --show-output` under that umask, every strict switch set |
| `clippy` | builder | `cargo clippy --workspace --all-targets --offline -- -D warnings`: the workspace as one build, features unified |
| `clippy-sets`, with `--full` | builder | `sh crates/p-act/proposals/clippy-sets.sh`, unchanged: clippy for each feature set of `ci/clippy-sets.txt` on its own |
| `pact-guard` | builder | `cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order -- --show-output`, strict switches set |
| `probe-test-verbs`, with `--full` | builder | `cargo test -p p-robe --offline --features test-verbs --no-fail-fast -- --show-output`, strict switches set: the test targets that `cargo test --workspace` does not build |
| `player-service` | builder | `cargo test -p p-layer --offline --features service-tests --no-fail-fast -- --show-output`, strict switches set: `player service` and its tests, behind a feature that `cargo test --workspace` does not turn on |
| `reserve-engine`, with `--full` | builder | `cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output`, strict switches set: the repository engine on `rustic_core` and its tests (repositories written by `rustic_core` and by the image's `restic`; `preserve snapshots`, `ls` and `restore` as processes), behind features that `cargo test --workspace` does not turn on |
| `admin-check` | root | `crates/p-age/proposals/admin-group-check/check-administrators.sh CHECKOUT`, unchanged |
| `admin-undo` | root | its `undo-administrators.sh`, then a look for leftovers (accounts, group, directories) |
| `syslog` | root | starts `rsyslogd` and proves that an `auth.info` line written with `logger` reaches a file `a2` reads |
| `stage-a1`, `-a2`, `-a3` | root | `crates/p-robe/proposals/stage1/a1-prepare.sh CHECKOUT`, `a2-check-rule.sh`, `a3-run-cross.sh CHECKOUT`, unchanged |
| `stage-a-undo` | root | its `undo.sh`, then a look for leftovers |
| `usher-linux-rt` | root | `cargo test -p p-usher --offline --test linux_rt -- --show-output` as root (SCHED_FIFO threads, CAP_SYS_NICE), strict switches set (not `PUSHER_TESTS_STRICT`), its own target directory `/work/target-root`; SKIP if a test skipped itself |
| `admin-root` | root | `cargo test -p p-age --offline --test administrators -- --show-output` as root, strict switches set, the target directory `/work/target-root`: the branch for uid 0 of `with_a_group_configured_the_brokers_own_user_is_dropped_unread_and_nothing_changes`, which the test runs as `builder` never reach. FAIL unless the shell is uid 0, that test is in the log as `ok`, and at least one test passed. No test of the file prints `SKIPPED`, so there is no SKIP. Afterwards `/work/cargo-home` and the checkout are given back to `builder` |
| `package`, with `--full` or `--package` | builder, root | `/work/target-package` and `/work/package` made new and empty, then `sh ci/package/package.sh --offline --out /work/package` with `CARGO_TARGET_DIR=/work/target-package`: the release build never comes from the cache. The archive and its `SHA256SUMS` are copied to where `collect` packs them (`out/package/`) |
| `collect`, `copy-out` | root, Mac | what the container holds for the result (facts, a2's own logs, probe's audit lines, the syslog files), printed and packed, the packed file copied out |
| `cleanup` | Mac | the container deleted, and a `--fresh` run's volume; the build cache stays (`--keep` leaves the container and prints how to enter and delete) |

What depends on what: nothing inside runs unless `image` to `fetch` passed. After that each of the test runs, clippy, the guard
and the administrators' check runs whatever the others said. `a1` runs only after `syslog` passed, `a2` only after `a1`, `a3`
only after `a2` (the runbook's rule: no script after one that did not end well). An undo runs whenever its check was started.
A step that was not run is `NOT-RUN` and counts as not passed. `usher-linux-rt` and `admin-root` run after every step that
builds as `builder`, because as root they share their `CARGO_HOME`; `admin-root` runs right after `usher-linux-rt` and before
`package`. A step past its limit is `FAIL` with the cause `timeout`, and the run goes on
("Step limits"). When the Mac has less than 10 GiB free before a step, that step and every later one but `collect` and
`copy-out` are `NOT-RUN` with the reason "the Mac has N GiB free: a step now could fail from EIO, not from the commit".

`package` is in a run with `--full`, and `--package` adds it to a default run (it works as before the cache: one more step,
after every test step, whose failure fails the run like any other). The archive comes back inside `results.tar`:
`tar -xf DIR/results.tar -C DIR out/package`. In a kept container, `--only package` makes it again, in a new target again,
and `container cp NAME:/ci/out/package/FILE DIR/` fetches a file (the step's log lists the names). The archive is for the
container's architecture, aarch64 (`ci/package/README.md`). The step has never run. Its crates come from `CARGO_HOME`, which
in a cached run is the cache's (the crates of `Cargo.lock`, checked by cargo when they were downloaded); `--fresh` has a new
one.

A step whose command passed while its tests did not run is `SKIP`: it says so with a line `CI-LINUX-SKIP <reason>`
(`say_skip` in `inside/common.sh`). Only `usher-linux-rt` does: the tests of `crates/p-usher/tests/linux_rt.rs` print
`SKIPPED: needs CAP_SYS_NICE` (or `needs two online CPUs`) and pass, since the step does not set their switch
`PUSHER_TESTS_STRICT`. A `SKIP` counts as not
passed; if no step failed, `RESULT.txt` says `RESULT: INCOMPLETE` and the exit code is 1. The step also prints root's
`CapEff` and the online CPUs, so that the cause is in its log.

How a step's result is known: every step inside ends its output with the line `CI-LINUX-RESULT step=<name> rc=<exit code>`
(`inside/step.sh`). The driver reads the result from that line. A log that does not end with it is a FAIL ("the step did not
finish"), whatever `container exec` exited with: that the tool passes a command's exit code through is not something the
documentation says.

A step that failed has its whole output printed on the screen, with how it ended.

## When a step fails: the command, and one step again

`RESULT.txt` has, for every step that was started inside, two things under "the commands": how the driver started it from
the Mac (`container exec NAME sh /ci/inside/step.sh STEP sh /ci/inside/...`), and the exact command the step ran inside, as
root would type it there (for a test run: `su - builder -c 'cd /work/procession && umask 077 && ... cargo test ...'`; for a
root check: `sh /work/procession/crates/.../a2-check-rule.sh`). The steps write that line themselves (`CI-LINUX-COMMAND`), so
it is what ran, not a copy of it kept elsewhere.

The first runs will fail in these scripts, not in the workspace. For that:

```
sh ci/linux/run.sh --keep                                     # the container stays; its name is printed
sh ci/linux/run.sh --only stage-a2 --container NAME           # that one step again, in the kept container
container exec --interactive --tty NAME bash                  # or go in and type the command from RESULT.txt
container delete --force NAME                                 # when done (after --fresh --keep also: container volume delete NAME)
```

A kept container has the build cache mounted and holds its lock: no run with the cache starts until the container is
deleted (a run started meanwhile stops and names the command). `--fresh --keep` keeps a volume of its own instead.

`--only` copies the scripts of `inside/` in afresh first, so a corrected script is the one that runs. It builds, starts and
deletes nothing, applies no "this step depends on that one", and writes its own result directory, whose `RESULT.txt` says at
the top that it is one step and not a run. What it does not do: bring a new commit in. The checkout inside stays the commit of
the kept run; a correction to the workspace's own scripts (a1, check-administrators) needs a new run. Three steps cannot
simply be repeated: `prepare` stops when the checkout is there already, and `admin-check` and `stage-a1` stop on their own
leftovers until their undo step (`--only admin-undo`, `--only stage-a-undo`) has run.

## The build cache

By default the work volume, mounted at `/work`, is kept between runs as the volume `procession-ci-cache-<CRC>`, so that a run
builds only what changed since the last one. Measured before it was built (seven runs, 2026-11-20 to 27): building was 56 to
77 % of a run, and the same cold build of 228 units took between 74 s and 633 s, by what else the Mac was doing.

| On `/work` | Kept | Why |
|---|---|---|
| `KEY` | yes | the key the volume was made for |
| `cargo-home` | yes | `CARGO_HOME` (the image's `/etc/profile.d/ci-rust.sh`): the crates of `Cargo.lock` |
| `target` | yes | the builder's build output: `CARGO_TARGET_DIR` for every login shell, written by `prepare` to `/etc/profile.d/ci-target.sh` in the container's fresh root file system |
| `target-root` | yes | root's build of `usher-linux-rt` and `admin-root`; root's alone, so `prepare` does not give it to `builder` |
| `procession` | yes | the checkout, moved to the next commit by git (below) |
| everything else (`package`, `target-package`, anything a script left) | no | removed by `prepare` before anything runs |

`/tmp`, `/etc`, `/var`, every account and file the root checks make, and the result directory are new each run, as before:
the cache never holds test state. In the build output, the binaries cargo copies straight into `target/debug/` and
`target/release/` (the last build of a name wins, whatever its features) and `target/tmp/` are removed at the start of every
run; cargo puts back the ones this commit builds.

**The key** is a small text, `/work/KEY` inside and `cache-key` in what is copied in:

```
procession-linux-ci cache layout 1
image procession-linux-ci:rust-1.97.0-c79681115
image-digest sha256:<64 hex>
cargo-lock <cksum CRC> <length>
```

`layout` changes with what lies on the volume (`CACHE_LAYOUT` in `lib.sh`); `image` carries the Rust version and the
Containerfile's checksum; `image-digest` is the first `sha256:` digest in what `container image inspect` printed, and changes
when the image is built again with newer Debian packages (the C compiler that builds `aws-lc-sys` and `ring` is in no cargo
fingerprint); `cargo-lock` is the `cksum` of the commit's `Cargo.lock` (`git show COMMIT:Cargo.lock`, not the work tree's). The
volume's name is `procession-ci-cache-` and the `cksum` CRC of the text. Another key is another volume, built from nothing;
every other `procession-ci-cache-*` volume is deleted, so there is at most one. `prepare` compares the whole text with
`/work/KEY` (`inside/cache.sh`): a volume without a key or with another one (a CRC that collides) is emptied first. If no
digest can be read, or `container volume list` fails, the run goes as `--fresh` and `RESULT.txt` says why.

**One container at a time.** Every container is its own virtual machine; two of them mounting one ext4 volume would break
it, and nothing documented in the tool prevents that. A run with the cache takes a lock first, before it builds or makes
anything: the directory `~/Library/Caches/procession-linux-ci/cache.lock` (`mkdir` is atomic) with a file `owner`
(`pid=`, `container=`, `keep=`, `started=`). It is held while that run lives or while its container exists, a kept one
(`--keep`) or one whose run was killed (`container list --all --quiet`). A run that finds it held stops with exit code 2 and
says who holds it; a lock no run and no container holds any more is taken over. The lock is released at the end of a run,
and when a run is interrupted; `--keep` leaves it with the container.

**The checkout is kept too** (`inside/move-checkout.sh`, as `builder`): `git fetch` of the bundle, `git checkout --force
--detach FETCH_HEAD`, `git clean -ffdx`, then the checks of the clone: HEAD is the commit, and `git status --porcelain
--ignored` is empty. Git writes only the files that differ, so cargo, which judges a workspace crate by its files' times,
rebuilds only the crates that changed and those that depend on them; a fresh clone would give every file a new time. The tree
is exactly the commit all the same. The build output lies outside the checkout, so `git clean -x` takes nothing of value. A
checkout that cannot be moved is cloned afresh, and the log says so.

**What a reused build could hide, and what keeps it out.** Cargo's fingerprints (source times and dep-info for workspace
crates, version and checksum for crates.io crates, the rustc version, features and profile in every unit's hash) and the
build scripts' own `rerun-if-changed` (`ci/built_from.rs` watches `crates/`, `Cargo.lock` and `.git/HEAD`). The key covers
what cargo does not track: the toolchain, the system's libraries and C compiler. Not covered: a rustc incremental-compilation
fault, and a crate whose build script writes into its own source in `cargo-home`. That, and anything else, is what `--fresh`
is for:

- **`--fresh`**: no cache and no lock; a new volume (`--work-size`, default 60g), deleted at the end, and everything built
  from nothing: the run as it was before the cache. **Required before a release, with `--full`:**
  `sh ci/linux/run.sh --fresh --full`.
- After a failed run with the cache, its last line says so: `this run used the build cache NAME (warm); to rule the cache
  out: sh ci/linux/run.sh --fresh`. A failure that `--fresh` does not repeat is a fault of the cache: a question to the owner.
- **`--drop-cache`** deletes every `procession-ci-cache-*` volume and stops; refused while the lock is held. By hand:
  `container volume delete NAME`.

**Size.** The volume is made with `-s 40g` (the cap; it is sparse, so the Mac holds what was written, at most 40 GiB; whether
the tool gives back what is deleted inside is not known). The whole `/work` was 19 GB during `reserve-engine` on
2026-11-27. Over 80 % of `/work` used, `prepare` removes `target` and `target-root` (`cache=reset-full`). `RESULT.txt` names
the cache and its state: `warm`, `cold` or `reset-full`, or `none` with the reason.

**Free space on the Mac** (`df` of `~/Library/Application Support/com.apple.container`, the tool's store), before the
container starts, and before every step:

| The run | Stops (exit code 2) below | Warns below |
|---|---|---|
| cold (a new cache) or `--fresh` | 45 GiB | 75 GiB |
| warm | 25 GiB | 55 GiB |
| during the run, before a step | 10 GiB: that step and the rest are `NOT-RUN`; `collect`, `copy-out` and `cleanup` still run | |

The message names the free space, the cache and every volume of an earlier `--fresh` or `--keep` run, with the command that
deletes it. `RESULT.txt` has the free space and the Mac's load averages at the start and the end.

## Step limits

Every step has a limit. Inside the container, `inside/step.sh` keeps it: past the limit it stops the step there, so that the
container serves the next step: `TERM` to the command, every process below it (from `/proc`) and every process of `builder`,
`KILL` to what is left 10 s later. The step's log then has a line `CI-LINUX-TIMEOUT step=NAME limit=N` and why, the step is
`FAIL` with the cause `timeout`, and the run goes on with the next step. If `container exec` has not returned 300 s after the
limit, run.sh stops waiting, runs `sh /ci/inside/step.sh --stop` in the container (the same stop, for whatever runs), and goes
on; if the container does not answer that either, the remaining steps are `NOT-RUN`. The commands on the Mac (`container
build`, `cp`, `run`, `delete`) have their step's limit too. `--timeout STEP=SECONDS` changes one (repeatable); `--help` lists
them.

The defaults, against the times measured on 2026-11-26 and 27 (runs JDWUJ3 and NrR6VZ, cold builds), with wide room for a
Mac that is busy (the same cold build took 8.5 times as long on a busy day):

| Step | Measured | Limit |
|---|---|---|
| `test-umask-022` (the cold build) | about 12 min | 60 min |
| `test-umask-002`, `-077` | about 80 s each (no build) | 30 min |
| `clippy`, `pact-guard`, `player-service` | about 80 to 100 s | 30 min |
| `clippy-sets` | 7 to 8 min | 60 min |
| `probe-test-verbs` | 3 to 4 min | 40 min |
| `reserve-engine` | 91m 40s of build once (2026-11-26, the day the disk ran full); stalled over an hour once (2026-11-27) | 120 min |
| `admin-check`, `stage-a1`, `stage-a3`, `usher-linux-rt` (they build) | all steps after `reserve-engine` together about 1 min | 30 min |
| `admin-root` (a build of p-age in root's target, then the tests of one file) | not measured | 60 min |
| `admin-undo`, `stage-a2`, `stage-a-undo`, `prepare` | seconds | 10 min |
| `syslog`, `unpack`, `collect` | seconds | 5 min |
| `fetch` | (not measured apart) | 30 min |
| `package` (a release build from nothing) | 165 s on the Mac, from cold, before any archive had an engine; 184 s on x86_64 Linux with 12 processors, `preserve`'s engine included, outside this container | 60 min |
| `image` (the image built from nothing; usually cached) | (not measured) | 60 min |
| `start`, `copy-in`, `copy-out`, `cleanup` | seconds | 10 min |

## When a run is interrupted

Ctrl-C (INT), TERM or HUP: run.sh stops the command it waits for, deletes its container (and a `--fresh` run's volume; never
the cache) and releases the lock, then exits with 130, 143 or 129. It waits for every long command in the background, so that
the signal reaches run.sh itself at once and not through the tool, whose own forwarding failed on 2026-11-27 ("failed to send
signal ... missing signal in xpc message"). With `--keep` the container stays, with the lock; what its step started is
stopped inside (`step.sh --stop`). A run killed with KILL cannot do any of this: its container then holds the lock until
`container delete --force NAME`.

## The checkout goes in as a commit

`git bundle create ... HEAD` on the Mac (the checkout is only read), cloned inside as `builder`, or with the cache moved there
from the commit before ("The build cache"). So:

- `target/`, and every other untracked or ignored file, never goes in: nothing is excluded by a list that could miss something.
- The clone has a real `.git` directory. The workspace's root scripts want `CHECKOUT/.git` to be a directory; a linked work
  tree (a worktree under `.claude/worktrees/`) has a `.git` file, and copying its files would be refused.
- **Tracked files that differ from the commit are not tested.** By default the run refuses such a checkout (`STOP`).
  `--head-only` tests the commit without the changes, and `RESULT.txt` says so. Untracked files are never tested;
  `RESULT.txt` counts them.
- The checkout inside belongs to `builder`, as the root scripts require (they build "as the checkout's owner in a login shell").

## Network

- At image build: Debian's mirrors and `sh.rustup.rs` / `static.rust-lang.org`.
- At each run, in the step `fetch` only: crates.io, with `--locked`. Every later cargo command has `--offline`.

Why fetch and not a copy of `~/.cargo/registry`: `Cargo.lock` carries a checksum for every crate, so a fetch gives the same
bytes on every run and tests nothing but what the lock names. A copy of the owner's registry cache would need no network, but
it reads outside the checkout, carries whatever else is in that cache (593 MB when this was written), and a crate missing from
it would fail the run for a reason that has nothing to do with the commit. The cost of the choice: a cold run (and every
`--fresh` run) downloads the crates again, and there is no run without network. With a warm cache the crates of this
`Cargo.lock` are on the volume already (another `Cargo.lock` is another cache); whether `cargo fetch` then still asks the
index is not verified. Assumed and not verified: that a container has outbound network through the Mac's connection (the
tool's documented examples pull and serve over it).

## The strict switches

Set in `inside/common.sh` (`STRICT_ENV`), for the three test runs, the guard, `probe-test-verbs`, `player-service`, `reserve-engine`, `usher-linux-rt` and `admin-root`. With a switch set, a test that would print
`SKIPPED` and pass fails instead.

| Switch | What it guards |
|---|---|
| `PACT_REQUIRE_TCP=1` | `crates/p-act/src/pact/http.rs`: binding a TCP port (the http and https tests). `crates/p-act/tests/pact_cli.rs`: binding a Unix socket (`pact serve`). `crates/p-ermit/src/peer.rs`: binding a Unix socket (the kernel's list of a peer's groups, SO_PEERGROUPS) |
| `P_ERMIT_REQUIRE_PTY=1` | `crates/p-ermit/src/pty.rs`: opening a pseudo-terminal (and every test of another crate that goes through it) |
| `P_ERMIT_REQUIRE_PYTHON=1` | `crates/p-ermit-py/tests/python.rs`: a `python3` of 3.12 or later (in the image: Debian's `python3`) |
| `PLEDGE_REQUIRE_SSHD=1` | `crates/p-ledge/tests/real_programs.rs`: the login with the real `ssh` through pledge to a local `sshd`. Needs a TCP port, `/usr/sbin/sshd` (hence `openssh-server` in the image; it is never started as a service) and `$USER` |
| `PRESERVE_REQUIRE_SSHD=1` | `crates/p-reserve-core/tests/sftp.rs`, `crates/p-reserve/tests/sftp.rs` and `crates/p-reserve/src/site_tests.rs`: the tests against a local `sshd` that they start as `builder`. Need a TCP port, `/usr/sbin/sshd`, `ssh`, `ssh-keygen` and `ssh-agent`. All behind the engine's features, in the step `reserve-engine` |
| `PRESERVE_TESTS_STRICT=1` | `crates/p-reserve/tests/repo.rs`: file names that are not UTF-8. `crates/p-reserve-core/tests/engine.rs`: the `restic` binary, and file names that are not UTF-8. Both behind the engine's features, in the step `reserve-engine` |
| `PLACE_TESTS_STRICT=1` | `crates/p-lace/tests/identity.rs`: peer credentials (SO_PEERCRED) are supported, and the running uid has an account |
| `PLAYER_TESTS_STRICT=1` | `crates/p-layer/tests/daemon.rs`: binding a Unix socket (the daemon on a real socket, the peer's identity). Also `crates/p-layer/tests/service.rs` behind the feature `service-tests`, in the step `player-service` |
| `PUSHER_TESTS_STRICT=1` | `crates/p-usher/tests/linux_rt.rs`: CAP_SYS_NICE and two online CPUs. **Not in `STRICT_ENV`**: the test runs as `builder` have no CAP_SYS_NICE and would fail, and `usher-linux-rt` records a skip as `SKIP` instead |

**There is no one variable for all crates.** Each crate reads its own, and only its own: p-lace reads `PLACE_TESTS_STRICT`
and nothing else (not `PACT_REQUIRE_TCP`, although some of its skips are about binding a socket); p-act and p-ermit's
socket tests read `PACT_REQUIRE_TCP`; p-ermit's pty tests `P_ERMIT_REQUIRE_PTY`; p-ermit-py `P_ERMIT_REQUIRE_PYTHON`; p-ledge `PLEDGE_REQUIRE_SSHD`; p-reserve and
p-reserve-core `PRESERVE_TESTS_STRICT` and `PRESERVE_REQUIRE_SSHD`; p-layer `PLAYER_TESTS_STRICT`; p-usher `PUSHER_TESTS_STRICT`. The semantics differ too: the `REQUIRE` variables of p-act, p-ermit and p-ermit-py count
empty and `0` as not set, the others count any value as set. The test steps set every variable of `STRICT_ENV` to `1` for
the whole workspace run, so every crate that has a strict mode runs in it. A variable added in a crate would not be set here
until it is added to `STRICT_ENV` (`inside/common.sh`): the list is kept by hand, checked against
`grep -rn 'REQUIRE\|_STRICT' crates`.

p-lace in strict mode (all `PLACE_TESTS_STRICT`): `crates/p-lace/tests/app_js.rs` and `crates/p-lace/tests/ui.rs` need `node` (in the image: Debian's
`nodejs`, no npm); `crates/p-lace/tests/socket.rs` needs a directory `/tmp/claude` it can write in and has no other place (see "What the
first runs showed"); `crates/p-lace/tests/identity.rs`, `host_cmd.rs` and `cli.rs` need the running uid to have an account and groups
with usable names, and peer credentials.

**Clippy per feature set.** The step `clippy` is the workspace as one build, where cargo unifies features: it does not show
what only one feature set shows. The step `clippy-sets` runs the workspace's own `crates/p-act/proposals/clippy-sets.sh`
unchanged. The list of sets is in one place, `ci/clippy-sets.txt`, which `ci/sweep/sweep.sh` reads too. The script stops at
the first set that fails.

p-robe and p-age have no strict switch and no `SKIPPED`: p-robe's Linux-only part is the ignored test `stage1_sudo`
(`PROBE_STAGE1_SUDO=1`), which is `stage-a3`; p-age's is the administrators' check.

**`SKIPPED` without a switch.** Two tests print `SKIPPED` and have no strict mode: `crates/p-ermit/src/peer.rs` ("this account has no
name in the user database"; `builder` has one, so it runs) and `crates/p-rover/tests/ethtool_captures.rs` ("no ethtool captures in
tests/captures/": only a README is there, so **this one says SKIPPED on every run**). `--show-output` puts what passing tests
printed into the log, the driver lists every `SKIPPED` line it finds, and `RESULT.txt` shows them as a `WARN`. They do not
fail the run. The same holds for `crates/p-usher/tests/linux_rt.rs` in the test runs as `builder` (no CAP_SYS_NICE): its
switch `PUSHER_TESTS_STRICT` is not in `STRICT_ENV`, so its `SKIPPED` lines are a `WARN` there.

**What the sshd test starts, and that it needs no systemd.** `ssh_logs_in_through_pledge_to_a_local_sshd_or_is_skipped`
(`crates/p-ledge/tests/real_programs.rs`) starts its own daemon, as the user who runs the test (`builder`), in the foreground of the
test: `/usr/sbin/sshd -D -e -f <its own sshd_config>`, with a host key it makes with `ssh-keygen`, a port on 127.0.0.1 it
picked, its own `AuthorizedKeysFile` and `PidFile` in a temporary directory, `UsePAM no`, `StrictModes no`. Then the real
`ssh` logs in to it through pledge's agent. No unit, no `systemctl`, no socket activation, no service account: the package
`openssh-server` is in the image only for the binary, and nothing starts it as a service. The one thing it needs from the
system is the directory `/run/sshd`, which `prepare` makes (root's, 0755). Whether sshd accepts being run this way in this
container is one of the things a first run shows.

### Not covered

- p-rover's `ethtool_captures` (above): it has nothing to run on until captures exist.
- Stage B of p-robe (tier 2, below).
- p-rover's phase 2 subcommands on Linux: a hand check, not a step of this run.
- x86-64. Every result of this run is an arm64 result.

## Steps 4 and 5 without systemd

There is no systemd in this container: its first process is a small reaper (`--init`) holding `sleep infinity`.

- **The administrators' check** needs none. It makes accounts and a group, starts the broker with `su`, and stops it.
- **Stage A** needs a syslog, not a journal. `probe` writes each audit line with `logger -t probe -p auth.info` and refuses
  the call (exit 3) if `logger` fails. `a2-check-rule.sh` then looks for the lines in `journalctl -t probe` **if journalctl
  exists** and in `/var/log/auth.log`, `syslog`, `messages`, `secure`. So the step `syslog` starts a real `rsyslogd` and
  proves, with a line of the same facility and level, that it lands in one of those files; only then is Stage A run. That is
  one of the places the script names, not a stand-in for one.
- **What cannot run here:** nothing of Stage A. The runbook's hint after a3 ("`journalctl -t probe | grep call=`") has no
  journal to read; the same lines are taken from the syslog files and are in the log of `stage-a3` and in the packed result.
  Everything that needs systemd is in Stage B (units, the timer, `journal_has` in `b-common.sh`) and is tier 2.
- Things Stage A leans on that the `prepare` step looks at and writes down, without deciding the result: whether a program
  in `/run` can run (a3 runs its test from `/run`; fact `run-exec`), the capabilities of root, and whether the host's own name
  resolves (sudo warns on every call if not; the name is then added to `/etc/hosts` inside the container, and the log says so).

## The `container` commands, and where each comes from

Source, fetched for the installed release (CLI 1.1.0), not recalled:
<https://raw.githubusercontent.com/apple/container/1.1.0/docs/command-reference.md>,
<https://raw.githubusercontent.com/apple/container/1.1.0/docs/how-to.md>,
<https://raw.githubusercontent.com/apple/container/1.1.0/docs/container-machine.md>.
The local `container --help` lists the same subcommands (`copy, cp`, `exec`, `build`, `volume`, `machine`, ...); the help of a
subcommand could not be read here.

| Command the driver runs | Read in the documentation | Inferred, and what the run does about it |
|---|---|---|
| `container system status` | the command; "checks whether the container services are running" | that it exits non-zero when they are not. If it exits 0 while they are down, the first real command fails and says so |
| `container --version` | in `container --help` | |
| `container build --progress plain --tag T --file F --build-arg K=V DIR` | every flag; `--progress auto\|plain\|tty` | that an unchanged Containerfile is not rebuilt (the builder's cache). If it is, the cost is time |
| `container image inspect T` | the command; JSON | nothing is read from the JSON: it is kept whole as `image-inspect.json` |
| `container volume create -s 60g NAME` (`--fresh`), `container volume create -s 40g --label procession-ci-key=CRC NAME` (the cache) | `-s`: "size ... with optional K, M, G, T, or P suffix"; `--label` | a small letter (`60g`): the reference's own example writes `size=10g`. Always made before `run`: `-v NAME:/work` with an unknown name would make the volume implicitly, without the cap |
| `container volume list --quiet` | names only | that the names are one per line; the cache is picked by name from them |
| `container list --all --quiet` (the lock) | IDs only; the ID is the `--name` | that a stopped container is listed too (`--all`) |
| `container run --detach --init --name N --cpus C --memory M --volume NAME:/work T sleep infinity` | every flag; `--init`: "an init process ... that forwards signals and reaps processes"; `-v myvolume:/path`; defaults 4 CPUs and 1 GiB (how-to) | that the volume is mounted so that programs on it can run and root can give directories to `builder`: `prepare` proves both or stops |
| `container cp FILE N:/ci/` and `container cp N:/ci/results.tar DIR/` | both directions, in exactly this form, in the reference's examples; "the container must be running" | owner and mode of the copy. `unpack` lists `/ci` first, and unpacks with `--no-same-owner` |
| `container exec N COMMAND ARG...` | the usage line | **that the command's exit code is passed through: not relied on**, see the result line above. That root is the user when no `--user` is given (the image names none): every script of `inside/` that needs root checks `id -u` and stops otherwise |
| `container delete --force N`, `container volume delete NAME` | both; "volumes in use by containers cannot be deleted", hence the order | that deleting a container ends the `container exec` sessions in it (the interrupt relies on it) |
| `container exec --interactive --tty N bash` (printed for `--keep`) | the flags | |

Not from the tool's documentation, and from memory: the names of the Debian packages, the options of `rustup-init`
(`-y --no-modify-path --profile minimal --default-toolchain --component`), that Debian's default `rsyslog.conf` writes
`auth.*` to `/var/log/auth.log`, and that `su -` reads `/etc/profile.d`. Each is checked by a step that says what is wrong
(`image` fails; `prepare` names the missing tool or says that cargo is not on the builder's PATH; `syslog` says that the line
did not arrive and lists `/var/log`).

Why a volume: the size of a container's root file system is not in the documentation, and the Mac's `target/` of this
workspace was 17 GB. A volume has a documented size. The checkout, `CARGO_HOME` and the build output are on it, and it can
outlive the container (the build cache).

## Choices that are the owner's

1. **The Rust version.** Default 1.97.0 (what his Mac has); `--rust 1.91.0` gives the lowest supported one. Clippy with
   `-D warnings` depends on the version. One image per version (the image's name carries it and a checksum of the Containerfile).
2. **Network** on every run (above), or a copy of his registry cache instead.
3. **Where results go.** Default: a new directory under `$TMPDIR` per run; nothing removes old ones.
4. **Time.** The owner's runs of 2026-11-24 to 27, everything built from nothing: 411 s to more than 1987 s up to
   `reserve-engine`, 56 to 77 % of it building. With the build cache a run builds only what changed. Every step has a limit ("Step limits"); Ctrl-C deletes the container ("When a
   run is interrupted"). Each step's time is on the screen.
5. **A checkout with changes** is refused unless `--head-only` (above). The alternative, testing the changes, would mean
   copying files instead of a commit.
6. **Resources.** Default: 6 processors (fewer if the Mac has fewer; the Mac keeps the rest for its own builds), 8g memory;
   the build cache at most 40 GiB, a `--fresh` volume 60g (sparse: as large as it is filled).
7. **The SKIPPED of `ethtool_captures`** is a warning, not a failure (above).
8. **The build cache** is on by default (decided 2026-11-27). **Before a release: `sh ci/linux/run.sh --fresh --full`**, every
   step built from nothing. The default run is the lean one (`--full` adds `test-umask-002`, `test-umask-077`, `clippy-sets`,
   `probe-test-verbs`, `reserve-engine` and `package`); the sweep leaves some feature sets of `ci/clippy-sets.txt` to the step
   `clippy-sets`, so those are linted by a `--full` run only.

## Tier 2: Stage B (design only; nothing of it is built)

Stage B (`b1-prepare-person.sh`, `b2-service.sh`, `b3-agent-calls.sh`, `undo-b.sh`) needs systemd as the init (units
`probe-serve.service`, `probe-setup.service` and `.timer`, `systemctl`, `journalctl -u` and `-t`), `pledge serve` running as
the person on a terminal, and a person answering its questions there. Two facts decide how.

### Fact 1: can systemd be the init under this tool?

What the documentation says, quoted from release 1.1.0.

For a container, <https://raw.githubusercontent.com/apple/container/1.1.0/docs/how-to.md>, "Run a container with a provided
init process":

> By default, the command you specify in `container run` runs as PID 1 inside the container.

So a container never runs the image's init. For a **container machine**,
<https://raw.githubusercontent.com/apple/container/1.1.0/docs/container-machine.md>:

> Containers are typically modeled after an application. A container machine is modeled after a Linux environment. It runs
> the image's init system allowing you to register long running services or test your application under a process supervisor.

> **Real Linux services for testing.** Run a database or whatever your stack needs as a system service — `systemctl start
> postgresql` works on images with `systemd` installed.

> Any Linux image that includes `/sbin/init` works as a container machine.

and its commands, the same page and
<https://raw.githubusercontent.com/apple/container/1.1.0/docs/command-reference.md> ("Container Machine Management"):

> ```
> container build -t local/ubuntu-machine:latest .
> container machine create local/ubuntu-machine:latest --name ubuntu
> container machine run -n dev uname -a
> container machine rm dev              # delete, including its persistent storage
> ```
> `--home-mount <home-mount>`: User's home directory mount option (ro, rw, none). Default: rw
> `--root`: Run as root instead of matching host user

Two things in that for a test: a machine is persistent, and by default it mounts the owner's home directory read-write. A
test machine must be made with `--home-mount none` and deleted after every run. The local `container --help` of the installed
1.1.0 lists `machine, m`.

The one command to confirm it. The documented example image is Ubuntu; this one is Debian 13 like tier 1, with `systemd-sysv`
for `/sbin/init`. It builds a small image with systemd, boots it as a machine without the home directory, asks systemd
whether it is up and whether the journal takes a line, and deletes the machine; the image `procession-systemd-probe` stays
until `container image delete procession-systemd-probe`:

```
d=$(mktemp -d) && printf 'FROM docker.io/library/debian:trixie\nRUN apt-get update && apt-get install -y systemd systemd-sysv dbus util-linux && rm -rf /var/lib/apt/lists/*\n' > "$d/Containerfile" && container build --tag procession-systemd-probe "$d" && container machine create --name sd-probe --home-mount none procession-systemd-probe && { container machine run -n sd-probe --root -- systemctl is-system-running --wait; echo "is-system-running exit code: $?"; container machine run -n sd-probe --root -- systemctl --failed --no-pager; container machine run -n sd-probe --root -- sh -c 'logger -t sd-probe -p auth.info hello && sleep 2 && journalctl -t sd-probe --no-pager'; echo "journal exit code: $?"; container machine rm sd-probe; }
```

Read it like this: `running` or `degraded` from the first line means systemd is the init (`degraded` with a list of failed
units is likely: the documentation's own sample image masks five units; the list says which). A line with `hello` from the
last command means journald takes what `logger` writes, which is what `a2` and `b3` read. Anything else (the machine does not
boot, `systemctl` cannot reach the manager) is the "no" case. Every flag of this command is in the documentation quoted above.
None of it has run.

The consequence for Stage B, in short (the two sections after "Fact 2" say it in full):

- **Yes:** Stage B runs under this tool, in a container machine instead of a container, with the journal the b scripts read
  and the units they install, and the scripts unchanged. What is still to be built is the machine's image, a second driver,
  and the program that answers pledge.
- **No:** Stage B does not run under this tool and stays on the Debian machine by hand. Nothing takes the place of systemd.

### Fact 2: pledge's questions are answered on a terminal

Nothing in pledge takes answers from a file, and nothing will. So tier 2 needs a program that starts `pledge serve` on a
pseudo-terminal, as the person, and types: the helper exists, `crates/p-ermit/src/pty.rs` behind the feature `test-support`
(`Session::spawn`, `read_until(pattern, deadline)`, `type_line`). The driver would be a small Rust program, `stage-b-person`,
that:

- spawns `pledge serve --state-dir ... --socket-dir ...` on a pty and waits for `pledge: serving.`;
- then follows a script of (wait for this text, type this line) pairs given by its caller: `y` for each of the three
  `keys create`, `y` for the new agent, `y` and `y` for `test_peak`, `n` for the declined one, and for the long call a wait
  of the 60 seconds b3 asks for before `y`;
- waits for the question itself each time (`read_until`), never a fixed time, and fails with what the terminal showed if a
  question does not come;
- writes everything the terminal showed to a log, and ends pledge at the end.

It has to live in the workspace (it depends on p-ermit with `test-support`): a test target or an example of p-robe or p-ermit,
not a file under `ci/linux/`. **That is a change outside this directory and is the owner's to place.** The b scripts print
their instructions for a person ("In pledge's terminal answer: y") and wait for him; they would run unchanged, with the driver
as the person. What must be decided with the scripts' author: how the driver knows which question belongs to which step of b3
(by the text pledge shows, which is what a person goes by).

### If systemd works in a machine

- A second image, `Containerfile.machine` (not written): the tier 1 packages plus `systemd systemd-sysv dbus`, without
  rsyslog (a2 and b3 then read the journal, as on the owner's Debian machine), and its own `/etc/machine/create-user.sh`
  so that first boot makes `builder` and nothing else (the documented hook; by default the tool makes an account like the
  Mac user's).
- A second driver beside `run.sh`, same shape and the same `lib.sh`: `container machine create --name N --home-mount none
  --cpus C --memory M IMAGE`, steps through `container machine run -n N --root -- sh /ci/inside/step.sh ...`, the same result
  line, `container machine rm N` at the end.
- Open, to be tried in the first run: how files get in and out. `container cp` is documented for containers, not for machines.
  The fallback is the standard streams (`container machine run -n N --root -i -- sh -c 'cat > /ci/in.tar' < in.tar`), which
  needs `-i` to carry bytes unchanged; and whether a volume can be attached to a machine (no such flag is documented), which
  decides where 17 GB of `target/` go.
- Steps: everything of tier 1 (with the journal in place of rsyslog, so a2 reads `journalctl -t probe`), then `b1`, the
  driver (pledge and the three keys), `b2`, `b3` with the driver answering, `undo-b`, `undo`.
- The unit hardening drop-ins (`ProtectSystem`, `PrivateTmp`) need mount namespaces; in a virtual machine with its own
  kernel they should work, and a run would say.

### If it does not

- Second try, one more command to write then: systemd as the first process of an ordinary container (`container run --detach
  --cap-add ALL IMAGE /lib/systemd/systemd`; `--cap-add ALL` is documented, whether systemd gets the cgroup tree it needs is
  not).
- If neither works, Stage B cannot run under this tool, and it is not replaced by something that looks like it: no unit
  started by hand with `su`, no file read where the script reads the journal. Stage B then stays on the Debian machine, by
  hand, and what tier 2 can still take over is only the person's part: the pty driver, which removes the two terminals from
  the runbook wherever it is run. A full virtual machine by another tool (none is installed) would be the owner's decision.

## The test part of the release, in the guest

`ci/linux/overlay-run.sh` runs what the release's container runs to test a commit, in the Linux guest, without a container
tool (none can be installed there: it needs root, which no agent has). It exists because tests that were green in the guest
and red on GitHub cost the operator a run on the Mac each time. Run it, and have it green, before a release candidate is
offered.

```
sh ci/linux/overlay-run.sh                       # HEAD of this checkout, once, on 4 CPUs (GitHub's runner has 4)
sh ci/linux/overlay-run.sh --cpus 2 --times 3    # three runs in a row, on 2 CPUs
sh ci/linux/overlay-run.sh COMMIT                # any commit of this checkout
sh ci/linux/overlay-run.sh --candidate           # one run of the tests on 2 busy CPUs: at a release candidate
sh ci/linux/overlay-run.sh --summarize LOG       # the verdict of a log again
sh ci/linux/overlay-run.sh --help
```

It needs `unshare`, `setpriv`, `taskset`, `pivot_root`, `ip`, `cc`, `git`, a Rust toolchain and a crate registry in the home of
the account that runs it (`~/.rustup`, `~/.cargo`: the run builds offline from that registry), and a `restic` (on the `PATH`,
or `--restic FILE`; the image has Debian's). Exit code 0 only if every run was green; 1 if a run was red; 2 if it could not start
(a `STOP:` line says why). The log is `~/.cache/procession-overlay-run/logs/overlay-run.<commit>.<n>cpu.<time>.log`
(`--state DIR` moves the whole directory; it must not be a RAM disk). Its last line, and the last line of the output, is
`RESULT green: ...`, or `RESULT red: ...` with every test that failed, its binary, and in how many of the runs.

### What a run does

For each run, in a new directory under the state directory that is removed when the run ends (or is ended by HUP, INT or TERM;
after a SIGKILL `rm -rf` the `run.*` directory):

1. The commit is made a git bundle, as the workflow's step makes one (`git bundle create ... HEAD`), from a repository of its own
   that borrows the checkout's objects: nothing in the checkout changes, and any commit can be named.
2. A user namespace that maps the account to uid and gid 1000 (`builder`), with mount, pid, net, uts and ipc namespaces. In
   it: an overlayfs as the root, whose upper layer is on the guest's disk (docker's overlay2 is on the runner's disk), the guest's
   `/usr` and `/etc` read-only below it, the toolchain at `/opt/rust`, the registry as `/work/cargo-home` (an overlay of the
   account's `~/.cargo`, written never), `/proc`, `/dev` (null, zero, full, random, urandom, tty, a devpts of its own, `/dev/shm`),
   `/sys`, the bundle and the script under `/ci`; then `pivot_root`.
3. Every capability is dropped by the exec of the next program, and the run is pinned with `taskset` to the CPUs it was given
   (the highest numbered ones this process may use, unless `--cpu-list`): `nproc` and Rust's `available_parallelism` say N.
4. The builder part runs there with the environment `su - builder` gives (`HOME=/home/builder`, `PATH` of the image, `RUSTUP_HOME`,
   `CARGO_HOME`) and nothing of the agent's session: no `TMPDIR` (so `/tmp`, a new directory of the overlay), no `/tmp/claude`, no
   other variable. `umask 002`: `su -` runs `pam_umask`, and Debian gives an account whose own group has its name a
   group-writable umask. It clones the bundle into `/work/procession` as `build-in-container.sh` does (init, verify, fetch,
   checkout, the clone must have no changed file), prints the open-file limits as that script prints them, and runs the two test
   commands of that script, in its order: the workspace tests, then the engine's. Both run, also after a red first one, so
   that a log shows every failure of a run. Not run: `cargo fetch` and `wheel.sh --fetch` (they need the network), `package.sh`, `wheel.sh`.

The two cargo commands in `overlay-run.sh` are the same text as in `ci/package/build-in-container.sh`; the check
`overlay_run_runs_the_test_commands_of_build_in_container_in_its_order` in `ci/linux/tests/run-tests.sh` holds them together.
Neither the full sweep (`ci/sweep/sweep.sh`) nor the landing check runs it: a release candidate runs it once (`--candidate`, below).

### Repeats on busy CPUs

A test that waits on the clock fails once in many runs, and only where the machine is slow. Runs with idle CPUs beside them
do not find it: eight such runs of one commit were green, and the same commit failed on GitHub's runner. Since the decision
of 2026-12-15 (below), such a fault is mended by its cause and kept out by the check of how tests wait, and the candidate
does not repeat; the repeats stay as a tool for measuring the rate of a fault that is known.

```
sh ci/linux/overlay-run.sh --candidate                             # --cpus 2 --repeat 1 --jobs 1 --load 1
sh ci/linux/overlay-run.sh --repeat 10 --cpus 4 --jobs 2 --load 1  # 10 repeats on 4 CPUs, for a rate
```

`--repeat N` builds the test programs once, in a root of its own (`cargo test --no-run` with the features of each of the two
commands), and then runs the two test commands N times. `--jobs J` spreads the repeats over J roots at once. Each of them sees
the build's files below its own layer, with the times cargo compares, so cargo finds everything fresh, links the programs of the
feature set it is asked for into `target/debug` again and runs them; nothing compiles. Each root has CPUs of its own (J times
`--cpus` in all), its own network and process table, and only one build runs. Before each repeat the processes the one before
left are ended (the log names them) and `/tmp` and the home of the root are emptied, as the container's one run finds them.
A red repeat does not end the series, and a test command that does not end is ended after `--step-limit` seconds.

`--load K` models a runner whose neighbours take its time: K busy loops pinned to every CPU of the roots, so that with
`--load 1` a test gets about half of a CPU, and one writer that has 64 MiB written through to the disk of the state directory
about once a second. The script starts and ends both; each also ends by itself when the script is gone.

The verdict has one line `FAILED binary test: in K of N: file:line: message` for every test that failed, with the first panic
of its first failure, then the `RESULT` line. With `--candidate` the line before it is
`the_release_test_set_stays_green_as_a_fresh_account_on_two_busy_cpus: PASS` or `FAIL`.

**The condition of a release candidate.** `--candidate` is green on the commit that is to be tagged: one run, on 2 CPUs
with one busy loop on each. It is the only place the test part runs as a fresh account on an overlay root; the full sweep
and the landing check do not run it. It needs some 30 GB of free disk. It takes the build (some 2 minutes) and one pass of
the two test commands on 2 busy CPUs (about 9 minutes in the series of 2026-12-14, 4 roots at once); that is about 11
minutes in all (an estimate from those two figures, not a run of the one-run form). It runs longer than one foreground call
of an agent may: start it in the background and wait for it in calls of under 600 s.

**Decision of 2026-12-15 (the operator).** At a candidate the run as a fresh account happens once instead of 20 times, and
the full check no longer runs it. It follows the decision of 2026-12-11 linked below: a test whose result depends on the machine's speed is mended by its cause, not by repetitions, and the check of how tests wait enforces the cause at every landing.
What it replaces, as measured: the step `overlay-run` of the full sweep took 361 s of that sweep's 829 s (commit ee6f3e2,
2026-12-15, load on the 12 CPUs of the guest about 21), and ran the same 2559 tests again as a fresh account; the 20
repeats of `--candidate` took about 40 minutes (2026-12-14, 19:57 to 20:38). In that record the repeats found no defect of
the product.

**What a green run does not show.** One green run says little about a rate: a fault that shows in 1 run of 10 passes it most
of the time. The 20 repeats did not show every such fault either: they were green 20 of 20 on a commit that had just failed on GitHub's
runner, because that fault needed a writer held up for tens of milliseconds between two steps of one write. Such a fault is found by reading the
test, or by holding up one side of it on purpose. Nor does the run show what is listed below under what only GitHub's runner
shows: docker's limits, the runner's kernel and disk.

On a red run the test is mended by its cause, never by a longer limit:
[a test waits for an event or moves its own clock](../../doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md).
`--candidate` also runs `ci/sweep/waits.py --candidate` on the commit before anything is built, and is red where a wait
is unlisted or a file is still to be mended.

### What this run shows, and what only GitHub's runner shows

It shows what depends on: the file system being an overlayfs (the root, `/tmp`, the checkout and its `target`, the home); a new
account that owns nothing of the guest and is no root, with no capability; a home and a temporary directory that are new, with
the container's paths (`/work/procession`, `/tmp`, `/home/builder`: the length of a socket path is the container's); the umask of
that account; no environment of the agent's session; the number of CPUs (scheduling, the number of test threads and cargo's jobs);
no network but the loopback (a test that wants more fails as in the container; no port is shared with another builder's
tests); a process table of its own (`pgrep -f` and `pkill -f` see the run's processes only); a host name; `/dev/pts` and
`/dev/shm`; the commands, their order and their switches.

It does **not** show, and only GitHub's runner shows, or a person on the Mac:

- docker's seccomp and AppArmor profiles, its capability bounding set, cgroup limits (memory, processes), the masked paths of
  `/proc`, a read-only `/sys`, the runner's kernel (Ubuntu 24.04's, not the guest's 6.17), its file system under docker's
  overlay2 (it has no `userxattr`, and its upper layer is on the runner's disk), the runner's disk and CPU: the number of CPUs
  is the runner's, their speed and the load of other builders on the guest's are not, so a test that fails only when slow may
  pass here and fail there.
- The image's packages. This run takes nothing of the guest's `/usr/local` (the image has nothing of its own there; the
  guest has `gc`, `bd` and `dolt`, so that p-orter's city test would run here and is skipped there), and takes the guest's own Debian 13 (its `ssh`, `ssh-keygen`, `sshd`, `node`, `python3`, `git`,
  `gcc`) with a restic copied in; the image is Debian trixie of the day it was built, with `sudo`, `rsyslog` and whatever its
  `apt-get` took then, and builds the toolchain with rustup at the version of `ci/linux/run.sh`; the guest's is the one in
  `~/.rustup`. A program the guest has and the image has not (or the other way: `sudo`, `visudo`, `rsyslogd` are not in the
  guest) can change what a test does; a `SKIPPED` line in the log says where.
- Accounts other than one. The namespace maps one account, so the guest's system files, which are root's, read as owned by
  `nobody` there. They cannot be given back as root's without root. `overlay-idshim.c` is loaded into every program of the run
  by `/etc/ld.so.preload`: it makes what a stat call reports as owner and group 65534 (and the root directory) read as root, and
  nothing else, so that the tests that want a system program owned by root and not writable by others (p-act's trust of
  `ssh-keygen`, a program of p-ledge's `key_holder`) run. The consequences: there is no uid 0 and no `su`, `sudo` or `chown`; `/usr` and `/etc` refuse
  a write with a read-only file system, not "permission denied"; `id` has a group `nogroup` (the guest's group of the account,
  which the namespace cannot drop); `/etc/passwd` and `/etc/group` are files of the account's, with `builder` added; a setuid
  program does not gain a privilege. A test that looks for exactly these shows a difference that the container does not have.
- A network (the container has an interface, and fetches the crates first: here the registry of the account's home is read,
  offline, so a crate that `Cargo.lock` wants and the registry lacks stops the run before the first test, which the container
  does not do), `package.sh` and the wheel.
- The open-file limits of docker on the runner: the log prints the guest's (`open files: soft ..., hard ...`), and the log of
  the workflow's step prints the runner's; they differ, and a program that reads the limit to close all its descriptors takes
  the time that number says.

### What it found, and how long it takes

Measured on the guest (x86_64, Debian 13, kernel 6.17, other builders running beside it), the process pinned to 4 or to 2 of
its 12 CPUs, on agent/main at 922c503:

| CPUs | runs | result | workspace tests, with the build | engine tests | one run, whole |
|---|---|---|---|---|---|
| 4 | 5 | 5 green | 320 to 337 s | 101 to 103 s | 422 to 439 s |
| 2 | 3 | 3 green | 458 to 474 s | 167 to 171 s | 630 to 645 s |

Every run passed 2526 tests and printed 3 `SKIPPED` lines (no ethtool captures for p-rover's `ethtool_captures` test; two tests of
p-usher that need CAP_SYS_NICE, which the container's `builder` has not either). No test failed in any of the 8 runs, so
there is no failure to list by name and rate. A run needs about 20 GB of disk while it runs, and none after.

That a green run means something is shown by the other direction. Before the commit that mended the waits of preserve's schedule
test (922c503), the same script is red with `preserve serve::daemon::tests::the_schedule_starts_what_is_due_and_leaves_a_fresh_pair_alone`
failing in the workspace step and again in the engine step: at 40df2c1 on 2 CPUs (1 run of 1), and at be5a708 on 4 CPUs (2 runs
of 2). Exit code 1 each time.

What the first versions of the script found were faults of the model, not of the tests, and are the reason for some of its
parts: a root directory with the mode 0775 (a user's umask) that p-act's trust of `ssh-keygen` refused, which is why the
directories are made under umask 022; and, with one account mapped, every system file read as owned by `nobody`, which made
about 450 tests fail on the same refusal, which is why `overlay-idshim.c` exists.

## Files

- `run.sh`: the driver on the Mac. `lib.sh`: its helpers (result line, names, the record of steps, the bundle, the cache's
  key and lock, the limits, the free space).
- `Containerfile`: the image. It holds the environment only: no source, no crates, none of the scripts below.
- `inside/step.sh` (the result line and the step's limit), `inside/common.sh` (names, the strict switches, the package
  step's fresh target), `inside/prepare.sh`, `inside/cache.sh` (the cache made ready), `inside/facts.sh`,
  `inside/clone-bundle.sh` (a fresh clone), `inside/move-checkout.sh` (the kept checkout moved to the commit),
  `inside/user-step.sh` (fetch, tests, clippy, guard), `inside/root-step.sh` (the two root checks, their undos, syslog,
  `usher-linux-rt`, `admin-root`, package, collect).
- `overlay-run.sh`, `overlay-idshim.c`: the release's test part in the guest, no container tool ("The test part of the release,
  in the guest").
- `ci/linux/tests/run-tests.sh`: what can be tested without the tool; `ci/linux/tests/fake-container.sh`: a stand-in for the tool, for those tests.
  They run on a Mac and on Linux. `ci/sweep/sweep.sh` runs `run-tests.sh` whole (its step `ci-linux-tests`): in the full
  sweep, and with `--since` where a file under `ci/linux` or `ci/package` other than a `.md` changed. On Linux the script
  also stands in for `uname -s` and `sysctl`, because `run.sh` stops on anything but a Mac; so a run there shows nothing of
  macOS's own tools. All 490 checks passed on Debian 13 (x86_64) on 2026-12-07, in 15 s; not run on a Mac since that change.

All scripts are POSIX sh and are started with `sh` (none needs its executable bit).

The `Containerfile` is also the build environment of the release workflow (`.github/workflows/release.yml`): in its dry run,
which a push to `agent/candidate` starts, the job `build-x86_64-linux` has docker build it on GitHub's x86_64 runner with the
Rust version of `run.sh` (`RUST=`), and `ci/package/build-in-container.sh` tests and packages the release's Linux files in it
(`ci/package/README.md`, "From the candidate to the release"). The tag's run builds nothing and publishes what that job made.
So a change to the `Containerfile` changes the next release's Linux binaries as well as this test run, and a change to
`RUST=` changes both archives of a release (the Mac job of the dry run reads it too).

## What the first runs showed

The owner's run of 2026-11-20 at 807ccc2 (Rust 1.97.0, kernel 6.18.15, aarch64, about 19 minutes): every step PASS except
the three test runs, each failing in p-lace only, for three different reasons. None of them is changed silently here.

1. **node was not in the image.** `the_script_does_what_the_pages_expect_of_it` (app_js) and `the_script_is_valid_javascript`
   (ui) said "SKIPPED: node is not installed" and failed in strict mode. Now in the image (`nodejs`).
2. **`/tmp/claude` does not exist in the container, and `crates/p-lace/tests/socket.rs` has no other place.** Six tests said
   "SKIPPED: cannot make a directory under /tmp/claude" and failed in strict mode. The other crates fall back to the system's
   temporary directory when `/tmp/claude` is not there (p-act `PACT_TEST_DIR`, p-age `PAGE_TEST_DIR`); p-lace's socket tests
   name `/tmp/claude` alone. **Not added here:** making that directory in `prepare` would hide that these tests cannot run on
   any Linux host that is not this sandbox. It is one line (`install -d -o builder -g builder -m 0700 /tmp/claude`) if the
   decision is that the container should have it; the other way is a fallback in the test, as its neighbours have.
3. **A test of the workspace that fails on Debian for a reason of its own:** `reserve_and_release_on_a_host_run_the_helper_through_sudo`
   (`crates/p-lace/tests/host_cmd.rs`). Its stand-in for sudo is a `#!/bin/sh` script that records its arguments with
   `echo "$@"`, and the first argument is `-n`. Debian's sh (dash) takes that `-n` as echo's own option: no `-n` in the line
   and no newline, so the log is one line where the test expects two. macOS's sh prints `-n ...` and a newline. `printf '%s\n'
   "$*"` in that script would say the same on both. This is in `crates/`, not mine to change.

So with node in the image, the test steps will still fail until 2 and 3 are decided. The only `SKIPPED` left as a warning
was p-rover's `ethtool_captures`.

## What has run, and what never has

Run by the owner on 2026-11-20 with the real tool (three runs, the last at 807ccc2): the image build, the volume and the
container, the copy in and out, the clone, the fetch, the three test runs (failing as above), `clippy`, `pact-guard`,
`admin-check` and its undo, `syslog`, Stage A a1 to a3 and its undo, `collect`, `cleanup`. All of that was the state before
node and `clippy-sets` were added.

Run by the owner until 2026-11-27 (runs JDWUJ3 and NrR6VZ among them): the image with `nodejs`, `clippy-sets`,
`probe-test-verbs`, `player-service`, `reserve-engine` (once 91m 40s of build, once stalled; the reason for the step limits),
and the Ctrl-C path of that time, which failed in the tool.

Never run with the real tool (written 2026-11-28, tested only against the stand-in, `ci/linux/tests/run-tests.sh`): the build cache
(`volume list`, `volume create --label`, a volume mounted by a second container after the first was deleted, `cache.sh` and
`move-checkout.sh` on Debian, the profile file `ci-target.sh`, what cargo rebuilds in a warm run), the lock against
`container list --all --quiet`, the step limits (the stop inside reads `/proc`, which the Mac has not; on the Mac only the
command itself was stopped in the tests), the backstop and `step.sh --stop`, `--full`, `--drop-cache`, the free-space checks
against the real store, the default `--cpus` (`sysctl -n hw.ncpu`), the interrupt handling, and the step `package` (with its
new target). Also never: `--rust 1.91.0`; the step `usher-linux-rt` (whether the tool gives root CAP_SYS_NICE, and so whether
it passes or is SKIP); everything of tier 2. The list below is the one written before the first run and is kept as it was.

## NEVER RUN (as written before the first run)

Run here (a Mac, in a sandbox where `container` answers "Operation not permitted"): `sh ci/linux/tests/run-tests.sh`,
452 checks at the time of the last change (2026-11-28), all passed; the three durable checks are its sections
`cache_is_never_shared_between_keys`, `cache_is_mounted_by_one_container_at_a_time` and
`release_binaries_never_come_from_the_cache`. That covers: `sh -n` on every script; the helpers of `lib.sh`; `inside/step.sh`;
`inside/clone-bundle.sh` with bundles made from a checkout and from a linked work tree (macOS git); and the flow of `run.sh`
against `ci/linux/tests/fake-container.sh`, which runs no container (order of steps, what a failure stops, exit codes, the result file
with its commands, deletion, `--keep`, `--only`, the refusals, and that the checkout is unchanged afterwards).

Everything else has never been executed:

- Every `container` command: `system status`, `build`, `image inspect`, `volume create` and `delete`, `run`, `cp` in both
  directions, `exec`, `delete`. Their flags were read in the documentation; none was tried.
- The `Containerfile`: never built. Unknown until then: whether every package name exists in trixie for arm64, whether
  `openssh-server` or `rsyslog` pull in or need something that fails without systemd, whether rustup installs as written.
- Everything in `inside/` on Linux: `prepare.sh`, `facts.sh`, `user-step.sh`, `root-step.sh` have only passed `sh -n`.
  (`clone-bundle.sh` and `step.sh` ran on macOS only, with macOS's sh and git, not Debian's dash.)
- `su - builder -c` finding cargo through `/etc/profile.d/ci-rust.sh`; rustup's proxies with a read-only `RUSTUP_HOME`.
- `cargo fetch --locked` inside, and with it the assumption that the container has network.
- The workspace's tests on arm64 Linux, under any umask, strict or not. They have only ever run on macOS and on x86-64 Debian.
- Whether the strict switches pass in this container: a pseudo-terminal (`/dev/ptmx`), a TCP port on 127.0.0.1, a test's own
  `sshd` as `builder`, non-UTF-8 file names on the volume's file system, SO_PEERCRED and SO_PEERGROUPS on the tool's kernel.
- `rsyslogd` in a container without systemd, and the proof that an `auth.info` line reaches `/var/log/auth.log`.
- `check-administrators.sh` and its undo (the script's own header says it has never run anywhere), and Stage A (`a1`, `a2`,
  `a3`, `undo.sh`) in a container: `sudo` and `visudo` there, `useradd`, a program run from `/run`, the capabilities the tool
  gives root (documented list: no `CAP_SYS_ADMIN`).
- The leftover checks after the two undos.
- `--only` against a real kept container: copying the scripts over the ones that are there, and a step run a second time.
- The command lines in `RESULT.txt` typed by hand in a container (they are written by the steps; none was pasted anywhere).
- The size and behaviour of the work volume (60g; whether it is sparse; whether programs on it run).
- `run.sh`'s default for `--cpus` (`sysctl -n hw.ncpu`; the sandbox denies it, the tests give `--cpus`), and its path when
  the run is cut short (Ctrl-C: the trap that deletes the container and the volume).
- How long a run takes.
- Everything of tier 2, the command under "Fact 1" included.
