# Packaging the release binaries

*Runbook.*

What is here:

- `package.sh` makes, for the commit of its checkout, one archive of release
  binaries with their units and example settings for the system and the
  architecture it runs on, and a file of digests. Nothing is uploaded and
  nothing is signed. All sections but "Building the Mac archive" and "Signing
  the Mac programs" are about it.
- `wheel.sh` makes the wheel of the Python package `p_ermit` with the
  `maturin` that `maturin.txt` pins ("The wheel").
- `build-in-container.sh` makes the Linux archive and wheel in a fresh
  container ("In the container of `ci/linux`").
- `mac-dry-run.sh` is the Mac half of the release's dry run: on the runner of
  the operator's Mac, for the commit of the run, it compiles, runs the Mac's tests
  with the gate's list and builds the unsigned Mac archive and wheel, once ("The
  Mac half of the dry run").
- `release.sh` is the promotion, the operator's way from the candidate to the
  published release, on their Mac: it takes what the dry run built, checks the
  Mac archive against the digest GitHub recorded for it, has `sign-mac.sh` sign
  it, asks for the tag's name, pushes `main` and the tag and publishes. It
  builds nothing ("From the candidate to the release").
- `build-mac.sh` makes the Mac archive and wheel: with `--dry-run` for
  `mac-dry-run.sh`, with `--compile-only` for its compile, and from a tag by hand,
  the older way that no release uses ("Building the Mac archive").
- `sign-mac.sh` signs the Mac programs of that archive (and the key holder, the
  dialog program and the apps of pledge and preserve in it) and makes their notarized package; `release.sh`
  runs it in the operator's account ("Signing the Mac programs").
- `mac-values.sh` is what the two find themselves, so that no value is typed
  ("The values the Mac scripts find").
- `ci/package/tests/run-tests.sh` with `ci/package/tests/fake-mac-tools.sh`: the
  tests of `build-mac.sh` and `sign-mac.sh`, against stand-ins.
- `ci/package/tests/scripts-test.sh`: the tests of the scripts the package runs
  as root, against a model of the system's tools.
- `ci/package/tests/release-test.sh`: the tests of `release.sh`'s flow and,
  with `workflow-checks.sh`, of the workflow file, against stand-ins;
  `ci/package/tests/mac-dry-run-test.sh`: those of `mac-dry-run.sh`.
- `ci/package/tests/clock-test.sh`: the test of the check that no release build
  can move its clock ("No release build moves its clock"), with the real
  `cargo` on a small workspace.

```
sh ci/package/package.sh                  # the default set of this system
sh ci/package/package.sh player page pact # the binaries named
sh ci/package/package.sh --out DIR --offline
sh ci/package/package.sh --release TAG --team TEAMID --holder-profile PATH   # a Mac release: below
sh ci/package/package.sh --help
```

## Where it runs

On a Linux machine or a Mac of the target architecture, in a checkout of
the commit, with a Rust toolchain (1.91 or later), a C compiler (`ring`,
`libsqlite3-sys` and, for the engine of `preserve`, `aws-lc-sys` and
`zstd-sys` compile C), `git`, `tar`, `gzip` and `sha256sum` or
`shasum`. It does not cross-build: the archive's name carries the system and
the architecture of the machine the script ran on (`uname -s`, `uname -m`).
Build the Linux archive on Debian 13, since the binaries link against that
machine's libc: the archive of a release links the glibc of Debian 13, 2.41,
and is not claimed to run on an older one. A release builds Linux for one
architecture, x86_64: there is no arm64 and no musl archive. On a Mac it needs
Xcode selected as well (`xcodebuild -version` must answer; with only the
Command Line Tools selected the script stops), because `BUILD-INFO` names
it.

A release is built once, in the dry run, and promoted. The workflow
`.github/workflows/release.yml` starts the dry run on a push to
`agent/candidate` (or by `workflow_dispatch` on that ref) and publishes
nothing. Its job `build-x86_64-linux` makes the x86_64 Linux archive in the
image of `ci/linux/Containerfile` with docker, through `build-in-container.sh`
(below), and the wheel of the Python package `p_ermit` with it, tests, attests
both on GitHub's own runner and keeps them as the artifact `x86_64-linux` for 7
days. Its job `build-arm64-darwin` runs on the runner of the operator's Mac,
which holds no credential (`contents: read`, no secret, no `id-token`, no
attestation), and runs `mac-dry-run.sh`: the unsigned arm64 archive and wheel,
kept as the artifact `arm64-darwin` for 7 days. The run of a pushed tag
`release-*` builds nothing: it takes the newest green dry run of the tag's
commit on `agent/candidate` (both jobs green, both artifacts there), verifies
the attestation of the Linux files for this repository, this workflow,
`agent/candidate` and that commit, made on GitHub's own runners, and publishes
them as the release named like the tag. Where there is no such run, or an
artifact has expired, or a file does not verify, it publishes nothing and says
so; a new dry run is the remedy. The Mac archive has no attestation, since a
runner of the operator's would vouch for nothing more than itself:
`release.sh` signs the artifact `arm64-darwin` in the operator's account after
it checked it against the digest GitHub recorded, and publishes it with the
package. The published bytes are the tested ones. Each build runs the workspace
tests (`cargo test --workspace --locked --offline`) before it packages, and the
Linux build runs the repository engine's tests after them, because its
`preserve` has the engine. A red test is reported and the build goes on, on the
Linux build (the end of its log and the summary of the dry run) as on the Mac
(`mac-dry-run.sh`, below); only a red step that the gate's list names turns the
Mac job red, and no test of the Linux build is on the list. The release, its
assets and how a site takes them: `doc/mvp-install.md`, section 4; the Mac
archive and the package: section 2 there.

The container run of `ci/linux` on a Mac is aarch64, so its archive is not
the release's. The workflow in its present form has not run
(`doc/mvp-install.md`, section 15).

On a system that is neither Linux nor darwin the script stops. `--any-os`
is for trying the script itself there; the Linux sets apply and the
archive's name says the system.

## What it refuses

- A checkout with a changed tracked file or an untracked file that is not
  ignored: only a commit is packaged, and an untracked file can end up in a
  build (the embedded assets of p-layer). The default output directory,
  `target/package`, is ignored.
- A binary name that is none of `player`, `page`, `porter`, `pledge`, `pact`,
  `probe`, `prover`, `p-usher`, `place`, `plumber`, `preserve`.
- A binary the system does not take: darwin takes `pledge`, `pact` and
  `preserve` only, so `sh ci/package/package.sh player` on a Mac stops with
  exit code 2.
- On darwin, a Mac whose macOS, Xcode, SDK or deployment target cannot be
  read (`sw_vers`, `xcodebuild -version`, `xcrun`, `rustc --print
  deployment-target`).
- A build in which a package of this workspace has one of the features
  `test-verbs`, `test-support`, `broker-test-support`, `service-tests`,
  `guard-preserve-order`, `testing`, `engine-tests`. It reads the features
  from cargo's own messages of the build, and each binary is built by its
  own cargo call, so that no package's features reach another's build.
  `testing` and `engine-tests` are p-reserve's test features; `testing`
  writes repositories. `engine-rustic` is no test feature and is not
  refused: the Linux `preserve` is built with it.

## What is built

