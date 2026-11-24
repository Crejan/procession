# Installing the first cut: names, files and the order of first start

*Runbook.*

What is installed where for the first cut of the user test: the broker
`page` on one guest, p-layer on a second, `pledge` and `pact` on the
person's Mac. It is written so that a roll-out can be built against it: every
path, account, group, mode, unit name and file format is either taken from
the code as it is, or marked **reserved** (a name fixed here for a piece
that is not built). A person can follow it by hand.

It states the tree at the commit that introduces this page. Nothing here
has run on a host: no unit was started, no Linux binary was built.

The gate (probe stage 1, once, in a container of its own) is not part of
this document.

## 1. What runs where

```mermaid
flowchart LR
  subgraph mac["the person's Mac"]
    pledge["pledge serve"]
    pact["pact serve"]
    browser["browser"]
  end
  subgraph b["broker guest"]
    page["page serve (page-svc)"]
  end
  subgraph p["p-layer guest"]
    player["player serve (root)"]
    svc["service process (reserved, not built)"]
  end
  pledge -- "TLS 1.3, port 8443" --> page
  svc -. "TLS 1.3, port 8443" .-> page
  pact -. "TLS, port 8444 (reserved)" .-> svc
  svc -. "change socket (reserved)" .-> player
  browser -- "ssh -L to /run/p-layer/p-layer.sock" --> player
```

A dotted line needs the service process, which is not built. Both guests
are unprivileged Debian 13 containers. The person is the login `jan`: the
same string in the site file, in `directory.json`, in the certificates'
principals, and as the Unix account on the p-layer guest.

## 2. The names

One place for both guests: binaries in `/usr/local/bin`, units in
`/etc/systemd/system`, copied unchanged from the archive (section 4).

### The broker guest

| What | Name | Owner, group, mode | From |
|---|---|---|---|
| binary | `/usr/local/bin/page` | root, root, 0755 | `ExecStart` of the unit |
| account | `page-svc`, a system account, no login shell, no home; primary group `page-svc` | | the unit; the broker refuses its own primary group as the administrators' group |
| administrators' group | `page-admins`, a system group; members: the administrators and `page-svc` | | `administrators_group` in the settings, `SupplementaryGroups` in the unit: the same name in both |
| TLS read group | `fundament-tls`; `page-svc` is a member in the group database | | the product's layout; the unit does not name it |
| unit | `page.service` | root, root, 0644 | `crates/p-age/contrib/page.service` |
| drop-in, optional | `/etc/systemd/system/page.service.d/hardening.conf` | root, root, 0644 | `crates/p-age/contrib/page-hardening.conf` |
| settings | `/etc/page.json`, JSON, one object | root, root, 0644 | the default of `page serve` and of the administrator's verbs; `--config FILE` names another |
| site file | `/etc/page/site.json`, JSON | root, root, 0644 | `site` in the settings |
| directory | `/etc/page/directory.json`, JSON | root, root, 0644 | always beside the site file under this name; no setting |
| site CA, public half | `/etc/page/site-ca.pub`, one public key line | root, root, 0644 | `site_ca` |
| persons' certificates | `/etc/page/certificates/`, files `<login>-<purpose>-cert.pub` | root, root, 0755; files 0644 | `certificates`; only names ending in `-cert.pub` are read |
| broker key | `/etc/page/private/broker`, with `broker.pub` and `broker-cert.pub` beside it | directory `page-svc`, `page-svc`, 0700; the key 0600, the two others 0644 | `broker_key`; the two other names are derived from it |
| TLS certificate | `/etc/fundament/tls/host.pem`, PEM, the chain | root, root, 0644 | `tls_cert` |
| TLS key | `/etc/fundament/tls/host.key`, PEM | root, `fundament-tls`, 0640 | `tls_key` |
| state directory | `/var/lib/page` | `page-svc`, `page-svc`, 0700 before a start; `page-svc`, `page-admins`, 0710 while the broker runs | `StateDirectory` of the unit, `state_dir` |
| register | `/var/lib/page/register.json` | `page-svc`, `page-svc`, 0600 | made by `page init`, once |
| administrators' socket | `/var/lib/page/admin.sock` | `page-svc`, `page-admins`, 0660 | made by the broker at each start |
| log | `/var/log/page/log.jsonl`, one JSON line per request | directory `page-svc`, `page-svc`, 0750 | `LogsDirectory` of the unit, `log` |
| listener | TCP 8443 on every address, TLS 1.3 only | | `listen` in the settings, a list of `host:port`; the port is this document's choice, the code has no default |
| needs | `/usr/bin/ssh-keygen`, OpenSSH 8.9 or later, owned by root with every directory above it | | the broker signs and verifies with it and with nothing else |

