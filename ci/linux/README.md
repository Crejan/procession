# The Linux test run, on the Mac

*Runbook.*

One command, a fresh Linux each time, one result:

```
sh ci/linux/run.sh                 # tests the commit of the checkout this script lies in
sh ci/linux/run.sh /path/CHECKOUT  # or of another checkout
sh ci/linux/run.sh --help
```

It needs Apple's `container` tool with its services started (`container system start`), and network (see "Network").
Exit code 0 only if every step passed; 1 if a step failed or was not run; 2 if it could not start (a `STOP:` line says why).
The result is `RESULT.txt` in the result directory (default: a new directory under `$TMPDIR`, printed in the first line;
`--out DIR` to choose): PASS, SKIP or FAIL per step, the commit, the image, kernel and architecture, and every log whole. The logs
are also files in `logs/`.

It was written where the tool answers "Operation not permitted". The owner has since run it (2026-11-20, three runs; see
"What has run, and what never has" at the end). What was added after those runs has not run.

## What a run does

| Step | Who | What |
|---|---|---|
| `image` | Mac | `container build` from `Containerfile`: Debian 13 (trixie), Rust by rustup in one named version, the tools |
| `start` | Mac | a work volume (`--work-size`, default 60g) and a fresh container (`--cpus`, `--memory`) |
| `copy-in`, `unpack` | Mac, root | the commit as a git bundle and the scripts of `inside/`, one tar file, copied in and unpacked |
| `prepare` | root | checks the image tool by tool, clones the commit as the user `builder`, writes kernel, architecture and versions |
| `fetch` | builder | `cargo fetch --locked`: the only step inside that uses the network |
| `test-umask-022`, `-002`, `-077` | builder | `cargo test --workspace --offline --no-fail-fast -- --show-output` under that umask, every strict switch set |
| `clippy` | builder | `cargo clippy --workspace --all-targets --offline -- -D warnings`: the workspace as one build, features unified |
| `clippy-sets` | builder | `sh crates/p-act/proposals/clippy-sets.sh`, unchanged: clippy for each feature set of `ci/clippy-sets.txt` on its own |
| `pact-guard` | builder | `cargo test -p p-act --offline --features pact-tls,toml,guard-preserve-order -- --show-output`, strict switches set |
| `probe-test-verbs` | builder | `cargo test -p p-robe --offline --features test-verbs --no-fail-fast -- --show-output`, strict switches set: the test targets that `cargo test --workspace` does not build |
| `player-service` | builder | `cargo test -p p-layer --offline --features service-tests --no-fail-fast -- --show-output`, strict switches set: `player service` and its tests, behind a feature that `cargo test --workspace` does not turn on |
| `reserve-engine` | builder | `cargo test -p p-reserve-core -p p-reserve --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output`, strict switches set: the repository engine on `rustic_core` and its tests (repositories written by `rustic_core` and by the image's `restic`; `preserve snapshots`, `ls` and `restore` as processes), behind features that `cargo test --workspace` does not turn on |
| `admin-check` | root | `crates/p-age/proposals/admin-group-check/check-administrators.sh CHECKOUT`, unchanged |
| `admin-undo` | root | its `undo-administrators.sh`, then a look for leftovers (accounts, group, directories) |
| `syslog` | root | starts `rsyslogd` and proves that an `auth.info` line written with `logger` reaches a file `a2` reads |
| `stage-a1`, `-a2`, `-a3` | root | `crates/p-robe/proposals/stage1/a1-prepare.sh CHECKOUT`, `a2-check-rule.sh`, `a3-run-cross.sh CHECKOUT`, unchanged |
| `stage-a-undo` | root | its `undo.sh`, then a look for leftovers |
| `usher-linux-rt` | root | `cargo test -p p-usher --offline --test linux_rt -- --show-output` as root (SCHED_FIFO threads, CAP_SYS_NICE), strict switches set (not `PUSHER_TESTS_STRICT`), its own target directory `/work/target-root`; SKIP if a test skipped itself |
| `package` | builder, root | only with `--package`: `sh ci/package/package.sh --offline --out /work/package`, then the archive and its `SHA256SUMS` copied to where `collect` packs them (`out/package/`) |
| `collect`, `copy-out` | root, Mac | what the container holds for the result (facts, a2's own logs, probe's audit lines, the syslog files), printed and packed, the packed file copied out |
| `cleanup` | Mac | the container and the volume deleted (`--keep` leaves them and prints how to enter and delete) |

What depends on what: nothing inside runs unless `image` to `fetch` passed. After that each of the test runs, clippy, the guard
and the administrators' check runs whatever the others said. `a1` runs only after `syslog` passed, `a2` only after `a1`, `a3`
only after `a2` (the runbook's rule: no script after one that did not end well). An undo runs whenever its check was started.
A step that was not run is `NOT-RUN` and counts as not passed. `usher-linux-rt` runs after every step that builds as `builder`,
because as root it shares their `CARGO_HOME`.

`package` is not part of a run unless `--package` is given; then it runs after every test step, and its failure fails
the run like any other step. The archive comes back inside `results.tar`: `tar -xf DIR/results.tar -C DIR out/package`.
In a kept container, `--only package` makes it again and `container cp NAME:/ci/out/package/FILE DIR/` fetches a file
(the step's log lists the names). The archive is for the container's architecture, aarch64 (`ci/package/README.md`).
The step has never run.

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
sh ci/linux/run.sh --keep                                     # the container and the volume stay; their name is printed
sh ci/linux/run.sh --only stage-a2 --container NAME           # that one step again, in the kept container
container exec --interactive --tty NAME bash                  # or go in and type the command from RESULT.txt
container delete --force NAME && container volume delete NAME # when done
```

`--only` copies the scripts of `inside/` in afresh first, so a corrected script is the one that runs. It builds, starts and
deletes nothing, applies no "this step depends on that one", and writes its own result directory, whose `RESULT.txt` says at
the top that it is one step and not a run. What it does not do: bring a new commit in. The checkout inside stays the commit of
the kept run; a correction to the workspace's own scripts (a1, check-administrators) needs a new run. Three steps cannot
simply be repeated: `prepare` stops when the checkout is there already, and `admin-check` and `stage-a1` stop on their own
leftovers until their undo step (`--only admin-undo`, `--only stage-a-undo`) has run.

## The checkout goes in as a commit

`git bundle create ... HEAD` on the Mac (the checkout is only read), cloned inside as `builder`. So:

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
it would fail the run for a reason that has nothing to do with the commit. The cost of the choice: every run downloads the
crates again, and there is no run without network. Assumed and not verified: that a container has outbound network through the
Mac's connection (the tool's documented examples pull and serve over it).

## The strict switches

Set in `inside/common.sh` (`STRICT_ENV`), for the three test runs, the guard, `probe-test-verbs`, `player-service`, `reserve-engine` and `usher-linux-rt`. With a switch set, a test that would print
`SKIPPED` and pass fails instead.

| Switch | What it guards |
|---|---|
| `PACT_REQUIRE_TCP=1` | `crates/p-act/src/pact/http.rs`: binding a TCP port (the http and https tests). `crates/p-act/tests/pact_cli.rs`: binding a Unix socket (`pact serve`). `crates/p-ermit/src/peer.rs`: binding a Unix socket (the kernel's list of a peer's groups, SO_PEERGROUPS) |
| `P_ERMIT_REQUIRE_PTY=1` | `crates/p-ermit/src/pty.rs`: opening a pseudo-terminal (and every test of another crate that goes through it) |
| `PLEDGE_REQUIRE_SSHD=1` | `crates/p-ledge/tests/real_programs.rs`: the login with the real `ssh` through pledge to a local `sshd`. Needs a TCP port, `/usr/sbin/sshd` (hence `openssh-server` in the image; it is never started as a service) and `$USER` |
| `PRESERVE_TESTS_STRICT=1` | `crates/p-reserve/tests/repo.rs`: file names that are not UTF-8. `crates/p-reserve-core/tests/engine.rs`: the `restic` binary, and file names that are not UTF-8. Both behind the engine's features, in the step `reserve-engine` |
| `PLACE_TESTS_STRICT=1` | `crates/p-lace/tests/identity.rs`: peer credentials (SO_PEERCRED) are supported, and the running uid has an account |
| `PLAYER_TESTS_STRICT=1` | `crates/p-layer/tests/daemon.rs`: binding a Unix socket (the daemon on a real socket, the peer's identity). Also `crates/p-layer/tests/service.rs` behind the feature `service-tests`, in the step `player-service` |
| `PUSHER_TESTS_STRICT=1` | `crates/p-usher/tests/linux_rt.rs`: CAP_SYS_NICE and two online CPUs. **Not in `STRICT_ENV`**: the test runs as `builder` have no CAP_SYS_NICE and would fail, and `usher-linux-rt` records a skip as `SKIP` instead |

**There is no one variable for all crates.** Each crate reads its own, and only its own: p-lace reads `PLACE_TESTS_STRICT`
and nothing else (not `PACT_REQUIRE_TCP`, although some of its skips are about binding a socket); p-act and p-ermit's
socket tests read `PACT_REQUIRE_TCP`; p-ermit's pty tests `P_ERMIT_REQUIRE_PTY`; p-ledge `PLEDGE_REQUIRE_SSHD`; p-reserve and
p-reserve-core `PRESERVE_TESTS_STRICT`; p-layer `PLAYER_TESTS_STRICT`; p-usher `PUSHER_TESTS_STRICT`. The semantics differ too: the two `REQUIRE` variables of p-act and p-ermit count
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
| `container volume create -s 60g NAME` | `-s`: "size ... with optional K, M, G, T, or P suffix" | a small letter (`60g`): the reference's own example writes `size=10g` |
| `container run --detach --init --name N --cpus C --memory M --volume NAME:/work T sleep infinity` | every flag; `--init`: "an init process ... that forwards signals and reaps processes"; `-v myvolume:/path`; defaults 4 CPUs and 1 GiB (how-to) | that the volume is mounted so that programs on it can run and root can give directories to `builder`: `prepare` proves both or stops |
| `container cp FILE N:/ci/` and `container cp N:/ci/results.tar DIR/` | both directions, in exactly this form, in the reference's examples; "the container must be running" | owner and mode of the copy. `unpack` lists `/ci` first, and unpacks with `--no-same-owner` |
| `container exec N COMMAND ARG...` | the usage line | **that the command's exit code is passed through: not relied on**, see the result line above. That root is the user when no `--user` is given (the image names none): every script of `inside/` that needs root checks `id -u` and stops otherwise |
| `container delete --force N`, `container volume delete NAME` | both; "volumes in use by containers cannot be deleted", hence the order | |
| `container exec --interactive --tty N bash` (printed for `--keep`) | the flags | |

Not from the tool's documentation, and from memory: the names of the Debian packages, the options of `rustup-init`
(`-y --no-modify-path --profile minimal --default-toolchain --component`), that Debian's default `rsyslog.conf` writes
`auth.*` to `/var/log/auth.log`, and that `su -` reads `/etc/profile.d`. Each is checked by a step that says what is wrong
(`image` fails; `prepare` names the missing tool or says that cargo is not on the builder's PATH; `syslog` says that the line
did not arrive and lists `/var/log`).

Why a volume: the size of a container's root file system is not in the documentation, and the Mac's `target/` of this
workspace was 17 GB. A volume has a documented size. The checkout, `CARGO_HOME` and `target/` are on it.

## Choices that are the owner's

1. **The Rust version.** Default 1.97.0 (what his Mac has); `--rust 1.91.0` gives the lowest supported one. Clippy with
   `-D warnings` depends on the version. One image per version (the image's name carries it and a checksum of the Containerfile).
2. **Network** on every run (above), or a copy of his registry cache instead.
3. **Where results go.** Default: a new directory under `$TMPDIR` per run; nothing removes old ones.
4. **Time.** Not measured, cannot be here. Three workspace test runs, clippy, the guard and the builds of the root checks, on an empty `target/`:
   expect tens of minutes. No time limit is built in; Ctrl-C deletes the container and the volume. Each step's time is on the screen.
5. **A checkout with changes** is refused unless `--head-only` (above). The alternative, testing the changes, would mean
   copying files instead of a commit.
6. **Resources.** Default: all processors, 8g memory, a 60g volume (as large as it is filled, if the tool makes it sparse:
   not verified).
7. **The SKIPPED of `ethtool_captures`** is a warning, not a failure (above).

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

## Files

- `run.sh`: the driver on the Mac. `lib.sh`: its helpers (result line, names, the record of steps, the bundle).
- `Containerfile`: the image. It holds the environment only: no source, no crates, none of the scripts below.
- `inside/step.sh` (the result line), `inside/common.sh` (names, the strict switches), `inside/prepare.sh`,
  `inside/facts.sh`, `inside/clone-bundle.sh`, `inside/user-step.sh` (fetch, tests, clippy, guard), `inside/root-step.sh`
  (the two root checks, their undos, syslog, `usher-linux-rt`, collect).
- `ci/linux/tests/run-tests.sh`: what can be tested without the tool; `ci/linux/tests/fake-container.sh`: a stand-in for the tool, for those tests.

All scripts are POSIX sh and are started with `sh` (none needs its executable bit).

The `Containerfile` is also the build environment of the release workflow (`.github/workflows/release.yml`): on GitHub's
x86_64 runner, docker builds it with the Rust version of `run.sh` (`RUST=`), and `ci/package/build-in-container.sh` tests
and packages each release in it (`ci/package/README.md`). So a change to the `Containerfile` changes the next release's
Linux binaries as well as this test run, and a change to `RUST=` changes both archives of a release (the macOS job reads it
too).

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

Not run since those were added, or never: the image with `nodejs` (the package name is Debian's; whether its node is new
enough for `crates/p-lace/tests/app_js_test.js` is not known); the step `clippy-sets`; the step `package` (`--package`); `--only` and `--keep` (unless the owner used them);
`--rust 1.91.0`; the Ctrl-C path; the step `usher-linux-rt` (whether the tool gives root CAP_SYS_NICE, and so whether
it passes or is SKIP); everything of tier 2. The list below is the one written before the first run and is kept
as it was.

## NEVER RUN (as written before the first run)

Run here (a Mac, in a sandbox where `container` answers "Operation not permitted"): `sh ci/linux/tests/run-tests.sh`,
236 checks at the time of the last change, all passed. That covers: `sh -n` on every script; the helpers of `lib.sh`; `inside/step.sh`;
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