| Binary | Package | Features | Ships with it (from the contrib directory of the crate, or of the crate named) |
|---|---|---|---|
| `player` | p-layer | `service` (`player service`) | `p-layer.service`, `p-layer-hardening.conf`, `p-layer.toml`, `player.json`, `p-layer-agents.service`, `p-layer-agents-hardening.conf`, `p-layer-agents-setup.service`, `p-layer-agents-setup.timer`, `p-layer-agents-setup-hardening.conf`; from p-act `service-broker-form.json` |
| `page` | p-age | default | `page.service`, `page-hardening.conf`, `page.json`, `site.json`, `directory.json` |
| `porter` | p-orter | default | `porter.service`, `porter-setup.service`, `porter-setup.timer`, `porter.json`, `porter.sudoers` |
| `pledge` | p-ledge | default | `config.json` |
| `pact` | p-act | `pact,pact-tls` | |
| `probe` | p-robe | default, so without `test-verbs` | |
| `prover` | p-rover | default | |
| `p-usher` | p-usher | default | `p-usher.service`, `p-usher.toml` |
| `place` | p-lace | default | `p-lace.service`, `p-lace-host.service`, `p-lace-sudoers.example` |
| `plumber` | p-lumber | default | |
| `preserve` | p-reserve | `engine-rustic`, its repository engine, on Linux and darwin | nothing |

The default set per system:

| System | Default | Takes |
|---|---|---|
| linux | `player`, `page`, `porter`, `preserve`: what the guests of the first installation and the city's mail service run, and `preserve` | every binary of the table |
| darwin | `pledge`, `pact`, `preserve`: what the person's Mac runs | the default set only |

The `preserve` of both archives has its engine (`rustic_core`) and opens
a repository; for a `[target.sftp]` a Linux host needs `/usr/bin/ssh` (Debian's
`openssh-client`). The darwin build of the engine, with the C it compiles, has
not run on a Mac yet. The engine's tests are
not in the workspace tests: they are the step `reserve-engine` of `ci/sweep` and
`ci/linux`, and `build-in-container.sh` runs them before it packages the Linux
archive. `build-mac.sh` does not run them: on a Mac they run in the full sweep
(`sh ci/sweep/sweep.sh`), which the hand session at a release candidate runs
(`ci/hand-test/README.md`), where `restic` is on the `PATH`. `package.sh` run on its own runs no
test. Each build is
`cargo build --release --locked -p <package> --bin <binary>`, with
`PROBE_BUILT_FROM` set to the commit, which `probe`, `page --version`,
`player --version` and `pledge --version` report as the commit they were built
from, and with `PLEDGE_RELEASE` set to the release's tag, which
`pledge --version` reports.

**The release's tag** is the one given with `--release TAG`, which must be a
tag of the packaged commit, else the commit's one tag `release-*`. Without one
the archive is of no release and pledge says so. A tag that does not exist or
is of another commit, several tags `release-*` without `--release`, and a tag
that is not `[A-Za-z0-9][A-Za-z0-9._-]{0,63}` (the form a site bundle can
name) stop the script with exit code 2. `build-mac.sh` gives `--release` and
builds in a clone that has the tag. A clone made from a bundle of the commit
alone has no tags (`build-in-container.sh`).

## No release build moves its clock

tokio's feature `test-util` lets a program pause and advance tokio's clock. It
is for tests, as a dev-dependency
([the decision on tests and time](../../doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md),
point 3). `package.sh` refuses it among the normal dependencies of a package it
builds, with the features it builds it with, before the build (exit code 1).
`sh ci/package/package.sh --check-clock` checks every package a release ships,
the wheel's too, and builds nothing: `wheel.sh` runs it before its build, and
the sweep as its step `clock`, in the full set and at every landing that runs
cargo.

It asks `cargo tree -e normal --target all`: what the manifests and
`Cargo.lock` resolve to, for every target at once, so a feature for one system
only is refused on all. It does not see:

- a clock that product code moves by itself, or one another dependency offers;
- tokio's code under another package's name;
- a build these scripts do not make (`cargo build` by hand).

## The pledge of a Mac release

On darwin with a release (`--release`, or the commit's one tag `release-*`), a
`pledge` in the set is built for the package: it has the key holder's
identifier and the dialog program's path built in (`PLEDGE_PACKAGE_HOLDER_ID`
and `PLEDGE_PACKAGE_DIALOG` for its build, `crates/p-ledge/build.rs`), always
uses them and does not start without them, and `config.json` cannot turn that
off (`crates/p-ledge/SPEC.md`, section 8). The values are `MAC_HOLDER_ID`
(`de.c-it-work.procession.pledge.holder`) and `MAC_DIALOG`
(`/usr/local/libexec/pledge/pledge-dialog`) at the top of `package.sh`;
`sign-mac.sh` has the same ones, and `ci/package/tests/run-tests.sh` checks that
they agree. Without a release, on Linux, or without `pledge` in the set, nothing is
built in and `config.json` keeps the choice.

**The form of a release is built in.** A pledge built as above is a release's
whatever its signature reads as: where that does not read as a release's, it
does not serve. For the same release `preserve` is built with
`PRESERVE_PACKAGE_RELEASE`, the release's tag (`crates/p-reserve/build.rs`;
`BUILD-INFO` has the line `preserve's form: release <tag>`), and then never
takes the development form
(`doc/adr/a-release-build-never-takes-the-development-form.md`). A build from
the checkout, and any build without a release, is the development form where
no team signed it and says so: pledge at its start, preserve at each question
to pledge. The archive's programs are unsigned: until `sign-mac.sh` has signed
them, neither works as a release's.

Such an archive holds the key holder and the dialog program too, so the
script needs two options and two tools: `--team TEAMID`, the team of the
Developer ID the release is signed with (a team's ten characters go into the
key holder, which answers only a `pledge` of its own team), and
`--holder-profile PATH`, the Developer ID provisioning profile for the App ID
of the holder (`doc/mvp-install.md`, section 2, "Once, on the signing Mac",
point 6). Without either, or with them where no such `pledge` is built, it
stops with exit code 2; `make` and `swiftc` must be there. It takes
`crates/p-ledge/mac` from the commit into a copy of its own (so that nothing
is written in the checkout) and runs `make program dialog release-agents`
there. Unsigned, the archive then also has, beside `bin` and `contrib`:

```
libexec/pledge-key-holder.app/            the bundle, with Contents/embedded.provisionprofile (the file given)
libexec/pledge-key-holder.entitlements    the three entitlements the bundle is signed with
libexec/pledge-dialog                     the dialog program
libexec/agents/<holder>.asking.plist      the property lists of the holder's two launch agents, naming the program
libexec/agents/<holder>.automatic.plist   where the package installs it
libexec/agents/<pledge>.serve.plist       the property list of the launch agent of `pledge serve`, with the pledge
                                          the package installs in /usr/local/bin and its Mach services <pledge>.bound
                                          and <pledge>.target
package/preinstall, postinstall           the package's scripts (crates/p-ledge/mac/package)
package/uninstall.sh                      what a person runs to take the package away
apps/pledge.app/                          pledge's app: Contents/Info.plist, Contents/MacOS/pledge-app, Contents/Resources/pledge.icns
apps/preserve.app/                        preserve's app: Contents/Info.plist, Contents/MacOS/preserve-app, Contents/Resources/preserve.icns
```

The apps are built with `swift`, which must be there, from `mac/apps` of the commit
in a copy, and laid out by `mac/apps/bundle.sh`
([`mac/apps/README.md`](../../mac/apps/README.md)), which has `mac/apps/icon.sh` draw the app's icon from its vector
source with `swift` and `iconutil`. `sign-mac.sh` stops on a bundle that holds any file but those three. A compile that fails stops
the script, which names the app and shows the compiler's `error:` lines with
their paths in the commit.