The broker's settings, `crates/p-age/contrib/page.json`, as installed:

- Required: `site`, `listen` (at least one address), `tls_cert`, `tls_key`,
  `broker_key`, `state_dir`, `log`, `site_ca`. Optional: `certificates`,
  `administrators_group`, and `waiting_per_agent` (5), `max_connections`
  (512), `max_connections_per_address` (64). An unknown member, a member
  twice, anything that is not one object: refused.
- The file must be a regular file owned by root or the broker's account,
  with no write bit for group or others. The same rule holds for the site
  file, `directory.json`, the site CA's public half, the certificates
  directory and each certificate in it.
- It holds paths only. No key is in it.

The site file, `crates/p-age/contrib/site.json` as the example: `v` 1, the
stage 2 form, the only form the built broker reads.

- Members: `v`, `persons`, `hosts`, `groups`. Any other member is refused;
  there is no `services`, `ca`, `settings`, `enabled` or `members`.
- `persons` is a list of `{name, keys}`; `keys` has exactly `confirmed`,
  `automatic`, `delegation`, `connection`, each `{key, verified_on?}`. A
  key is a public key line (type and key; a comment is ignored), Ed25519
  or ECDSA P-256; the four are different and none is another person's or a
  host's. `verified_on` is a date `YYYY-MM-DD`, read and not used.
- `hosts` is a list of `{name, key}`: a host that runs a service, and its
  SSH host public key.
- `groups` is a list of names and may be empty or absent.
- A name is `[A-Za-z0-9._-]`, at most 64 characters, and appears once.

`directory.json`, `crates/p-age/contrib/directory.json` as the example:

- All five members are required: `v` (1), `source` (`model`, `freeipa` or
  `hosted-ldap`), `as_of` (UTC to the second, not more than 60 seconds
  ahead of the broker's clock), `active` (a list of names), `members` (a
  mapping from a group to names; a name there must be in `active`).
- A person is enabled exactly if the site file has the row and `active` has
  the name. Without a valid `directory.json` the broker starts, admits
  nobody, and `page status` exits 5.

### The p-layer guest

| What | Name | Owner, group, mode | From |
|---|---|---|---|
| binary | `/usr/local/bin/player` | root, root, 0755 | `ExecStart` of the unit |
| account | root; none is made | | the unit |
| unit | `p-layer.service` | root, root, 0644 | `crates/p-layer/contrib/p-layer.service` |
| drop-in, optional | `/etc/systemd/system/p-layer.service.d/hardening.conf` | root, root, 0644 | `crates/p-layer/contrib/p-layer-hardening.conf` |
| settings, optional | `/etc/p-layer.toml`, TOML; a missing file means the defaults | root, root, 0644 | `crates/p-layer/contrib/p-layer.toml`; the default path of `player serve`, `--config PATH` names another |
| runtime directory | `/run/p-layer` | root, root, 0755 | `RuntimeDirectory` of the unit; the daemon refuses a directory that is not its own uid's or has a write bit for group or others |
| view socket | `/run/p-layer/p-layer.sock` | root, root, 0666 | made by the daemon; the mode is the daemon's and is not to be changed |
| listener | none by default; `listen` in the settings opens a read-only TCP listener on a loopback address only | | |
| state | none | | |
| TLS files | none; the root daemon reads no TLS file | | |
| a person's account | `jan`, an ordinary login with the uid of the site's person row | | the name rule: the person's name is the login |

The settings keys: `socket`, `listen`, `sample_interval` (a duration such
as `"1s"`); `admin_group`, `max_user_priority` and `[[debug_wrapper]]` are
read, checked and without effect. An unknown key is refused. The file is
owned by root or the daemon's user with no write bit for group or others.

