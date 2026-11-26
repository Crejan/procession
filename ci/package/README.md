# Packaging the Linux binaries

*Runbook.*

One script makes, for the commit of its checkout, one archive of release
binaries with their units and example settings for the architecture it runs
on, and a file of digests. Nothing is uploaded.

```
sh ci/package/package.sh                  # player and page
sh ci/package/package.sh player page pact # the binaries named
sh ci/package/package.sh --out DIR --offline
sh ci/package/package.sh --help
```

## Where it runs

On a Linux machine of the target architecture, in a checkout of the commit,
with a Rust toolchain (1.91 or later), a C compiler (`ring` and
`libsqlite3-sys` compile C), `git`, `tar`, `gzip` and `sha256sum`. It does
not cross-build: the archive's name carries the architecture of the machine
the script ran on (`uname -m`). Build on the distribution the hosts run
(Debian 13), since the binaries link against that machine's libc.

**No check of this repository has ever built for x86-64 Linux.** Every
Linux build so far ran in the container of `ci/linux` on aarch64. The first
build on x86-64 should run the tests there too
(`cargo test --workspace --locked`), or the archive holds binaries that no
check has seen.

On a system that is not Linux the script stops. `--any-os` is for trying
the script itself; the archive's name then says the system.

## What it refuses

- A checkout with a changed tracked file or an untracked file that is not
  ignored: only a commit is packaged, and an untracked file can end up in a
  build (the embedded assets of p-layer). The default output directory,
  `target/package`, is ignored.
- A binary name that is none of `player`, `page`, `pledge`, `pact`,
  `probe`, `prover`, `p-usher`, `place`, `plumber`.
- A build in which a package of this workspace has one of the features
  `test-verbs`, `test-support`, `broker-test-support`, `service-tests`,
  `guard-preserve-order`. It reads the features from cargo's own messages
  of the build, and each binary is built by its own cargo call, so that no
  package's features reach another's build.

## What is built

| Binary | Package | Features | Ships with it (from the contrib directory of the crate, or of the crate named) |
|---|---|---|---|
| `player` | p-layer | `service` (`player service`) | `p-layer.service`, `p-layer-hardening.conf`, `p-layer.toml`, `player.json`, `p-layer-agents.service`, `p-layer-agents-hardening.conf`, `p-layer-agents-setup.service`, `p-layer-agents-setup.timer`, `p-layer-agents-setup-hardening.conf`; from p-act `service-broker-form.json` |
| `page` | p-age | default | `page.service`, `page-hardening.conf`, `page.json`, `site.json`, `directory.json` |
| `pledge` | p-ledge | default | `config.json` |
| `pact` | p-act | `pact,pact-tls` | |
| `probe` | p-robe | default, so without `test-verbs` | |
| `prover` | p-rover | default | |
| `p-usher` | p-usher | default | `p-usher.service`, `p-usher.toml` |
| `place` | p-lace | default | `p-lace.service`, `p-lace-host.service`, `p-lace-sudoers.example` |
| `plumber` | p-lumber | default | |

The default is `player` and `page`: what the guests of the first
installation run. Each build is
`cargo build --release --locked -p <package> --bin <binary>`, with
`PROBE_BUILT_FROM` set to the commit, which `probe`, `page --version` and
`player --version` report as the commit they were built from.

## What it makes

In the output directory (default `target/package`):

```
procession-<commit, 12 characters>-<architecture>-linux.tar.gz
SHA256SUMS
```

`SHA256SUMS` holds the archive's digest; a line for another archive (another
architecture, another commit) in the same directory stays. In the archive,
under one directory named like it:

- `BUILD-INFO`: the commit, each binary with package and features
  (`binary: player (package p-layer, features: service)`), the settings
  keys a binary accepts where it can say so, the toolchain, the
  distribution, the libc.
- `SHA256SUMS`: the digests of the other files.
- a directory `bin` with the binaries, mode 0755.
- a directory `contrib` with one directory per crate (`p-layer`, `p-age`,
  `p-act`, ...) that holds the files of the table above under the crate
  they lie in, mode 0644. What each file is, and which of them are examples
  with placeholder keys, is in `doc/mvp-install.md`.

Check an archive, then its content:

```
sha256sum -c SHA256SUMS
tar -xzf procession-<commit>-<architecture>-linux.tar.gz
cd procession-<commit>-<architecture>-linux && sha256sum -c SHA256SUMS
```

## The settings keys in BUILD-INFO

After `player` is built and copied, the script runs the copied binary as
`player keys` and adds each line it prints to `BUILD-INFO`, after the
`binary: player` line, as `keys: player <line>`:

```
keys: player /etc/p-layer.toml socket listen admin_group user_group sample_interval debug_wrapper debug_wrapper.id debug_wrapper.command change_socket_account change_socket_group
keys: player /etc/player.json host service_key used_dir listen tls_cert tls_key max_waiting broker broker.address broker.server_name broker.tls_root broker.site_ca daemon_socket host_key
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

## In the container of `ci/linux`

`sh ci/linux/run.sh --package` runs the script as one more step after the
tests, as the builder, and brings the archive back in `results.tar` under
`out/package/` (`ci/linux/README.md`). That archive is aarch64.

## What has run

On the Mac, with `--any-os`: the refusals (a changed file, an untracked
file, an unknown name, an unknown option), and one whole run for `player`
and `page`, whose archive was listed and whose two digest files were
checked. On Linux: nothing.