On a Mac, whatever the release, `preserve-helper` is a binary of the archive beside the three programs (`bin/preserve-helper`,
the same package as `preserve`, another binary), and the commit's `crates/p-reserve/mac/package` gives the archive its
launch daemon's property list, which `package.sh` checks names the program where the package puts it:

```
bin/preserve-helper                                           preserve's snapshot helper, unsigned
libexec/daemons/de.c-it-work.procession.preserve.helper.plist the property list of its launch daemon
```

and `BUILD-INFO` has the line `helper: preserve-helper (...), unsigned`.

Where `preserve` is packaged on a Mac, the same directory of the commit gives the archive the property list of the launch
agent of `preserve serve`, which `package.sh` checks names `/usr/local/bin/preserve`:

```
libexec/agents/de.c-it-work.procession.preserve.serve.plist   the property list of the launch agent of preserve serve
```

and `BUILD-INFO` has the line `preserve's agent: libexec/agents/...`.

and `BUILD-INFO` has the lines `package form: holder <identifier>, dialog
<path>` and `holder: pledge-key-holder.app (...), dialog: pledge-dialog,
unsigned`.

## What it makes

In the output directory (default `target/package`):

```
procession-<commit, 12 characters>-<architecture>-<system>.tar.gz
SHA256SUMS
```

The system is `linux` or `darwin`: `procession-<commit12>-x86_64-linux.tar.gz`,
`procession-<commit12>-arm64-darwin.tar.gz`. `SHA256SUMS` holds the
archive's digest; a line for another archive (another system, another
commit) in the same directory stays. In the archive, under one directory
named like it:

- `BUILD-INFO`: the commit, the release's tag if it is one
  (`release: <tag>`), each binary with package and features
  (`binary: player (package p-layer, features: service)`), the settings
  keys a binary accepts where it can say so, the toolchain, and on Linux the
  distribution and the libc.
- `SHA256SUMS`: the digests of the other files.
- a directory `bin` with the binaries, mode 0755.
- a directory `contrib` with one directory per crate (`p-layer`, `p-age`,
  `p-act`, `p-ledge`, ...) that holds the files of the table above under
  the crate they lie in, mode 0644. What each file is, and which of them
  are examples with placeholder keys, is in `doc/mvp-install.md`.

On darwin, `BUILD-INFO` has no `distribution:` and no `libc:` line, and
these lines besides:

```
commit: <40 hex digits>
system: darwin arm64
macos: <sw_vers -productVersion> (<sw_vers -buildVersion>)
xcode: <xcodebuild -version, first line> (<its build version>)
sdk: <xcrun --show-sdk-version> (<xcrun --show-sdk-build-version>)
deployment target: <rustc --print deployment-target; 11.0 by Rust's default>
rustc: rustc 1.97.0 (...)
cargo: cargo 1.97.0 (...)
profile: release, --locked
signature: the linker's ad-hoc one only; sign before use (doc/mvp-install.md)
binary: pledge (package p-ledge, features: default)
binary: pact (package p-act, features: pact,pact-tls)
binary: preserve (package p-reserve, features: engine-rustic)
```

There is no `keys:` line on darwin: none of the three has a `keys`
command. The darwin binaries carry the linker's ad-hoc signature only; the
operator signs copies of them on their Mac before use (`sign-mac.sh`), so a
signed binary's digest is no longer the one in `SHA256SUMS`.

Check an archive, then its content (on a Mac, `shasum -a 256 -c` where
`sha256sum` is missing):

```
sha256sum -c SHA256SUMS
tar -xzf procession-<commit>-<architecture>-<system>.tar.gz
cd procession-<commit>-<architecture>-<system> && sha256sum -c SHA256SUMS
```

## The settings keys in BUILD-INFO

After `player` is built and copied, the script runs the copied binary as
`player keys` and adds each line it prints to `BUILD-INFO`, after the
`binary: player` line, as `keys: player <line>`:

```
keys: player /etc/p-layer.toml socket listen admin_group user_group sample_interval debug_wrapper debug_wrapper.id debug_wrapper.command change_socket_account change_socket_group
keys: player /etc/player.json host service_key used_dir listen tls_cert tls_key max_waiting broker broker.address broker.server_name broker.tls_root broker.site_ca daemon_socket host_key url host_cert
```

A line is the settings file's path, then the keys the binary accepts in
it, separated by single spaces, in the order the code declares them; a key
of a nested table follows its table as `table.key`. The list comes from the
code that reads the file, not from a hand-kept list. If the run fails or
prints nothing, packaging fails. The binary can run there because the
archive is built on the architecture it is for. How a roll-out uses the
lines: `doc/mvp-install.md`, section 4. The other binaries have no `keys`
line yet.

## What is the same on every run, and what is not