**Reserved, not built.** The service process through which signed calls
reach p-layer does not exist at this commit; neither does its settings
reader, its socket to the daemon, or its setup. Fixed already:

- The service's name. A service names itself in code, not in a settings
  file: it is what the service gives as its name to the shared layer
  (`Actions::name` in `crates/p-act/src/service/core.rs`; probe's is the
  constant `SERVICE_NAME`, `probe`). That one string is the `service.name`
  of a call, the principal `<name>@<host>` of the service's certificate,
  the `name` of the entry in pledge's `services`, and the MCP server name.
  For p-layer it is `player`.
- It is a second process under its own account beside the root daemon; it
  alone listens with TLS and dials the broker.
- The shared part of its settings file: the members every service on the
  shared layer has (`host`, `service_key`, `used_dir`, `listen`,
  `tls_cert`, `tls_key`, `max_waiting`) and the block `broker` with
  `address`, `server_name`, `tls_root`, `site_ca`.
  `crates/p-act/contrib/service-broker-form.json` is an example of exactly
  that: **the shape the service layer fixes; player's own members are not
  built**, and its reader will refuse what it does not know. In the block,
  `tls_root` is the path of a PEM file with exactly one certificate and
  `site_ca` the path of a file with exactly one public key line; both are
  read once at start. `host` is the name the site file has for the host.

The names below are reserved by this document so that a roll-out can be
prepared; the piece that builds each one confirms or changes it.