The same for one commit: the names and order of the entries, their modes,
their owner (0:0) and their time (the commit's), and the gzip header.
Not known to be the same: the bytes of the binaries (the toolchain, the C
compiler, the path of the checkout may all show in them), and with them
every digest. Two runs on one machine were not compared.

## The wheel

```
sh ci/package/wheel.sh --fetch DIR
sh ci/package/wheel.sh --maturin DIR/bin/maturin [--out DIR] [--offline]
```

The first installs the `maturin` of `maturin.txt` into a new Python
environment, from PyPI, refusing a file with another digest; it needs
`python3` with `venv` and `pip`, and the network. The second builds the wheel
of the checkout's commit (a changed tracked file is a STOP) from a copy of
the commit, in which it writes the version: the one of
`crates/p-ermit-py/pyproject.toml` and `+g<commit, 12 characters>`, so that
two builds of different commits never share a name. It makes, in the output
directory (default `target/package`):

```
p_ermit-<version>+g<commit12>-cp312-abi3-<platform>.whl
SHA256SUMS
```

with the wheel's line in `SHA256SUMS`, other lines kept. The platform is
`manylinux_2_41_x86_64` on x86_64 Linux (the glibc of Debian 13, which
`maturin` checks the module against) and `macosx_<major>_<minor>_arm64` on an
arm64 Mac; elsewhere it stops. Where `python3` is 3.12 or later it imports
the wheel it made; else it says `SKIPPED`. The build asks no Python
interpreter (`.cargo/config.toml`). A new `maturin` is a new version and new
digests in `maturin.txt`, and the same version in
`crates/p-ermit-py/pyproject.toml`.

## In the container of `ci/linux`

`sh ci/linux/run.sh --package` runs the script as one more step after the
tests, as the builder, and brings the archive back in `results.tar` under
`out/package/` (`ci/linux/README.md`). That archive is aarch64. The step
builds in a target of its own, made empty first, never in the run's build
cache; a run with `--full` has the step too. Before a release the Linux run
is `sh ci/linux/run.sh --fresh --full`: no build cache at all.

`build-in-container.sh` makes the Linux archive and, on x86_64, the wheel of
one commit in a fresh container of the image of `ci/linux/Containerfile`, as
root:

```
sh build-in-container.sh BUNDLE OUT
```

`BUNDLE` is a git bundle of the commit (`git bundle create FILE HEAD`),
readable by the user `builder`; `OUT` is where the archive, the wheel and
their `SHA256SUMS` go. Both are absolute paths. It makes `/work/cargo-home` and
`/work/procession` for `builder` and gives it `OUT`, then, as `builder` in a
login shell: the four git commands of `ci/linux/inside/clone-bundle.sh`
(that script lies in the checkout made here, so it is not called), prints
the commit and the limit of open files (soft and hard, set nowhere),
`cargo fetch --locked`, `sh ci/package/wheel.sh --fetch` (x86_64),
`cargo test --workspace --locked --offline --no-fail-fast -- --show-output`
with `P_ERMIT_REQUIRE_PYTHON=1`, the engine's tests
(`cargo test -p p-reserve-core -p p-reserve --locked --offline --features
p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output`
with `PRESERVE_TESTS_STRICT=1` and `PRESERVE_REQUIRE_SSHD=1`; debug builds with
test features, so not the packaged binary), `sh ci/package/package.sh --offline --out
OUT` and `sh ci/package/wheel.sh --offline --out OUT` (x86_64; on another
architecture it says that there is no wheel). Exit code 0 both are
made (whatever tests were red), 1 a step failed, 2 it could not start; a
`STOP:` or `FAIL:` line says why. A red test of the two test steps does not
end it: the log ends with a block under the line `RED, REPORTED, and they do
not stop this release`, a line for each failing test with its test binary
(at most 40 for a step), and the archive and the wheel are made. A test
step that is red for another reason (a test program that does not compile,
a lock file that is out of date) ends it with `FAIL:`. Everything goes to standard output, so a
log keeps cargo's lines and the tests' own in order. The release workflow
runs it with docker on x86_64; the hand recipe on the node runs it too
(`doc/mvp-install.md`, section 4).

## From the candidate to the release

A release is built once and promoted: what the dry run built and tested is what is
signed and published. The mayor names a candidate; the operator only promotes it.

```mermaid
flowchart LR
  M["mayor: landing check green"] --> C["agent/candidate in the guest"]
  C -->|"operator's gastown/sync"| G["agent/candidate on GitHub"]
  G -->|push| L["build-x86_64-linux<br/>GitHub's runner: build, test, attest"]
  G -->|push| R["build-arm64-darwin<br/>runner on the operator's Mac: mac-dry-run.sh"]
  L --> AL["artifact x86_64-linux"]
  R --> AM["artifact arm64-darwin, unsigned"]
  AM -->|"release.sh: digest checked, signed, tag typed"| P["releases mac-unsigned-TAG and mac-TAG"]
  AL -->|"the tag's run: attestation verified"| X["release TAG, the Linux files"]
```

**The candidate.** The ref `agent/candidate` is a commit of `agent/main` whose
landing check was green; the mayor moves it, and only forward along
`agent/main`. The operator's `gastown/sync` (the city's tool, not this
repository's) carries it to GitHub, and its push starts the dry run. The
guest holds no credential for GitHub, so no agent can start code on the
operator's Mac: it runs there only after the operator's sync and the
operator's start of the runner. A push to any other branch, `main` and
`agent/main` included, starts no build, and the workflow takes no
`pull_request`, no `schedule` and no other event. The ref names a commit
and grants no trust: any landing on `agent/main` can become the candidate.

**The dry run.** One run, one commit: the two jobs of "Where it runs" above.
Where it is to be started again by hand:
`gh workflow run release.yml --ref agent/candidate`, while `agent/candidate`
is the commit. The Mac job waits until the runner on the operator's Mac is
started (GitHub is documented to cancel a job that waits for a runner for 24
hours; not seen). The runner's start command, a script in `ci/runner/`, is not
built yet: the pages that name it say so. What is
known of it is in `doc/adr/a-release-is-built-once-and-promoted.md`.

**The promotion.**

```
git switch --detach agent/candidate && sh ci/package/release.sh
```

The operator's steps, what it prints and how a second run goes on:
`doc/mvp-install.md`, section 4, "From a release"; what it does in which order:
the head of the script. In short, and whatever fails is a STOP with nothing
pushed or published: it finds the green dry run of the candidate (both jobs, both
artifacts); downloads the artifact `arm64-darwin` and checks its SHA256 against the
digest GitHub recorded for it, its files against `SHA256SUMS` and against the lines
the Mac job printed into its log, and `BUILD-INFO` against the commit; takes the
release's name from `BUILD-INFO`, where the dry run baked it in; has
`sign-mac.sh` sign and notarize that archive, given the commit and the
digest and before any tag exists (this is where the keychain asks, at least
once for each of the two identities); asks for the tag's name, typed, after
the three digests; pushes `main` and the tag; waits for the tag's run, which
publishes the Linux files; and publishes the releases `mac-unsigned-TAG` (the
artifact's archive, wheel and `SHA256SUMS`, as they are) and `mac-TAG` (the
package it signed). It builds nothing and does not start the dry run or the
runner. A tag is not taken back, so it comes last, after the signing.

Eleven properties hold the release path. Ten have a line on the gate's list
(below) and are tested in the sweep's step `release-script-test` on any
system with `jq`:

- `a_release_tag_is_pushed_only_after_a_green_dry_run_of_that_commit_and_the_typed_tag_name`;
- `the_promotion_signs_only_the_bytes_whose_digest_the_dry_run_recorded`: a
  changed zip, an archive that is not the one `SHA256SUMS` names, a
  `BUILD-INFO` of another commit, and a `sign-mac.sh` that is given the digest;
- `the_tag_name_is_the_one_baked_into_the_dry_runs_mac_archive`;
- `a_fault_a_macs_compiler_shows_stops_the_run_before_any_tag`;
- `a_red_test_of_the_gates_list_stops_before_anything_is_pushed` and
  `a_red_test_outside_the_gates_list_is_reported_and_the_release_goes_on`;
- `no_call_to_github_waits_without_a_limit`;
- `a_release_publishes_the_archive_its_dry_run_built_tested_and_attested`: the
  script takes only a green dry run on `agent/candidate` whose artifacts are
  there; the tag's job has no build and verifies the attestation before it
  publishes;
- `a_release_publishes_only_attestations_made_on_githubs_own_runners`: the Mac
  job holds nothing that attests, and the tag's job refuses a runner of the
  operator's (`--deny-self-hosted-runners`);
- `a_job_outside_the_allowed_events_refs_and_workflow_never_runs_a_step_on_the_mac`:
  the workflow's half, which is the file's `on:` block, the ref condition of both
  build jobs and the Mac job's read-only permission. The other half is the
  runner's hook, which is not built yet.

The tenth, `a_signed_package_carries_only_the_operators_own_team_and_holder_profile`,
is tested by `ci/package/tests/run-tests.sh`, which runs on a Mac only, and has
no line on the gate's list ("Signing the Mac programs").

**The Mac half of the dry run.** `sh ci/package/mac-dry-run.sh --out DIR`, as
the workflow's Mac job runs it, in the checkout of the commit, on the runner.
In this order (the head of the script has them all), whatever fails is a STOP
and the job is red: the commit and the values (the team and the key holder's
profile, which the runner's start puts in the account's home, so nothing is
asked); the release's name, fixed here and baked into the archive (the tag
`release-*` GitHub has on the commit, else `release-<today>`, else the next
free `-N`); the compile (`build-mac.sh --compile-only`); the Mac's tests; the
archive and the wheel (`build-mac.sh --dry-run`, unsigned, from the same
build tree); and `DIR`, which becomes the artifact `arm64-darwin`: the
archive, the wheel, a `SHA256SUMS` of exactly their two lines and
`mac-tests.txt`, the record of the tests. The two digest lines are also
printed, as lines `procession-sha256sums: ...`, and put into the run's
summary: `release.sh` compares them with the log of the job. The job makes no
attestation and reaches GitHub for one read of its tags, anonymously.

**The Mac's tests.** After the compile, `mac-dry-run.sh` clones the commit
into a directory of its own, builds into the compile's build tree, runs
`cargo fetch --locked` and then each step that the commit's
`sh ci/sweep/sweep.sh --test-steps` names, as `--step NAME` runs it, each
ended after an hour. All run. A red step turns the job red (a STOP that names the
failing tests and their log) only where the gate's list names it, and the list is
`ci/package/release-gate.list`: the four steps that test the release path
itself, `release-script-test`, `package-mac-tests`, `package-scripts-tests` and
`clock-test`, each with the properties it protects. Every other red step or test
(the workspace tests, `holder-tests`, `reserve-engine`, `mac-apps`,
`ci-linux-tests`, `sweep-tests`, every flow test) is reported and the run goes
on: the failing tests and their log are printed under a head line that says they
do not stop the release, put into the run's summary and into `mac-tests.txt` as
lines `red, reported: ...`, which `release.sh` prints again before the question
of the tag (the ones to send to the mayor). A step that does not end within its
hour is treated as its step is. This is the operator's decision of 2026-12-16,
`doc/adr/a-red-test-stops-a-step-only-where-it-protects-a-confirmed-durable-property.md`;
the compile and the checks of the commit and the archive stay stops, and so does
a script that cannot start (the list is missing).

| Step | What runs |
|---|---|
| `holder-tests` | `make test` of `crates/p-ledge/mac`: the Swift tests of the key holder (software keys) and of the dialog's protocol |
| `test` | the workspace tests, with p-layer's `service-tests`; before them the key holder with its fake and the scripted dialog are built and required, without which the tests that speak to them skip themselves |
| `reserve-engine` | preserve's engine tests; `SKIPPED` without `restic` on the `PATH` |
| `mac-apps` | `front-checks` of `mac/apps` against the `pledge` of the commit |
| `package-mac-tests` | `ci/package/tests/run-tests.sh`: `build-mac.sh` and `sign-mac.sh` against stand-ins |
| `release-script-test` | `ci/package/tests/release-test.sh` and `mac-dry-run-test.sh`; `SKIPPED` without `jq` |
| `package-scripts-tests`, `clock-test`, `ci-linux-tests`, `sweep-tests` | the other shell tests of the sweep |
| `flow-tests` | every flow test of a hand script, against stand-ins |