| What | Reserved name |
|---|---|
| account | `player-svc`, a system account, primary group `player-svc`; member of `fundament-tls` and of the change socket's group, of no other group |
| unit | `p-layer-agents.service` |
| setup unit and timer (the service key's certificate, from the host key) | `p-layer-agents-setup.service`, `p-layer-agents-setup.timer` |
| settings | `/etc/player.json`, JSON |
| service key and its certificate | `/etc/player/service-key`, the certificate beside it |
| site CA, public half | `/etc/player/site-ca.pub` |
| used-identifier directory | `/var/lib/player/used`, `player-svc`, 0700 |
| change socket | `/run/p-layer/change.sock`, group `player-change` |
| listener | TCP 8444, TLS; set by `listen` in the service's settings |
| TLS files | `/etc/fundament/tls/host.pem`, `host.key`, and `ca.pem` as `tls_root` |

No sudo rule exists or is needed on either guest.

### The person's Mac

Not a host of the roll-out. `pledge` and `pact` are built there from the
checkout (`cargo build --release -p p-ledge` and
`cargo build --release -p p-act --features pact,pact-tls`).

- pledge reads `config.json` in its state directory;
  `crates/p-ledge/contrib/config.json` is the example. Members, all
  optional: `person`, `hosts` (a list of `{host, key}`), `services` (a list
  of `{host, name, url}`), `tls_root` (the PEM text of one certificate, for
  `https` services), `deadline_seconds`, `max_waiting`, `service_group`,
  and `broker` with `address` (`host:port`), `server_name`, `tls_root` (PEM
  text) and `site_ca` (a public key line). Here the two anchors are values
  in the file, not paths. The file is the person's, with no write bit for
  group or others.
- So three public values are handed to the Mac: the broker's address, the
  TLS root, the site CA's public half. A service's `url` is `https` with a
  DNS name; its entry for p-layer waits for the service process.
- pact has no settings file. `pact serve` reads one bundle from standard
  input, which `pledge agents start` writes; the bundle carries the
  services, the deadline and the TLS root from pledge's settings.
- The person makes the four keys with `pledge keys create delegation`,
  `confirmed`, `automatic` and `connection`, each answered in the terminal
  of `pledge serve`; `pledge keys list` prints the public halves that go
  into the site file.

## 3. The example files

Each file a roll-out writes has one example, next to the unit files in the
`contrib` directory of the crate whose program reads it. They lie there
because the archive carries that directory and the crate's own tests can
read it; each is read by the program's real reader in a test, so a
template that renders the same shape is known to be accepted.

| Example | Read by | The test that proves it |
|---|---|---|
| `crates/p-age/contrib/page.json` | `page` | `the_shipped_example_settings_are_read_by_page` |
| `crates/p-age/contrib/site.json`, `crates/p-age/contrib/directory.json` | `page` | `the_shipped_example_site_file_and_directory_are_read_by_page` |
| `crates/p-layer/contrib/p-layer.toml` | `player` | `the_shipped_example_settings_are_read_by_player` |
| `crates/p-act/contrib/service-broker-form.json` | no program of p-layer yet; probe's reader, which is built on the same layer | `the_service_layers_broker_form_example_is_read_by_probe` |
| `crates/p-ledge/contrib/config.json` | `pledge` | `the_shipped_example_settings_are_read_by_pledge` |

**The keys in the examples are placeholders and certify nothing.** They are
public keys of existing test data, none was made for this page: the five
public keys in `crates/p-ledge/testdata/` (`host_ed.pub`, `host_p256.pub`,
`other_key.pub`, `tls_root_key.pub`, `ca_ed.pub`), the certificate
`crates/p-ledge/testdata/tls_root.pem`, and the constant `KEY` of
`crates/p-age/tests/config.rs`. The host names `page.example` and
`player.example` and the group `rt-users` are placeholders too. An
installation replaces every key, name and group.

There is no example of a certificate: a certificate the broker accepts
must be issued by the site CA it is configured with, and no CA key is in
the tree.

## 4. The archive

`sh ci/package/package.sh` on a Debian 13 machine of the guests'
architecture makes `procession-<commit, 12 characters>-<architecture>-linux.tar.gz`
and `SHA256SUMS` (`ci/package/README.md`); the architecture is what
`uname -m` says there (`x86_64`, `aarch64`). No build happens on a guest.
In the archive: the two binaries under `bin`, the unit files, drop-ins and
examples under `contrib`, one directory per crate (`p-layer`, `p-age`, `p-act`),
`BUILD-INFO` with the commit, and a `SHA256SUMS` of its content.

```
sha256sum -c SHA256SUMS
tar -xzf procession-<commit>-<architecture>-linux.tar.gz
cd procession-<commit>-<architecture>-linux && sha256sum -c SHA256SUMS
```

Expect `OK` for the archive, then for every file. Whether an installed
binary is the archive's is decided by its digest: `page --version` and
`player --version` print the crate version (`page 0.0.0`, `player 0.0.0`),
not the commit.

## 5. Keys and certificates

No agent generates, prints or holds any of these. This page names paths and
commands; it holds no key.

| Kind | What | Made by | Lands at |
|---|---|---|---|
| SSH, the site CA for approvals | signs the broker's certificate and the persons' approval-key certificates | the roll-out's gate, once, into its store; never by hand, never on a guest | private half: never on a guest. Public half: `/etc/page/site-ca.pub`, pledge's `broker.site_ca`, later the service's `site_ca` |
| SSH, the broker's signing key | signs clearances and what the broker says in its own name | the roll-out | `/etc/page/private/broker` and `broker.pub` |
| SSH certificate | the broker's own | issued with the site CA | `/etc/page/private/broker-cert.pub` |
| SSH, a person's four keys | delegation, confirmed, automatic, connection | the person, with `pledge keys create` on the Mac | the Mac; the public halves in the site file |
| SSH certificates | a person's `confirmed` and `automatic` keys | issued with the site CA | `/etc/page/certificates/jan-confirmed-cert.pub`, `jan-automatic-cert.pub` |
| SSH, the host key of the p-layer guest | certifies the service's key | the guest's own, Ed25519 or ECDSA P-256 | the guest; the public half in the site file's `hosts` |
| X.509, the TLS root | what pledge, pact and the service verify a TLS certificate with | the site's TLS authority | `/etc/fundament/tls/ca.pem` on the guests; pledge's `tls_root` on the Mac |
| X.509, a host's TLS pair | the broker's listener (and the service's, reserved) | the site's TLS authority, the key made on the host | `/etc/fundament/tls/host.key`, `host.pem` |

What the code asks of the site CA and its certificates:

- The CA key is an SSH key of type `ssh-ed25519` or `ecdsa-sha2-nistp256`;
  no other type is read (`SUPPORTED_KEYS` in `crates/p-act/src/sign.rs`).
  The same holds for every key it certifies. It is the anchor for
  signatures only, never the TLS root: pledge refuses a `site_ca` that is
  the key of its `tls_root`.
- A certificate is an OpenSSH **user** certificate with **exactly one
  principal**, **no critical option and no extension**, issued by that CA
  and no other. The principal is `broker` for the broker's own,
  `<person>:confirmed` or `<person>:automatic` for a person's approval key
  (`jan:confirmed`, `jan:automatic`). `broker` and `hosts` cannot be a
  person's name.
- The key id (`-I`) is read and shown and decides nothing. Any text does.
- Validity: a certificate must be valid at the moment it is used, that is
  all. No least or greatest lifetime is demanded, of the broker's own or of
  a person's. The broker checks its own at start and once a minute; when it
  ends the broker stays up, vouches for nothing, and `page status` exits 7.
- Where each is read from: the broker's own from `<broker_key>-cert.pub`
  beside its key, by the broker's account; a person's from a file ending
  in `-cert.pub` in the `certificates` directory, the directory and the
  file owned by root or the broker's account with no write bit for group
  or others, a symbolic link refused; the person, the purpose and the key
  are taken from the certificate, never from the file's name, and the key
  must be the one the site file lists for that person and purpose. pledge
  reads no certificate file: the broker carries the person's certificates
  to it.

How such a certificate is issued, in the form the tests of this repository
issue theirs; whoever holds the CA key runs it:

```
ssh-keygen -q -s <site CA private key> -I broker -n broker -V <validity> -O clear <broker.pub>
ssh-keygen -q -s <site CA private key> -I jan-confirmed -n jan:confirmed -V <validity> -O clear <jan's confirmed key>.pub
ssh-keygen -q -s <site CA private key> -I jan-automatic -n jan:automatic -V <validity> -O clear <jan's automatic key>.pub
```

Each writes `<name>-cert.pub` beside the public key given. `-O clear` is
required: without it ssh-keygen adds extensions and the certificate is
refused. `<validity>` is ssh-keygen's own form (the check script of the
administrators' group uses `-1d:+30d`). The X.509 side has no command in
this tree: the root and the host pairs come from the site's TLS authority.
The broker's TLS certificate must be valid for the name pledge is given as
`server_name` (the host part of `address` if that is absent).

## 6. Checking a settings file without serving

No such command exists for the two programs of the guests.

- `page` has the verbs `serve`, `init`, `block`, `unblock`, `withdraw`,
  `status` (and `load`, `delegations`, `log`, which answer "not implemented
  yet"). `status` asks a running broker.
- `player` has the one subcommand `serve`.
- `p-usher` has one (`p-usher --check`); it is not part of this
  installation.

What can be run after writing the files: the smoke step of section 7 before
the units exist, and after a start `systemctl is-active`, the journal line
and `page status` with its exit code.

## 7. The smoke step: each binary once, by hand

After the guests exist and before anything is installed: does the binary
run on this guest, and does it read its files. As root, in the unpacked
archive. Nothing is installed, and everything made is removed at the end.

### `player`, on the p-layer guest

```
mkdir -m 0700 /root/player-smoke
sed 's|^socket = .*|socket = "/root/player-smoke/run/p-layer.sock"|' ./contrib/p-layer/p-layer.toml > /root/player-smoke/p-layer.toml
bin/player --version
bin/player serve --config /root/player-smoke/p-layer.toml
```

- `--version` prints `player 0.0.0`.
- `serve` prints `player: serving on /root/player-smoke/run/p-layer.sock`
  and stays in the foreground. That line comes before the socket is bound;
  if it is followed by `player: ...: cannot bind the socket: ...` and the
  prompt, it did not start (exit code 3).
- In a second terminal on the guest:
  `curl --unix-socket /root/player-smoke/run/p-layer.sock http://localhost/api/host`
  prints one JSON object with `schema_version` and `cpus`.
- Stop it with Ctrl-C: it exits 0 and removes the socket.
- Remove: `rm -rf /root/player-smoke`.

### `page`, on the broker guest

The throwaway settings name the example site file and directory, the
guest's own TLS pair, and, as a stand-in for the site CA's public half,
the guest's SSH host public key (a public key file that is there; it
certifies nothing here). No broker key is given, so the broker starts and
says that it has no certificate of its own: that is the expected state of
this step.

```
mkdir -m 0700 /root/page-smoke
cp ./contrib/p-age/site.json ./contrib/p-age/directory.json /root/page-smoke/
cat > /root/page-smoke/page.json <<'EOF'
{
  "site": "/root/page-smoke/site.json",
  "listen": ["127.0.0.1:8443"],
  "tls_cert": "/etc/fundament/tls/host.pem",
  "tls_key": "/etc/fundament/tls/host.key",
  "broker_key": "/root/page-smoke/broker",
  "site_ca": "/etc/ssh/ssh_host_ed25519_key.pub",
  "state_dir": "/root/page-smoke/state",
  "log": "/root/page-smoke/log.jsonl"
}
EOF
bin/page --version
bin/page init --config /root/page-smoke/page.json
bin/page serve --config /root/page-smoke/page.json
```

- `--version` prints `page 0.0.0`.
- `init` prints `page init: the register is made`.
- `serve` prints, on standard error,
  `page: ready: the administrators' socket and the listeners are up` and
  stays in the foreground. Before that line it may print lines about the
  broker's certificate and the directory. If it ends instead, the line
  starts with `page serve:` and names what it could not use (the settings,
  the site file, a TLS file, the register, the site CA's key); exit code 1.
- In a second terminal on the guest:
  `bin/page status --config /root/page-smoke/page.json` answers with the
  list of what holds and exits 7 (no valid certificate of its own). Exit 3
  would mean no broker answers.
- Stop it with Ctrl-C.
- Remove: `rm -rf /root/page-smoke`.

This step for `page` is written from the code and has not been run: that
the broker starts without its key and certificate, and what `status` then
prints, is read in `crates/p-age/src/core.rs` and `crates/p-age/SPEC.md`.

## 8. The broker guest, in order

As root on the guest, with the archive unpacked and `cd` into its
directory. Each step is what a roll-out does; the commands are the hand
form.

1. Groups and the account.

   ```
   groupadd --system page-admins
   useradd --system --no-create-home --shell /usr/sbin/nologin page-svc
   usermod -aG page-admins page-svc
   usermod -aG fundament-tls page-svc
   usermod -aG page-admins jan
   ```

   Expect no output. `id page-svc` then lists `page-svc`, `page-admins` and
   `fundament-tls`. The last line makes `jan` an administrator of the
   broker; it needs the account `jan` on this guest.

2. The binary and the unit.

   ```
   install -o root -g root -m 0755 bin/page /usr/local/bin/page
   install -o root -g root -m 0644 ./contrib/p-age/page.service /etc/systemd/system/page.service
   ```

3. The directories.

   ```
   install -d -o root -g root -m 0755 /etc/page /etc/page/certificates
   install -d -o page-svc -g page-svc -m 0700 /etc/page/private
   install -d -o page-svc -g page-svc -m 0700 /var/lib/page
   ```

4. The files, each with the owner and mode of section 2: the settings
   (`install -o root -g root -m 0644 ./contrib/p-age/page.json /etc/page.json`),
   the site file, `directory.json`, the site CA's public half, the persons'
   certificates, the broker's key with its public half and its certificate.
   The TLS files are at the product's paths already.

5. The register, once. A missing register refuses every start by design,
   and an existing one is never made again (`page init` refuses).

   ```
   su -s /bin/sh -c "cd / && /usr/local/bin/page init" page-svc
   ```

   Expect `page init: the register is made`. A roll-out runs this only
   when `/var/lib/page/register.json` does not exist.

6. Start.

   ```
   systemctl daemon-reload
   systemctl enable --now page.service
   systemctl status page.service --no-pager
   journalctl -u page.service --no-pager -n 20
   ```

   Expect `active (running)` and, in the journal, the line
   `page: ready: the administrators' socket and the listeners are up`.
   Only that line says that the broker serves; systemd reports the unit
   started as soon as the program runs.

7. The first check, as `jan`, without sudo:

   ```
   /usr/local/bin/page status
   ```

   Expect exit code 0, a line `administrators: group page-admins (gid N)`,
   a line `directory: source model, as of ...`, and the broker's
   certificate with its days left. The exit codes: 0 in order; 3 no broker
   answers (not running, or the caller is not in `page-admins`); 5
   degraded (the register cannot be stored, or no valid `directory.json`);
   6 an enabled person has no valid certificate for a purpose; 7 the broker
   has no valid certificate of its own. Run as root it works and says
   `page: recorded as root; run without sudo to be recorded by name`.

After the first start `ls -ld /var/lib/page` shows `drwx--x---` with the
group `page-admins`, and `admin.sock` in it `srw-rw----`.

What needs a restart (`systemctl restart page.service`): a changed
settings file, site file or `directory.json`, a renewed TLS pair. What
does not: a certificate added to or removed from `/etc/page/certificates`
(read again within a minute).

## 9. The p-layer guest, in order

As root on the guest, in the unpacked archive.

1. The binary, the unit, optionally the settings.

   ```
   install -o root -g root -m 0755 bin/player /usr/local/bin/player
   install -o root -g root -m 0644 ./contrib/p-layer/p-layer.service /etc/systemd/system/p-layer.service
   install -o root -g root -m 0644 ./contrib/p-layer/p-layer.toml /etc/p-layer.toml
   ```

2. Start.

   ```
   systemctl daemon-reload
   systemctl enable --now p-layer.service
   systemctl status p-layer.service --no-pager
   ls -ld /run/p-layer /run/p-layer/p-layer.sock
   curl --unix-socket /run/p-layer/p-layer.sock http://localhost/api/host
   ```

   Expect `active (running)`; the directory `drwxr-xr-x root root`, the
   socket `srw-rw-rw- root root`; from curl one JSON object with
   `schema_version` and `cpus`. The journal line
   `player: serving on /run/p-layer/p-layer.sock` is written before the
   socket is bound; the socket and the answer are the proof. Exit code 3
   of the daemon means a refused settings file or a socket that could not
   be bound, and the unit does not restart on it.

3. The account of the person: `jan`, an ordinary login, with the uid the
   site's person row states.

4. The service process, its unit, settings, key and timer: **reserved**,
   section 2. Not built.

## 10. The first checks a person does

1. On the Mac, as `jan`:

   ```
   ssh -L 8080:/run/p-layer/p-layer.sock jan@<p-layer guest>
   ```

   and in a browser on the Mac `http://localhost:8080/`. Use `localhost`
   (or `127.0.0.1`, `[::1]`); under another name the daemon answers 403.
   Expect four pages: `/` Host (a map of the CPUs with their busy share,
   the load), `/threads` (every thread of the guest with policy, priority,
   affinity, command line, and a filter form), `/irqs`, `/kernel`. A page
   shows the reading of the moment it was asked for; reload it for a new
   one. In a container the IRQ and Kernel pages show the node's interrupts
   and command line, and Threads shows the guest's processes only.
2. On the Mac, with `pledge serve` running and its `config.json` naming the
   broker: pledge says that it is connected and shows the standing. On the
   broker guest `page status` still exits 0.
3. On the broker guest, as `jan`: `page block jan` prints
   `blocked and stored: jan`, pledge on the Mac shows the block,
   `page unblock jan` lifts it. `/var/lib/page/register.json` names the uid
   and the account that blocked.
4. A call through `pact` to p-layer: waits for the service process.

## 11. Undo

Broker guest, as root:

```
systemctl disable --now page.service
rm -f /etc/systemd/system/page.service
rm -rf /etc/systemd/system/page.service.d
systemctl daemon-reload
rm -rf /var/lib/page /var/log/page /etc/page /etc/page.json /usr/local/bin/page
userdel page-svc
groupdel page-admins
```

This removes the register with every block and delegation in it, and the
broker's key. p-layer guest, as root:

```
systemctl disable --now p-layer.service
rm -f /etc/systemd/system/p-layer.service /etc/p-layer.toml /usr/local/bin/player
rm -rf /etc/systemd/system/p-layer.service.d
systemctl daemon-reload
```

`/run/p-layer` goes with the unit. The TLS files, the group `fundament-tls`
and the account `jan` are not this installation's and stay.

## 12. Unit sandboxing

The two units carry no sandboxing line, because such lines need mount
namespaces and a unit that asks for them does not start in an unprivileged
container without nesting. The drop-ins beside the units hold them; install
one as `hardening.conf` in the unit's drop-in directory where the guest has
nesting, then `systemctl daemon-reload` and restart the unit. If the unit
then fails with `status=226/NAMESPACE`, the guest does not support them:
remove the drop-in. Neither drop-in has been tried anywhere.

## 13. Differences to settle

Where the code today and what the roll-out's side asks do not meet, or a
choice of this page is not backed by a decision. Neither side is bent here.

1. **No check or dry start** (section 6): `crates/p-age/src/main.rs`,
   `crates/p-layer/src/bin/player.rs`. A roll-out can only start the unit
   and read `page status` and the journal.
2. **`--version` does not name the commit** (same two files). The digest
   of the installed file against the archive's `SHA256SUMS` tells builds
   apart.
3. **The administrators' group in the unit.** `page.service` names
   `page-admins` in `SupplementaryGroups`, and the settings name it in
   `administrators_group` (`crates/p-age/src/config.rs`; `resolve_group`
   in `crates/p-age/src/admin.rs` refuses an unknown name, group 0 and the
   account's primary group). A site that wants another name cannot install
   the unit unchanged: it needs a drop-in that sets `SupplementaryGroups`,
   or the name is `page-admins` at every site. Membership of `page-svc`
   through the group database alone has the same effect on the process.
4. **A changed site file or `directory.json` needs a restart.** `page load`
   is not built (`crates/p-age/src/main.rs`); the broker reads both at
   start. The same holds for a renewed TLS pair: the two files are read
   once at start.
5. **The site file's form.** The built broker reads the stage 2 form of
   section 2 (`SiteFile` in `crates/p-age/src/site.rs`): lists, no
   `services`, no `ca`, no `settings`. `crates/p-age/SPEC.md` says the
   forms freeze with stage 3.
6. **The anchors are paths for a service and values for pledge.** A
   service's `broker.tls_root` and `broker.site_ca` name files
   (`BrokerBlock` in `crates/p-act/src/service/settings.rs`); pledge's
   hold the PEM text and the key line (`BrokerEntry` in
   `crates/p-ledge/src/config.rs`).
7. **The change socket.** The roll-out's side asks for a socket owned by
   root, mode 0660, with a group whose only member is the service account,
   the names written into the daemon's settings. The daemon has no such
   socket and no settings key for it: `Config` in
   `crates/p-layer/src/config.rs` refuses an unknown key, and
   `crates/p-layer/src/server.rs` binds the view socket only. The tool
   side's own sketch was a socket owned by the service account, mode 0600.
   Which of the two, and the key names, are open.
8. **The ports.** 8443 for the broker is this page's choice (`listen` has
   no default); 8444 for the service is reserved without a decision.
9. **Every reserved name of section 2** is this page's proposal, not a
   decision: the account `player-svc`, the group `player-change`, the unit
   names, `/etc/player.json`, `/etc/player/`, `/var/lib/player/used`.
10. **`page serve` ends in order on SIGINT only**
    (`crates/p-age/src/main.rs`), so the unit sets `KillSignal=SIGINT`.
11. **Where a binary is installed.** This page fixes `/usr/local/bin` for
    `player` and `page`. The shipped units of the other crates are not
    uniform: `crates/p-usher/contrib/p-usher.service` uses `/usr/local/bin`,
    `crates/p-lace/contrib/p-lace.service` uses `/usr/bin`.
12. **The log is a file the broker appends to and never rotates**
    (`FileLog` in `crates/p-age/src/log.rs`). It opens the file once at
    start, so a rotation needs a restart.

## 14. Not verified

- No unit was started; `systemd-analyze verify` was not available where
  the units were written. The example files are read by their programs'
  readers in tests (section 3), on a Mac.
- How systemd treats `/var/lib/page` at a second start, after the broker
  made it 0710 for `page-admins`: the unit asks for 0700, the broker
  accepts 0700 and its own 0710, and refuses 0710 with another group. If a
  restart fails with a message about the mode of `/var/lib/page`, this is
  the place.
- The smoke step of `page` (section 7).
- The archive was never made on Linux, and no check of this repository has
  built for x86-64 Linux.
- TLS between the guests and from the Mac; pledge against a broker on
  another machine.