They run in the runner's account and are to ask nobody: no Touch ID, keychain
prompt, `sudo`, signing identity or notary, and no network but `localhost`
(cargo's fetch before them is the one exception). That is read from the tests,
not seen on a Mac; whether they pass in an account that no person ever logs in to
is what the first run shows (`doc/mvp-install.md`, section 15). So that none of
the account's own reaches them, they get no ssh agent (`SSH_AUTH_SOCK` unset), no
signing of commits or tags, nothing on standard input and a temporary directory
of the run's own. A step or test that says `SKIPPED` did not run: the job lists it
as not run, in the record and the summary, and `release.sh` shows it again before
it asks for the tag. There is no option to leave a test out: a test that cannot
run on this Mac is reported, and it turns the job red only where the gate's list
names its step.

No test runs on the Mac for the first time after the tag: `build-mac.sh` made
the archive in the dry run and `sign-mac.sh` signs it. Run only in the hand
session (`ci/hand-test/README.md`): whatever needs a person, a signature of the
developer identity or the installed package (the key holder's first signed run,
the identity and `control.sock` checks, the bound key service, the package's
install and removal, the setup, the approval, the windows, the apps as a person
sees them, preserve's snapshot helper and first backup), the terminal tests
with a pseudo-terminal required (`pty-check.sh`; the same tests run in `test`
without requiring one), preserve over Apple's `ssh` as a run of its own
(`sftp-run.sh`; its tests run in `test` and `reserve-engine`), and the lints and
source checks of the full sweep. Run on no Mac: the sweep's `probe-broker`,
which is Linux only.

How long the tests take on the runner is not measured. The job's log says
`step 4` with its time, and the summary lists what ran.

Each call of `gh`, and each of git to GitHub, ends after its limit with all it
started: 30 s for `gh`'s reads of a run, its jobs, its artifacts and a release; 60 s for the
failed log, the job's log, git's reads and a release's edit; 300 s for a push;
900 s for the artifact's zip and the upload and read-back of a release. macOS has no `timeout`, so the function `limited` does it with `perl` and
`ps`. What cargo fetches during the compile is not under these limits.

The compile in the dry run is `build-mac.sh TAG --compile-only COMMIT`, so that
it runs the commands the archive's build runs: `cargo test --no-run` of the
workspace, `package.sh` with the release's name, `wheel.sh`. The name is set as a
tag in that clone only. `package.sh` builds with
`--message-format=json-render-diagnostics`: with `json` a compile error of a
release binary shows neither file nor line. The compile and `--dry-run` share the
build tree `~/procession-archives/TAG/target`, so the dependencies are compiled
once; the workspace's own crates are compiled again from the commit's clone.

The tag is `release-<date>`, or `release-<date>-N` where that name is taken; the
dry run picks it. `mac-values.sh`, `package.sh`, the hand scripts, the workflow's
trigger and a site's pin take any name `release-*` of letters, digits and
`. _ -`, so a suffix is nothing new to them.

`sh ci/package/tests/release-test.sh` runs the promotion's flow on any system
with `git`, `jq` and `python3`, against a bare repository for GitHub and
stand-ins for `gh` and `sign-mac.sh`; `sh ci/package/tests/mac-dry-run-test.sh`
runs the dry run's Mac half the same way against a stand-in sweep and
`build-mac.sh`; the sweep runs both as `release-script-test`. They show nothing
of GitHub, `gh`, the runner or a Mac. What a run on a Mac has shown and what is
not seen: `doc/mvp-install.md`, section 15, "Not verified".

## Building the Mac archive

```
sh ci/package/build-mac.sh [--publish]
sh ci/package/build-mac.sh [TAG] [--repo OWNER/NAME] [--team TEAMID] [--holder-profile PATH] [--skip-test NAME]... [--publish]
```

In a release it runs only in two forms, both for `mac-dry-run.sh` and
described in the head of the script: `--compile-only COMMIT`, the compile that
stops a fault of the Mac's compiler before the long tests, and `--dry-run
COMMIT`, which `mac-dry-run.sh` runs to make the archive and the wheel of the
commit as the release `TAG`, once: no tag exists, nothing is asked of GitHub (`gh`
need not be there), the workspace tests are not run (the dry run ran them), its
work directory is `~/procession-archives/TAG/mac-dry-run`, and nothing is
published. What follows is the run from a tag, the older way: it builds again, on
the operator's Mac, and no release uses it any more.

The operator's steps and what it prints: `doc/mvp-install.md`, section 2.
It needs no value ("The values the Mac scripts find", below). `TAG` is a tag
`release-*` of the checkout the script lies in. The team and the profile go
to `package.sh`, which builds the key holder with them ("The pledge of a Mac
release"); step 7 checks that `BUILD-INFO` has the line `package form: ...`,
that the holder's bundle, entitlements, dialog program and the two apps are in
the archive and its `SHA256SUMS`, and that the profile in the bundle is the file it took. It runs on the operator's Mac (arm64), in their
own account, once the release `TAG` is published with its Linux archive. It
builds nothing in the checkout: it clones the tag into
`~/procession-archives/TAG/mac-build/src` and runs there
`cargo fetch --locked`,
`cargo test --workspace --locked --offline --no-fail-fast` (not where the record
`~/procession-archives/before-tag/<commit>-tests` says the tests ran on this Mac for
the commit, which `release.sh` no longer writes; a red test there is
reported under a head line that says it does not stop the build, and the build
goes on, and only test programs that do not compile stop it),
`sh ci/package/package.sh --offline --release TAG --out ~/procession-archives/TAG/mac-build/out`,
`sh ci/package/wheel.sh --fetch` into the clone's `target/maturin` and
`sh ci/package/wheel.sh --offline` into `~/procession-archives/TAG/mac-build/wheel`,
with the build's target directory in the clone, or `~/procession-archives/TAG/target` where the compile
before the tag left one (above). The wheel is not in `out`:
`sign-mac.sh` takes the archive from there, with a `SHA256SUMS` of its one
line. It writes only in
`~/procession-archives/TAG/mac-build` and in a temporary directory of its
own (`gh` and cargo keep caches of their own) and publishes only with
`--publish`, as the release `mac-unsigned-TAG`, with the archive, the wheel
and a `SHA256SUMS` of their two lines.
The archive and its `SHA256SUMS` stay in `out`, where `sign-mac.sh` takes
them. `git`, `xcodebuild` and the other tools come from the system's
directories, whatever the `PATH` says; `gh`, `cargo` and `rustc` are looked
up on it, and the directories of the last two come after the system's for
the build. `CARGO_BUILD_TARGET`, `RUSTFLAGS`, `CARGO_ENCODED_RUSTFLAGS`,
`RUSTC_WRAPPER` and `RUSTC_WORKSPACE_WRAPPER` of the environment are not
passed on; `RUSTUP_TOOLCHAIN` and the locale are.

**The temporary directory and standard input.** The script makes
`/tmp/pb.XXXXXX` with `mktemp -d` (mode 0700) and gives it as `TMPDIR` to
the builds and the tests: tests bind Unix sockets under `TMPDIR`, a
socket's path has about 100 bytes, and the `TMPDIR` of a person's session
on a Mac (`/var/folders/...`, 49 characters) is too long for that. It is
removed when the run ends, at a STOP too. The builds and the tests get
nothing on standard input, so no test reads the operator's terminal.

**What a stopped run leaves.** A run that stops before step 4 (the clone)
has cloned and built nothing and takes its work directory away again: the
next start finds none. From step 4 on the work directory stays, with its
logs, and is moved away before the next run.

**Leaving a test out.** `--skip-test NAME`, which may be given more than
once, leaves the test of that full name out of the workspace tests:
`cargo test ... -- --exact --skip NAME` (with `--exact` the test programs
compare a skip with the whole name, as measured with Rust 1.97.0; without
it a skip is every test whose name contains `NAME`). `NAME` is the name the
test's result line shows, of letters, digits, `_` and `:`. It is for a test
that cannot run on the Mac of the build and that the Linux job of the
release ran; leaving a test out is the operator's choice for that run, and
a name that no test has leaves nothing out. The run says
`left out by --skip-test: NAME` at step 5, again before its last lines, and
in `log/left-out` and at the head of `log/test`. Without the option nothing
is left out.

**Xcode.** `package.sh` on a Mac needs `xcodebuild -version` to answer, which
it does not while only the Command Line Tools are selected. The script
selects nothing (it never runs `xcode-select -s`): it gives the build the
directory `DEVELOPER_DIR` of the environment names, or, if that is not set
and the directory is there, `/Applications/Xcode.app/Contents/Developer`. If
Xcode still does not answer it stops and prints what the operator runs for
the licence: `sudo env DEVELOPER_DIR=<that directory> xcodebuild -license accept`.

**The SDK.** Every question the script asks of the SDK names it (`xcrun --sdk macosx ...`), because an unnamed one takes the SDK
of the selected Command Line Tools, which Xcode's tools refuse where Xcode is only given as `DEVELOPER_DIR`. The path it
learns is exported as `SDKROOT` for `swiftc` and `swift build`. `xcrun --find` asks for no SDK and stays as it is.

It stops, with a STOP line and a NOT DONE line, at:

- no value or a misshapen one ("The values the Mac scripts find"); a `TAG`
  that is not `release-...` of letters, digits and `. _ -`, at most 64
  characters; a `--skip-test` name with
  another character than letters, digits, `_` and `:`; an option it does not
  have; a system that is no arm64 Mac; the account root; a tool that is missing; a
  script that does not lie in a git checkout (all exit code 2);
- a work directory that is not empty or a link (exit code 2);
- a temporary directory that `mktemp` does not make;
- with `--publish`, a release (a draft too) or a tag `mac-unsigned-TAG`,
  looked for before the build and again before the publishing;
- a `TAG` the checkout does not have, or that is another commit on GitHub or
  missing there; a release `TAG` that is missing, a draft, or has other assets
  than `SHA256SUMS`, the Linux archive and the Linux wheel of that commit;
- an Xcode that does not answer;
- a clone that is not at the tag's commit or has a changed file; a `rustc`
  that is not the version `ci/linux/run.sh` of the tag names as `RUST=`;
- a `cargo fetch` that fails; test programs that do not compile (a red test is
  reported and the build goes on);
- a `package.sh` that stops, a `maturin` that cannot be fetched, a `wheel.sh`
  that stops;
- an `out` that does not hold exactly `SHA256SUMS` and the archive of the
  tag's commit, or a `wheel` that does not hold exactly `SHA256SUMS` and the
  arm64 wheel of that commit; a digest that does not check; a `BUILD-INFO` without that
  commit or without `release: TAG`; a built `pledge` whose `--version` does
  not say `(release TAG, built from <commit12>)`;
- with `--publish`, an archive or a wheel in the draft that is not the one
  whose digest was printed. The release is a draft until then.

## Signing the Mac programs

```
sh ci/package/sign-mac.sh [--publish]
sh ci/package/sign-mac.sh [TAG] [--repo OWNER/NAME] [--team TEAMID] [--profile NAME] [--holder-profile PATH] [--publish]
sh ci/package/sign-mac.sh [TAG] --commit COMMIT --archive-digest SHA256 [--repo OWNER/NAME] [--team TEAMID] [--profile NAME] [--holder-profile PATH]
```

The operator's steps, what it prints and what the keychain asks:
`doc/mvp-install.md`, section 2. `release.sh` runs it with `--commit` and
`--archive-digest`, which go together and not with `--publish`: before the tag
exists, step 2 asks nothing of GitHub, takes COMMIT as the release's commit
(`BUILD-INFO` must name it) and stops, before anything is signed, unless the
copy it checks has the digest the dry run recorded; `release.sh` then publishes
the package this run made, as it is. It needs no value ("The values the Mac
scripts find", below; `--profile` is the notary's, `--holder-profile` the key
holder's provisioning profile, the file `build-mac.sh` took). It takes no
secret: the notary's credential lies
in the keychain under the profile's name. It builds nothing and fetches no
archive; it takes a copy of the archive that lies in
`~/procession-archives/TAG/mac-build/out` (`build-mac.sh` left it there; in a
release `release.sh` puts the dry run's archive there, unpacked from the artifact
and checked), writes only in
`~/procession-archives/TAG/mac` (`gh` and Apple's tools keep caches of their
own), and publishes only with `--publish`, as the release `mac-TAG`. It asks
for no attestation: the archive has none. Apple's
tools come from the system's directories, whatever the `PATH` says; only `gh`
is looked up on it.

**Whose team and profile.** The archive is built in the runner's account, which
holds copies of the team and of the key holder's provisioning profile that the
code of a job can change. Both are public (every release publishes them) and let
that account neither sign nor reach a keychain item; the harm would be a changed
value. So this script takes both from the operator's own `mac-release.values`,
never from the archive, and holds the archive to them before it signs anything:
the profile in the bundle is the operator's file, byte for byte, before the
signing and in the signed bundle; the entitlements are exactly the three built
from the operator's team; the profile is of that team and has not expired; each
signature reads back with that team. A value the account changed stops the
promotion there, before any tag. That is
`a_signed_package_carries_only_the_operators_own_team_and_holder_profile`.
`ci/package/tests/run-tests.sh` holds it, with an archive whose bundle has another
profile, one whose entitlements name another team and a profile of another team.
It runs on a Mac only, so the property has no line on the gate's list. The team
that is compiled into the key holder's program is not read back: it comes from
the same value as the entitlements, and a holder whose signature is not of that
team refuses to start.

It stops, with a STOP line and a NOT DONE line, at:

- no value or a misshapen one ("The values the Mac scripts find"); a `TAG`
  that is not `release-...` of letters, digits and `. _ -`, at most 64
  characters; an
  option it does not have; a system that is no Mac; the account root; a tool
  that is missing (all exit code 2);
- a work directory that is not empty or a link (exit code 2);
- no such tag on GitHub; no archive in
  `~/procession-archives/TAG/mac-build/out`, or not the one of the commit
  GitHub's tag `TAG` points to (the STOP names the `build-mac.sh` command); a
  `SHA256SUMS` beside it that is not the one line of that archive; a file
  that the archive's own `SHA256SUMS` does not name; a `BUILD-INFO` of
  another commit or without `release: TAG`;
- with `--archive-digest`, a copy of the archive whose digest is not the given one,
  and a `BUILD-INFO` that does not name `--commit`: nothing is signed;
- an archive whose `BUILD-INFO` lacks the line `package form: holder
  <identifier>, dialog <path>` of this script's own values, or that lacks the
  key holder's bundle, entitlements, dialog program, property lists or the
  package's scripts (or has them off its `SHA256SUMS`); a profile in the
  bundle that is not the file `--holder-profile` names; entitlements that are
  not exactly the release's three (`com.apple.application-identifier` and the
  one `keychain-access-groups` entry `TEAMID.<holder identifier>`, and
  `com.apple.developer.team-identifier` `TEAMID`); a property list that does
  not name its label, the program in the bundle where the package puts it and
  its argument; an app (`apps/pledge.app`, `apps/preserve.app`) that is not there, that holds more
  than its `Info.plist` and its program, or whose `Info.plist` does not name its
  identifier, its program and the minimum system 13.0;
- not exactly one `Developer ID Application: ... (TEAMID)` or not exactly one
  `Developer ID Installer: ... (TEAMID)`, with the list; a key holder's
  profile (`security cms -D`) of another team or with a date that has passed;
- a program (pledge, pact, preserve, the dialog program, the key holder's
  bundle) whose signature does not verify, or whose identifier, team,
  authority, flags or timestamp, read back, are not the ones asked for; a
  signed bundle whose entitlements, shown by `codesign --display
  --entitlements :-`, are not the release's three, or whose profile is not the
  file given; each app, signed as a bundle under
  `de.c-it-work.procession.pledge.app` or
  `de.c-it-work.procession.preserve.app`, read back the same way, and refused
  where its signature carries any entitlement;
- an archive whose `BUILD-INFO` does not say that `preserve` was built with
  `engine-rustic` and in the form of the release `TAG`;
- a signed `pledge` whose `--version` does not name `TAG` and the commit of the
  archive;
- a package that is not signed by that Installer identity with a timestamp.
  The package holds the three programs in `/usr/local/bin`, the key holder,
  the dialog program and `uninstall.sh` in `/usr/local/libexec/pledge`,
  preserve's snapshot helper in `/usr/local/libexec/preserve`, the two apps in
  `/Applications` (whose directory is in the payload with a Mac's own mode,
  0775), the four
  property lists in `/Library/LaunchAgents` (the holder's two, the one of
  `preserve serve`, refused unless it names the label, `/usr/local/bin/preserve`
  and the one argument `serve`, and the one of
  `pledge serve`; the last one is refused unless it names the label, the
  program `/usr/local/bin/pledge`, the one argument `serve` and exactly the
  two Mach services `de.c-it-work.procession.pledge.bound` and
  `de.c-it-work.procession.pledge.target`), the helper's
  launch daemon in `/Library/LaunchDaemons`, and the scripts `preinstall` and
  `postinstall` (`pkgbuild --scripts`), which end and load the four services
  for the person logged in and the helper for the system
  (`doc/mvp-install.md`, "What the package installs"). The scripts have a test
  of their own on any machine, `ci/package/tests/scripts-test.sh`, against a
  model of launchctl and the other tools they call (`ci/sweep`'s step
  `package-scripts-tests`). `pkgbuild` gets a component list in which no bundle of the
  package is relocatable, so the installer puts each where the payload has it;
- a notary's status other than `Accepted`, or an exit code other than 0 (the
  submission's id and the notary's log are shown); a staple that fails or does
  not validate; a Gatekeeper that does not say accepted, source=Notarized
  Developer ID;
- with `--publish`, a release or a tag `mac-TAG` (looked for before the signing
  and again before the publishing), and a package in the draft that is not the
  one whose digest was printed. The release is a draft until then.

## The values the Mac scripts find

`mac-values.sh`, sourced by `build-mac.sh` and `sign-mac.sh`. An option given
wins and is not written down.

| Value | Without its option |
|---|---|
| `TAG` | the one tag `release-*` on the checked-out commit; none or more than one is a STOP that names tags |
| `--repo` | the one repository on github.com that a remote of the checkout names; none or more than one is a STOP. A remote's URL is never printed: it can hold a token |
| `--team` | `team=` of the values file; else the one team of the keychain's `Developer ID Application` identities, a number asked for among several, the id asked for where there is none |
| `--holder-profile` | `holder_profile=` of the file; else `~/procession-archives/profiles/pledge-holder-release.provisionprofile`; else asked for (a file dragged into Terminal) |
| `--profile` (`sign-mac.sh`) | `notary_profile=` of the file; else asked for |

The values file is `~/procession-archives/mac-release.values`, in no checkout,
a line `key=value` each, of mode 0600; a link or another mode is a STOP. What
a run finds or is told it writes there once it is checked, so the next run asks
nothing. A work directory of an earlier run is a STOP whose line ends with the
`mv` command that moves it to a free name.

The hand scripts that want the key holder's profile read `holder_profile=` of
that file too, first, and write nothing (`kept_holder_profile` in
`crates/p-ledge/mac/hand-test/found.sh`, which also names the file and the kept
path for both). They only compare with the profile, and do not stop on the
file's mode.

## The tests of the Mac scripts

On a Mac:

```
sh ci/package/tests/run-tests.sh
```

The sweep runs them as its step `package-mac-tests`, on a Mac only: in the full
set, and with `--since` where a file under `ci/package` other than a `.md`
changed. Elsewhere the step says `SKIPPED`, so a landing check on Linux does not
run them. The head of `ci/sweep/sweep.sh` says which changes run them and
`scripts-test.sh`.

They also check that `package.sh` and `sign-mac.sh` keep the same holder
identifier, directory and dialog path, and `sh -n` the package's scripts. They
run both scripts against stand-ins for `gh`, `security` (also `security cms
-D`), `codesign` (also what `--entitlements` shows), `pkgbuild`, `pkgutil`, `xcrun`, `spctl`, `xcodebuild`, `swift`, `cargo`, `rustc`,
`mktemp` (which makes the temporary directory in the tests' own directory,
not under `/tmp`), `package.sh` and `wheel.sh`, and check what each refuses, in which
order it calls what, with which arguments, what it prints, and that nothing is
published after a stop. `build-mac.sh` runs there in a git repository the
tests make, with the tag, which it really clones; `sign-mac.sh` lies there too,
and `git` is the real one. Each
run of a script is held to 1 MiB per file and
10 s of CPU, so the kernel ends a run that loops, and that case fails. **The
stand-ins do not model Apple, GitHub, cargo or the real `package.sh`, so the
tests are no check of any of them**: whether the tools take these arguments and
answer like this, and whether the workspace tests pass and the archive is
made on the Mac, is seen in the operator's first run.

## What has run

`build-mac.sh` and `sign-mac.sh`: their tests, on a Mac, and nothing else;
not since `build-mac.sh` builds the wheel. Since the two find their values
(`mac-values.sh`), their tests ran only in a trial on Linux with shims for the
Mac's tools: not shown there is what macOS's `security find-identity`, `ls -ld`,
`sed` and `git` give them, nor a file dragged into Terminal. `wheel.sh`: its build on x86_64
Linux (Debian 13), outside the release container, with the pinned `maturin`
installed by `uv`; not its `--fetch`, and never on a Mac.
`package.sh` has not run on a Mac with a real Xcode, nor there with
`--release`.

The key holder's part (the pledge of a Mac release, `--team` and
`--holder-profile`, the holder, dialog and agents in the archive and the
package, `sign-mac.sh`'s reading back of the bundle's entitlements and profile,
the package's scripts) has run nowhere on a Mac. What ran: `package_form`
(which `pledge` gets the form) in `ci/linux/tests/run-tests.sh`; `make
release-agents` and the Rust side (`crates/p-ledge/src/package_form.rs`) in the
guest; and the tests of both scripts in a trial on Linux, with shims for the
Mac's `uname`, `stat`, `shasum`, `plutil` (a Python stand-in for `-p` and
`-extract`), `cp -X` and `sed -i ''`, which showed nothing of macOS. Not
shown: that `swiftc` and `make program dialog` build in the copy, that the
forms of `security cms -D`, `plutil -extract ExpirationDate raw`, `plutil -p`
and `codesign --display --entitlements :-` are what the script reads, that
`pkgbuild --scripts` makes a package whose scripts the installer runs with the
effect the page says, and that the installer leaves `/Library` and
`/Library/LaunchAgents` as they are.

The apps in the archive and the package have run nowhere on a Mac: their
SwiftUI targets were never compiled, no bundle was signed, packed or installed.
What ran: the tests of both scripts and of the package's scripts against
stand-ins in the same trial on Linux. Not shown: that `swift build` makes the
products where `--show-bin-path` says, that `pkgbuild` takes the component list,
that `codesign --display --entitlements :-` prints nothing for a signature
without entitlements, and that the installer leaves `/Applications` as it was.

On the Mac, with `--any-os`, before darwin was a system of its own: the
refusals (a changed file, an untracked file, an unknown name, an unknown
option), and one whole run for `player` and `page`, whose archive was
listed and whose two digest files were checked.

On the Mac as darwin, at commit 4488afa on 2026-11-27 (macOS 27.2.1, SDK
27.2, Rust 1.97.0): `sh ci/package/package.sh player` stopped with exit
code 2, and so did a run while only the Command Line Tools were selected
(`xcodebuild -version` fails there). With a stand-in for `xcodebuild` first
on the `PATH` (so the `xcode:` line of that archive named the stand-in),
the default run made `procession-4488afa270de-arm64-darwin.tar.gz` and a
one-line `SHA256SUMS` in 165 s, from cold; the archive held `bin/pledge`,
`bin/pact`, `bin/preserve` (0755) and pledge's `config.json` in the
`p-ledge` directory under `contrib` (0644),
owner 0/0; both digest files checked; `BUILD-INFO` had the darwin lines and
no `keys:` line; the binaries were arm64 Mach-O with the linker's ad-hoc
signature; the archive's `preserve catalog --format json` marked
`snapshots`, `ls` and `restore` as not implemented.

On the Mac as darwin, on 2026-12-16 (macOS 27.2.1, Xcode 27.3 with only the MacOSX27.3 SDK, Command Line Tools 27.2
selected, Xcode given as `DEVELOPER_DIR`), the run of candidate ee6f3e2 stopped in `package.sh`: `xcrun --show-sdk-version` named no SDK
and answered `SDK /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk cannot be located`, while `xcrun --sdk macosx
--show-sdk-version` answered 27.3. Selecting Xcode with `xcode-select -s` did not change the default of the unnamed
question. Since then `package.sh` names the SDK in every question it asks (`--sdk macosx`) and gives `swiftc` and `swift build`
that SDK's path as `SDKROOT`; `crates/p-ledge/mac/Makefile` passes it to `swiftc` with `-sdk`. Not shown: that the case "Xcode
present, Command Line Tools selected" has passed on a Mac since, and that `swiftc` and `swift build` take that SDK there. It is
shown at the next candidate, that step only. The stand-in of `scripts-test.sh` (`the_mac_build_names_the_sdk_it_asks_about`)
refuses an unnamed question as the Mac did; it models no other behaviour of Apple's tools.

Run since: the choice of the release's tag, its own function on a repository
made for it (`ci/linux/tests/run-tests.sh`).

On Linux, on 2026-12-07, the tree of a05ed19 with the engine named in
`package.sh` (Debian 13, x86_64, glibc 2.41, Rust 1.97.0, 12 processors and
20 GiB, other builds running, load about 30):
the default run, from an empty target with the crates fetched, made
`procession-<commit12>-x86_64-linux.tar.gz` (21 MB) in 184 s, of which
`preserve` with its engine 119 s. The memory of the whole run peaked at
3.2 GB as the kernel counts it for a control group, file cache included, and
at 2.0 GB of anonymous memory, sampled each second. The archive held
`bin/page`, `bin/player` and `bin/preserve` (44 MB) and the `contrib` files of
the first two, both digest files checked, and `BUILD-INFO` named
`engine-rustic` for `preserve`. The three binaries need `libc`, `libm`,
`libgcc_s` and the loader, and ask for no glibc symbol newer than 2.39
(`objdump -T`). The packaged `preserve` ran against a new repository on a
local disk: `reprovision`, `run` of a tree and of a dump, `snapshots`, `ls`,
`restore`, `verify` with `--register`, `check`, `prune`, `health`, and
`reprovision` restoring and loading the dump. Not run: it over SFTP, on a host
or on another distribution.

On Linux, on 2026-12-07 (Debian 13, x86_64, Rust 1.97.0, 12 processors, a
user's checkout, no container): the engine's tests with the command and the two
switches of `build-in-container.sh` and Debian's restic 0.18.0, 270 passed, none
failed or `SKIPPED`, 68 s with a build of 30 s. The part of that script that runs
as `builder`, from a copy with another checkout directory and with stand-ins for
`cargo`, `package.sh` and `wheel.sh`: with failing engine tests it exits 1 and
calls neither `package.sh` nor the wheel's build.

Not run: `build-in-container.sh` as it is (only that, `sh -n`, shellcheck and its
refusals on a Mac) and the workflow in its present form. Whether the engine's
tests pass in the release container, their SFTP tests with its `sshd` included,
and how much longer and how much more disk a release run needs, only a release
run shows.
