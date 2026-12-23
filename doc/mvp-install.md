# Installing the first cut: names, files and the order of first start

*Runbook.*

What is installed where for the first cut of the user test: the broker
`page` on one guest, p-layer on a second, `pledge` and `pact` on the
person's Mac. It is written so that a roll-out can be built against it: every
path, account, group, mode, unit name and file format is either taken from
the code as it is, or marked **reserved** (a name fixed here for a piece
that is not built). A person can follow it by hand.

Section 15 says what has run and what has not. A Linux binary has been
built (the x86_64 archive of section 4); that a unit of this page ran on a
host is not recorded here.

The gate (probe stage 1, once, in a container of its own) is not part of
this document. Its stage scripts build probe with test verbs, because the
gate is a test; what stays installed for the user test is built without
them, and `ci/package/package.sh` refuses to package a build that has them.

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
    svc["player service serve (player-svc)"]
  end
  pledge -- "TLS 1.3, port 8443" --> page
  svc -- "TLS 1.3, port 8443" --> page
  pact -- "TLS, port 8444" --> svc
  svc -- "GET of the views, /run/p-layer/p-layer.sock" --> player
  svc -. "POST /act, /run/p-layer/change.sock" .-> player
  browser -- "ssh -L to /run/p-layer/p-layer.sock" --> player
```

The dotted line, the change socket, carries the acts of the service's
change tools (`POST /act`). The daemon binds it only when its settings
name the socket's account and group, and acts only for members of
`user_group`. The deployment's role writes all three (section 10); that is
what a site built on the deployment project does, not procession's
contract. Both guests
are unprivileged Debian 13 containers. The person is the login `kim`: the
same string in the site file, in `directory.json`, in the certificates'
principals, and as the Unix account on the p-layer guest.

## 2. The names

One place for both guests: binaries in `/usr/local/bin`, units in
`/etc/systemd/system`, copied unchanged from the archive (section 4). The
names of this section, the reserved ones and the two ports included, were
accepted by fundament on 2026-11-24.

### The broker guest

| What | Name | Owner, group, mode | From |
|---|---|---|---|
| binary | `/usr/local/bin/page` | root, root, 0755 | `ExecStart` of the unit |
| unpacked archive | under `/usr/local/lib/releases`, the release root of both roles | root, root | kept there by the roll-out; nothing in the binaries looks for it |
| account | `page-svc`, a system account, no login shell, no home; primary group `page-svc` | | the unit; the broker refuses its own primary group as the administrators' group |
| administrators' group | the site's group of administrators; `page-admins` in the examples. Members: the administrators. The broker's process carries it as a supplementary group; `page-svc` is no member in the group database | | `administrators_group` in the settings, and the same name in the drop-in below |
| drop-in for that group | `/etc/systemd/system/page.service.d/administrators.conf`: the two lines `[Service]` and `SupplementaryGroups=<the group>`; only where the settings name a group | root, root, 0644 | written by the roll-out, or by hand (section 9); the shipped unit names no group, since a unit that names a group the host lacks does not start |
| unit | `page.service` | root, root, 0644 | `crates/p-age/contrib/page.service` |
| drop-in, optional | `/etc/systemd/system/page.service.d/hardening.conf` | root, root, 0644 | `crates/p-age/contrib/page-hardening.conf` |
| settings | `/etc/page.json`, JSON, one object | root, root, 0644 | the default of `page serve` and of the administrator's verbs; `--config FILE` names another |
| site file | `/etc/page/site.json`, JSON | root, root, 0644 | `site` in the settings |
| directory | `/etc/page/directory.json`, JSON | root, root, 0644 | always beside the site file under this name; no setting |
| approvals CA, public half | `/etc/page/site-ca.pub`, one public key line | root, root, 0644 | `site_ca` |
| persons' certificates | `/etc/page/certificates/`, files `<login>-<purpose>-cert.pub` | root, root, 0755; files 0644 | `certificates`; only names ending in `-cert.pub` are read |
| broker key | `/etc/page/private/broker`, with `broker.pub` and `broker-cert.pub` beside it | directory `page-svc`, `page-svc`, 0700; the key 0600, the two others 0644 | `broker_key`; the two other names are derived from it |
| TLS directory | `/etc/page/tls` | root, root, 0755 | made by hand, section 6; a roll-out takes the pair from the site's own CA (section 14, point 6) |
| TLS certificate | `/etc/page/tls/host.pem`, PEM, the chain, the server's certificate first | root, root, 0644 | `tls_cert` |
| TLS key | `/etc/page/tls/host.key`, PEM, one private key | `page-svc`, `page-svc`, 0600 | `tls_key`; the service account's own file, on both guests (settled for this installation; section 14, point 1) |
| TLS root | `/etc/page/tls/ca.pem`, PEM | root, root, 0644 | not read by the broker; the third path a roll-out takes, and what `openssl s_client` checks with |
| state directory | `/var/lib/page` | `page-svc`, `page-svc`, 0700 as the installer makes it; `page-svc`, the administrators' group, 0710 once the broker has run | `state_dir`; made once by the installer, by no line of the unit, so that systemd leaves its mode and group alone |
| register | `/var/lib/page/register.json` | `page-svc`, `page-svc`, 0600 | made by `page init`, once |
| administrators' socket | `/var/lib/page/admin.sock` | `page-svc`, `page-admins`, 0660 | made by the broker at each start |
| list of services | `/var/lib/page/services.json`, 0600, made by the broker when the first service enters itself | | a missing one is an empty list; one that cannot be read whole refuses the start |
| log | standard error, one JSON line per request, kept by the journal of `page.service` | | `log` is `"stderr"`; no log file and no log directory. Read it with `journalctl -u page.service`: an entry is a line that starts with `{`, what the broker says to the operator starts with `page` |
| listener | TCP 8443 on every address, TLS 1.3 only | | `listen` in the settings, a list of `host:port`; the port is this document's choice, the code has no default |
| needs | `/usr/bin/ssh-keygen`, OpenSSH 8.9 or later (the version from `ssh -V` beside it), owned by root with every directory above it; on Debian 13 the package `openssh-client`. Also `sudo`, through which the roll-out runs commands as `page-svc` | | the broker signs and verifies with it and with nothing else, at that fixed path, never through `PATH`. Without it the broker starts but can verify and sign nothing, and `page status` reports the condition `ssh-keygen-unusable` with exit 7 |

The broker's settings, `crates/p-age/contrib/page.json`, as installed:

- Required: `site`, `listen` (at least one address), `tls_cert`, `tls_key`,
  `broker_key`, `state_dir`, `log`, `site_ca`. Optional: `certificates`,
  `administrators_group`, `client_release`, and `waiting_per_agent` (5),
  `max_connections` (512), `max_connections_per_address` (64). An unknown
  member, a member twice, anything that is not one object: refused.
- `client_release` (`tag`, and `sha256` as `sha256:` and 64 hex digits) is
  the release of pledge the site has pinned; the broker names it to every
  pledge, and it decides nothing. The example has none. **A pledge built before
  the member existed refuses every standing that has it**, so it is set only
  once every person's pledge is from this commit or later.
- The file must be a regular file owned by root or the broker's account,
  with no write bit for group or others. The same rule holds for the site
  file, `directory.json`, the approvals CA's public half, the certificates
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
  SSH host public key. It may be empty (`"hosts": []`, the broker starts);
  a missing `hosts` member is refused.
- `groups` is a list of names and may be empty or absent.
- A person's `name` is a login: `[a-z_][a-z0-9_-]{0,31}`, the whole
  string. One person outside it makes the broker refuse the whole site
  file, and with it the start: ``page serve: the site file: `<name>` is not
  a person's name, the login of a Unix account (1 to 32 characters
  [a-z_][a-z0-9_-], the first not a digit or '-')``. pledge does not start
  with such a `person` either.
- A host's name is `[A-Za-z0-9._-]`, at most 64 characters.
- Every name appears once.

The host's name. The broker takes the host from the call and looks it up in
`hosts` exactly, byte for byte: no case folding, nothing done with a
trailing dot. It verifies the request under the principal
`<service>@<host>`, with that host's key as the authority. The service
refuses a call whose host is not its own `host` setting. A host's name is
1 to 64 bytes of `[A-Za-z0-9._-]`; a bare name without a dot is taken.
Nothing compares it with a DNS or TLS name. So these four are the same
bytes: the host's name in the site file, the service's `host` setting, the
`@host` part of the principal of the service key's certificate, and the
host the agent's bundle gives for the service. The DNS name clients dial
and the name in a TLS certificate are separate and may differ.

`directory.json`, `crates/p-age/contrib/directory.json` as the example:

- All five members are required: `v` (1), `source` (`model`, `freeipa` or
  `hosted-ldap`), `as_of` (UTC to the second, not more than 60 seconds
  ahead of the broker's clock), `active` (a list of names), `members` (a
  mapping from a group to names; a name there must be in `active`). No
  other member: an unknown one is refused. `blocked` and `groups` are not
  members, and a file that has either is invalid.
- A person is enabled exactly if the site file has the row and `active` has
  the name. A name in `active` that is no person of the site file is
  ignored and only counted: `page status` lists it, and one log entry at
  start counts it (`directory-sets:names=N,...`; with `log` `"stderr"` that
  is a line on standard error, in the journal). So `active` holds only
  persons of the site file. Without a valid `directory.json` the broker
  starts, admits nobody, and `page status` exits 5.
- The running broker takes a changed file within about a minute
  (`crates/p-age/SPEC.md`, "While the broker runs"). `as_of` ages the file
  only where the configuration has `directory_max_age_seconds`; the
  configuration of this cut has none, so a value that stays while the
  content stays is taken, and an `as_of` weeks old needs nothing. An
  `as_of` more than 60 seconds ahead of the broker's clock makes the file
  refused, not the start: a broker that starts with it runs as without a
  directory (nobody admitted, `page status` exits 5). The time a roll-out
  writes must therefore not be ahead of the guest's clock.

### The p-layer guest

| What | Name | Owner, group, mode | From |
|---|---|---|---|
| binary | `/usr/local/bin/player` | root, root, 0755 | `ExecStart` of the unit |
| account | root; none is made | | the unit |
| unit | `p-layer.service` | root, root, 0644 | `crates/p-layer/contrib/p-layer.service` |
| drop-in, optional | `/etc/systemd/system/p-layer.service.d/hardening.conf` | root, root, 0644 | `crates/p-layer/contrib/p-layer-hardening.conf` |
| settings, optional | `/etc/p-layer.toml`, TOML; a missing file means the defaults | root, root, 0644 | `crates/p-layer/contrib/p-layer.toml`; the default path of `player serve`, `--config PATH` names another |
| runtime directory | `/run/p-layer` | root, root, 0755 | `RuntimeDirectory` of the unit; the daemon refuses a directory that is not its own uid's or has a write bit for group or others, and one with an ancestor that is neither root's nor its own uid's, or that group or others may write and that is not sticky |
| view socket | `/run/p-layer/p-layer.sock` | root, root, 0666 | made by the daemon; the mode is the daemon's and is not to be changed |
| listener | none by default; `listen` in the settings opens a read-only TCP listener on a loopback address only | | |
| state | none | | |
| TLS files | none; the root daemon reads no TLS file | | |
| a person's account | `kim`, an ordinary login with the uid of the site's person row | | the name rule: the person's name is the login |
| needs | `/usr/bin/ssh-keygen` as on the broker guest (`openssh-client`); `sudo`, through which commands run as `player-svc` | | not used by the root daemon; `player service` signs and verifies with it through the shared service layer, at the same fixed path |

What the root daemon can do in this guest, from a hand check in an
unprivileged Debian 13 container on the node (2026-11-24): a root process
may set the affinity of another account's thread and raise its nice value;
lowering nice ("Permission denied") and a realtime policy ("Operation not
permitted") are refused. So the first user test changes affinity and nice
upward only. That is accepted for this installation.

The settings keys: `socket`, `listen`, `sample_interval` (a duration such
as `"1s"`), `user_group` (who may have their own threads changed; unset:
nobody); `admin_group` and `[[debug_wrapper]]` are read, checked and
without effect. An unknown key is refused. The file is
owned by root or the daemon's user with no write bit for group or others.

**The service `player`.** Signed calls reach p-layer through
`player service`, a subcommand group of the same binary: the archive's
`player` is built with the cargo feature `service` (section 4). It runs
under its own account beside the root daemon, alone listens with TLS and
dials the broker, and offers the views and three change tools; a change
goes to the daemon's change socket as `POST /act`
(`crates/p-layer/README.md`, "Changing a thread").

Which account runs which: `serve`, `check` and `status` run as
`player-svc` (`sudo -u player-svc /usr/local/bin/player service check
--config /etc/player.json`, and the same for `status`; `serve` through
its unit's `User=`); `setup` runs as root. Why: the TLS key
`/etc/player/tls/host.key` is `player-svc`'s at 0600, and the shared layer
reads it with `read_secret_checked` (in `read_pair`,
`crates/p-act/src/service/http_tls.rs`), whose rule
(`check_secret_owner_and_mode` in `crates/p-ermit/src/settings.rs`) takes
a key owned by root or by the running user only, so root is refused a key
it does not own; `setup` reads the host key, which is root's at 0600.

- `player service serve [-c PATH]` (default `/etc/player.json`): the
  service. It refuses to start as root (real or effective uid 0), reads the
  settings, the two anchors and the service key, sets the used-identifier
  directory to 0700 and purges its old entries (it would make a missing one
  only where its account may write the parent, which under a root-owned
  `/var/lib/player` it may not: the roll-out makes it for the account),
  binds `listen`, and serves MCP over
  HTTP, over HTTPS with `tls_cert` and `tls_key`. Approvals come from the
  broker only. Exit 3 when it cannot start.
- `player service check [-c PATH]`: reads and checks what `serve` would,
  the settings file, the two anchors, the TLS pair and the service key with
  its certificate, that the used-identifier directory exists, and, with
  `url` and `host_cert`, that the service's entry in the broker's list can
  be made and would be good; binds and makes nothing; exit 0 or 3. It says
  in one line what it did not check:
  binding `listen`, reaching the broker, the daemon's socket, the account
  it runs as and whether that account owns the used directory.
- `player service status [-c PATH]`: whether the service is ready, asked
  from outside the process: the daemon answers `GET /api/host` with 200 on
  `daemon_socket`, the broker settings load, and something accepts on
  `listen` (on loopback for an unspecified address). `serve` binds only
  after it has loaded its settings and built its broker link. Exit 0 ready,
  3 not ready with the first reason. Whether the broker can be reached is
  not known before a call: the link connects per call. With `url` and
  `host_cert` a second line says whether the service is in the broker's
  list of services, or why not; it changes no exit code.
- `player service setup [--if-due] [-c PATH]`: as root, makes the service
  key `/etc/player/service-key` (0600, root's when made) and its
  certificate as `player@<host>` from the host key `host_key`, valid 30
  days; with `--if-due` only when 10 or fewer days remain or there is no
  valid certificate for the key by the host key. It knows the host key by
  its public half beside it, `<host_key>.pub`: without that file it fails
  (exit 3), and renews only what is due for another reason. A renewal keeps
  the key and gives the new certificate (0644) to the key's owner, so after
  the first setup one `chown player-svc: /etc/player/service-key` holds for
  good. The running service needs no restart after a renewal: it reads the
  certificate from disk at every signature, and the TLS pair again every 60
  seconds.
- **The tools.** `player_host`, `player_irqs`, `player_kernel`, rated
  exposure open, damage none, disruption none: under the default ceilings
  pledge approves them with the automatic key, without a dialog.
  `player_threads`, rated exposure internal, damage none, disruption none:
  asked, unless the person raised the automatic ceiling's exposure to
  internal. None is at the top of a scale, so none needs a confirmed
  approval. `player_threads` takes `kind=`, `cpu=`, `policy=`, `text=`,
  each at most once; the others take nothing; any other argument is refused
  before anybody is asked. An approved call is a `GET` of the daemon's
  route over its socket. **Through the service the threads view holds only
  the threads of the person's own processes**: those whose uid's account
  name is the call's person, byte for byte; a uid with no account name is
  nobody's, its `unreadable` list is emptied, and `person` names whose view
  it is. Host, IRQs and kernel are host-wide. A daemon that is not there
  ends the call `unavailable` (nothing was sent), the socket is named in the
  service's journal, and the service stays up. The change tools `player_set_affinity`,
  `player_set_nice` and `player_set_policy` take `tgid`, `tid`,
  `start_time`, `comm`, `from` and `to`, and rate exposure open, damage
  recoverable, disruption brief; a policy into realtime, to a higher
  realtime priority, or fifo and rr swapped rates disruption outage, which
  always needs a confirmed approval (the operator's ratings of
  2026-11-26).
- The service's name. A service names itself in code, not in a settings
  file: it is what the service gives as its name to the shared layer
  (`Actions::name` in `crates/p-act/src/service/core.rs`; probe's is the
  constant `SERVICE_NAME`, `probe`). That one string is the `service.name`
  of a call, the principal `<name>@<host>` of the service's certificate,
  the `name` of the entry in pledge's `services`, and the MCP server name.
  For p-layer it is `player`.
- **The settings, `/etc/player.json`**, one JSON object read under p-act's
  rules (root's or the reader's, no write bit for group or others; an
  unknown member refused, every member of the local form included). The
  broker form of the shared layer, the two of the service's entry and
  p-layer's own two members;
  `crates/p-layer/contrib/player.json` is the example:

  | Member | Default | What |
  |---|---|---|
  | `host` | none: required | the site file's name for this host, byte for byte; no fallback to the system's name |
  | `service_key` | `/etc/player/service-key` | the key; its certificate is `service-key-cert.pub` beside it |
  | `used_dir` | `/var/lib/player/used` | the used-identifier directory |
  | `listen` | `127.0.0.1:8444` | an IP literal and a port; anything but loopback is refused without both `tls_cert` and `tls_key` (the shared layer's rule, `HttpSettings::configured`, naming `listen`) |
  | `tls_cert`, `tls_key` | none | both or neither, absolute paths |
  | `max_waiting` | 16 | calls rated, waiting or performed at once |
  | `broker` | none: required | `address` (`host:port`), `server_name`, `tls_root` (a PEM file of one certificate), `site_ca` (a file of one public key line); both files read once at start |
  | `daemon_socket` | `/run/p-layer/p-layer.sock` | the daemon's socket whose `GET` routes the views are |
  | `host_key` | `/etc/ssh/ssh_host_ed25519_key` | the host key `setup` certifies the service key with; `setup --if-due` reads its public half beside it, with `.pub` behind the name |
  | `url` | none | where agents reach the service, `https` with a DNS name, with the path `/mcp`: pledge gives it to an agent as the URL, once it verified the entry; where `services` is written by hand, what that has as `url`. Both or neither with `host_cert`; with both the service enters itself in the broker's list of services, with neither it sends nothing |
  | `host_cert` | none | the host's SSH host certificate, an absolute path: one line, for the key of `host_key`, with `host` among its principals, issued by the site's SSH CA. root's, readable by `player-svc`, no write bit for group or others (0644) |

- **Where the host's certificate is.** The converge of a site with an SSH CA
  writes it; OpenSSH's own name for it, and the example's, is
  `/etc/ssh/ssh_host_ed25519_key-cert.pub`, beside the key. A renewed one
  needs no restart: the service looks at it, and at its own certificate,
  every 60 seconds and enters itself again when one has changed. A site
  without an SSH CA leaves both members out.
- **The order.** The broker is upgraded before a service that enters itself
  (an older one answers `error` `malformed-line`, which is a line in the
  service's log and nothing else). **Every person's pledge is upgraded before
  the first service enters itself**: a pledge built before ends its connection
  at a `carried` with `host_cert`, again at every sign-in. One with no
  `broker.ssh_ca` in its `config.json` ignores the entries.

The names below were reserved by this document; the service confirms them.

| What | Name |
|---|---|
| account | `player-svc`, a system account, primary group `player-svc`; member of the change socket's group (reserved), of no other group |
| unit | `p-layer-agents.service` (`crates/p-layer/contrib/p-layer-agents.service`; drop-in `p-layer-agents-hardening.conf`): `player service serve` as `player-svc`, after `p-layer.service` |
| setup unit and timer (the service key's certificate, from the host key) | `p-layer-agents-setup.service`, `p-layer-agents-setup.timer` (drop-in `p-layer-agents-setup-hardening.conf`): `player service setup --if-due` as root, daily |
| settings | `/etc/player.json`, JSON, root's, 0644 |
| service key and its certificate | `/etc/player/service-key`, `player-svc`'s after the first setup, 0600; the certificate beside it, 0644 |
| approvals CA, public half | `/etc/player/site-ca.pub` |
| used-identifier directory | `/var/lib/player/used`, `player-svc`, 0700, made by the roll-out; with `url` and `host_cert` it also holds `broker-entry.json`, how entering ended the last time |
| change socket (`POST /act`) | `/run/p-layer/change.sock`: root's, group `player-change`, 0660, `player-svc` the only member of that group. The daemon admits exactly the uid of the configured account. Two settings of the daemon, the account and the group (`change_socket_account`, `change_socket_group`), looked up by name at start; an unknown name, uid 0 or gid 0 stops the start and fails `player check`; without them no change socket is bound. Confirmed by the designer |
| listener | TCP 8444, TLS; set by `listen` in the service's settings |
| TLS files | `/etc/player/tls/host.pem`, `host.key`, and `ca.pem` as `tls_root`; the key `player-svc`'s own, 0600, the two others root's, 0644 |

No sudo rule exists or is needed on either guest: the roll-out's
`sudo -u page-svc` and `sudo -u player-svc` run as root, which Debian's
default rule covers. A command run as a service account always takes the
form `sudo -u <account> /usr/local/bin/<binary> ...`, without `-g`; the
roll-out's roles refuse `runuser` and `su`.

### The person's Mac

Not a host of the roll-out. `pledge`, `pact` and `preserve` come from the
darwin archive of a release, `procession-<commit12>-arm64-darwin.tar.gz`.
GitHub's hosted macOS runner gave the release workflow's macOS job no runner
(section 15), so the archive is built on a runner on the operator's own Mac:
the workflow's job `build-arm64-darwin` runs `ci/package/mac-dry-run.sh` there,
in the dry run, in an account of its own that holds no credential, and builds
the archive once, after the workspace tests and the rest of the Mac's tests. The
operator starts that runner for one run and for nothing else (section 4,
"From a release"); no machine of theirs stays attached to GitHub. The archive
is unsigned, with the linker's ad-hoc signature only: `ci/package/release.sh`
signs exactly that archive in the operator's own account, so that no
certificate and no Apple credential goes into GitHub or to the runner. What a
person's Mac takes is one of two:

- **The signed package.** The operator signs copies of the three, the key
  holder, the dialog program and the apps of pledge and preserve, with their Developer ID and the hardened
  runtime, and makes one signed and notarized package of them with
  `ci/package/sign-mac.sh` (below), published as the release `mac-<tag>`. A
  person opens the package, and it installs the three into `/usr/local/bin`,
  the key holder and the dialog program into `/usr/local/libexec/pledge` and
  the property lists of the launch agents (the key holder's two, `pledge
  serve` and `preserve serve`) into `/Library/LaunchAgents`, with preserve's
  snapshot helper and its launch daemon, and the two apps into `/Applications`
  ("What the package installs", below).
- **The unsigned archive**, as the dry run built it, published as the
  release `mac-unsigned-<tag>`, which has the Mac wheel of the Python package
  `p_ermit` beside it ("The wheel", section 4). What is said below of the
  identifiers and of the keychain's trust holds for the signed programs only.

The `pledge` of a release is built for the package: it has the key holder and
the dialog program built in, and without them it does not start (below, "What
the package installs"). That holds of the unsigned archive's `pledge` as well:
it has no team, so `pledge serve` stops with `key_holder_service needs a pledge
signed by a team`. The unsigned archive is what `sign-mac.sh` signs; a
`pledge` to try without a package is built from the checkout, which keeps the
choice with `config.json`.

For one tag both can exist. `preserve` is built with its
repository engine; that build has not run on a Mac. Building from the checkout
(`cargo build --release -p p-ledge` and
`cargo build --release -p p-act --features pact,pact-tls`) stays as the
developer's way; such a build is unsigned.

**What a site states.** `client_release` (under "The broker guest" above)
names the tag `<tag>` in both cases: it is the tag the source was built
from, which `pledge --version` names
([`approval-formats.md`](approval-formats.md), section 10). The digest, and
the address a person fetches from, are those of what the person takes
(`<owner>/<name>` is the repository on GitHub):

| A person takes | The digest is of | Printed by | The address |
|---|---|---|---|
| the unsigned archive | `procession-<commit12>-arm64-darwin.tar.gz` of `mac-unsigned-<tag>` | `release.sh`, step 8 (by hand: `build-mac.sh`, step 8) | `https://github.com/<owner>/<name>/releases/download/mac-unsigned-<tag>/procession-<commit12>-arm64-darwin.tar.gz` |
| the signed package | `procession-<tag>-arm64.pkg` of `mac-<tag>` | `release.sh`, step 8 (by hand: `sign-mac.sh`, step 8) | `https://github.com/<owner>/<name>/releases/download/mac-<tag>/procession-<tag>-arm64.pkg` |

`release.sh` prints the whole line, `"client_release": {"tag": "<tag>",
"sha256": "sha256:<64 hex digits>"}`, in the run that published, as each of
the two scripts does in a run by hand; each release also has a `SHA256SUMS` with that digest (`mac-unsigned-<tag>` with
the wheel's line too).

**Where the build comes from.** The Mac archive has no attestation, and
neither has the package: an attestation by the runner on the operator's Mac
would vouch for nothing more than that runner, and the signing is not GitHub's.
What vouches for the archive is the dry run: `mac-dry-run.sh` builds the
commit of the candidate in a clean clone, and checks that `BUILD-INFO` names
that commit and the release and that the built pledge says so. The dry run's
job uploads the archive as an artifact, and GitHub records its digest when the
job ends; `release.sh` checks the download against that digest, and
`sign-mac.sh` signs nothing unless its copy has the digest the dry run
recorded. What vouches for the package is, besides, the Developer ID signature
and the notarization. The runner's account could change what the job builds
while the job runs; after the job ends it can change nothing. Whoever controls
that account during a candidate's job controls what is signed, which holds
for a build in the operator's own account as well: what keeps it equal is that
only code of the candidate reaches the runner and that nothing of one job is
left for the next (`doc/adr/a-release-is-built-once-and-promoted.md`). The
attestation of section 4 covers the Linux archive only.

**The identifiers.** Each binary is signed under a fixed identifier:
`de.c-it-work.procession.pledge`, `de.c-it-work.procession.pact` and
`de.c-it-work.procession.preserve`, under the operator's Developer ID. These
identifiers never change. The keychain trusts pledge by its
designated requirement, the team and the identifier: a program of the same
team under another identifier meets the keychain's dialog
([`mac-key-handles-and-the-identity-on-the-same-mac.md`](../crates/p-ledge/adr/mac-key-handles-and-the-identity-on-the-same-mac.md)),
so a release signed under another identifier would lose unasked access to
the keys of the earlier one, and `preserve` its bound key and its Full Disk
Access. The package has one of its own, `de.c-it-work.procession.pkg`, by
which macOS knows another package of the three as the same one. The dialog
program is signed under `de.c-it-work.procession.dialog`, and the key holder
under `de.c-it-work.procession.pledge.holder`, which is the App ID of its
profile and the name its two services carry (`.asking` and `.automatic`).
These two never change either: the keys the holder makes lie in the keychain
under the group `<team>.de.c-it-work.procession.pledge.holder`, and another
identifier would lose them. preserve's snapshot helper is signed under
`de.c-it-work.procession.preserve.helper`, which is also the name of its Mach
service; it never changes either, because the helper answers only a program
signed as preserve, and preserve answers only a helper signed as that
identifier, both under the same team
([`mac-snapshots-through-a-root-helper`](../crates/p-reserve/adr/mac-snapshots-through-a-root-helper.md)).
The apps of pledge and preserve are signed as bundles under
`de.c-it-work.procession.pledge.app` and
`de.c-it-work.procession.preserve.app`, with the hardened runtime and no
entitlement: a release's `pledge` lets each in on `control.sock` by its
identifier and the team, preserve's app for three commands that only read
([`crates/p-ledge/SPEC.md`](../crates/p-ledge/SPEC.md), section 7). They need
macOS 13 or later.

**The digests.** Signing writes the signature into the file, so a signed
binary's sha256 is not the one in the archive's `SHA256SUMS`. The
`SHA256SUMS` beside the archive and the archive's own cover the unsigned
build: `sign-mac.sh` checks them before signing, never after. The
signing works on copies, so the unpacked directory still checks. After
signing, `codesign --verify` and the team identifier are the check. The
package's own digest is taken after the notary's ticket is stapled to it,
since stapling changes the file; a site whose persons take the package pins
this one.

#### Once, on the signing Mac

1. The two identities. In Terminal:

   ```
   security find-identity -v
   ```

   It prints names, no secret. Expect one line with
   `"Developer ID Application: <company> (<team>)"` and one with
   `"Developer ID Installer: <company> (<team>)"`, each exactly once for the
   team; other lines do not matter. The first signs the programs, the second
   the package. If one is missing, it is made like this (only the team's
   Account Holder can do the second point):
   - Keychain Access, menu Keychain Access, Certificate Assistant, "Request a
     Certificate From a Certificate Authority": the account's mail address, a
     common name of its own (each identity has a key of its own), "Saved to
     disk", "Let me specify key pair information", 2048 bits, RSA.
   - developer.apple.com, Account, Certificates, the plus button, "Developer ID
     Application" or "Developer ID Installer", with that request. Download the
     `.cer` and open it: it stands in Keychain Access under My Certificates,
     with its private key under it.
   - The command above again.
   - A backup: Keychain Access, My Certificates, Export, as a `.p12` with a
     strong passphrase. It never goes into a repository.
2. The notary profile. Have ready an app-specific password of the Apple
   account (made at account.apple.com). In Terminal:

   ```
   security find-identity -v | sed -n 's/.*"Developer ID Application: .*(\([A-Z0-9]\{10\}\))"$/\1/p' | sort -u
   xcrun notarytool store-credentials
   ```

   The first prints the team's id, ten characters, which the second asks for.
   The second takes nothing on its command line and asks for each thing at its
   own prompt: a name for the profile, of your choice (`sign-mac.sh` asks for
   the same name once); the path of an App Store Connect API key, where return
   alone chooses the Apple account instead; the mail address of the Apple
   account; the app-specific password, which is not shown while it is typed;
   the team's id. It checks them with Apple and stores them in the login
   keychain. No value stands in the shell's history, and no script sees the
   password. The prompts are Apple's tool's, their order and words not seen
   here: answer what it asks.
3. The GitHub CLI: `gh auth login`, as an account that may make releases in the
   repository. Expect that `gh auth status` names it.
4. On GitHub, in the repository's settings, immutable releases are on. A
   published `mac-<tag>` or `mac-unsigned-<tag>` can then not be replaced: a
   wrong one means a new `<tag>`.
5. For the build: Xcode, and the Rust the release is built with. In
   Terminal, in the root of the checkout of procession:

   ```
   DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcodebuild -version
   rustc --version
   grep '^RUST=' ci/linux/run.sh
   ```

   Expect `Xcode <version>` and `Build version <build>` from the first, and
   from the second `rustc <x.y.z> (...)` with the `<x.y.z>` the third prints
   after `RUST=`. If the first says that the licence is not agreed to, the
   operator accepts it, once per Xcode:

   ```
   sudo env DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcodebuild -license accept
   ```

   Nothing is selected with `xcode-select -s`: `build-mac.sh` gives that
   directory to its build, or the one `DEVELOPER_DIR` names when it is set.
   Its `swift` builds the two apps; what that needs is in
   [`mac/apps/README.md`](../mac/apps/README.md), "What the Mac needs".
   If `rustc` is another version, install the one named, in the same
   directory:

   ```
   rustup toolchain install "$(sed -n 's/^RUST=//p' ci/linux/run.sh)" --profile minimal
   ```

   The version `rustc` prints stays what it was. Each `build-mac.sh` of "Per
   release" is then started like this (options such as `--publish` go after
   the script's name as there):

   ```
   RUSTUP_TOOLCHAIN=$(sed -n 's/^RUST=//p' ci/linux/run.sh) sh ci/package/build-mac.sh
   ```
6. The key holder's App ID and profile, once (and again when the Developer ID
   Application certificate is renewed, or the profile has expired: below). The
   key holder is a program that only runs with a provisioning profile made for
   its identifier, `de.c-it-work.procession.pledge.holder`. In a browser, at
   `https://developer.apple.com/account`, signed in as the team's Account
   Holder or an Admin: Certificates, Identifiers & Profiles.
   - Identifiers, the plus button; App IDs, Continue; type App, Continue.
     Description: `pledge holder release`. Bundle ID: Explicit, and
     `de.c-it-work.procession.pledge.holder` typed out. Tick no capability.
     Continue, Register. The list shows the identifier with ten characters
     before it, the App ID prefix: it is the team's id. If it is another,
     stop and tell the mayor.
   - Profiles, the plus button. Under Distribution choose Developer ID (if it
     asks for a platform, macOS), Continue. App ID: the one just made,
     Continue. Certificate: the Developer ID Application certificate whose
     name and expiry date are those of the identity that
     `security find-identity -v -p codesigning` lists, Continue. Name:
     `pledge holder release`. Generate, then Download. A file ending in
     `.provisionprofile` is in the Downloads folder.
   - Move it to a place that stays, in Terminal (this takes the newest such
     file of Downloads; if you downloaded another since, move that one by
     hand to the same path):

     ```
     HOLDER_PROFILE=$HOME/procession-archives/profiles/pledge-holder-release.provisionprofile
     mkdir -p "$HOME/procession-archives/profiles"
     mv "$(ls -t "$HOME"/Downloads/*.provisionprofile | head -n 1)" "$HOLDER_PROFILE"
     ls -l "$HOLDER_PROFILE"
     ```

     Expect one line for the file, with its size. The build scripts and the
     hand scripts find it at that path (`<holder profile>` below is that
     path; the hand scripts take the file `holder_profile=` of the values
     names first, "Per release"). The profile is
     not secret, and it is no part of the repository. `sign-mac.sh` reads it and
     stops if it is another team's or has expired; the date it expires is the
     last day a release can be signed with it, and a new one is made the same
     way, with the same name and the same App ID.
   Nothing else is made in the account: no device, no capability, no new
   certificate.

#### Per release

A release does not use the two commands below: its Mac archive is built once, in
the dry run on the runner, and `release.sh` signs and publishes that archive
(section 4, "From a release"). This part says what each script does and prints,
and is the by-hand way of building and signing an archive of a tag: when the
release `<tag>` is published with its Linux archive (section 4), in Terminal on
the operator's Mac, in their own account, in the root of the checkout of
procession with the tag's commit checked out, the archive is built and then
signed, each with one command that is typed as it stands. In a promotion
`sign-mac.sh` prints the same, run by `release.sh` with `--commit` and
`--archive-digest` (`ci/package/README.md`, "Signing the Mac programs"). In what
the scripts print, `<tag>`, `<owner>/<name>`, `<team>` and
`<profile>` stand for what they found.

**What the scripts find.** No value is typed with a command
(`ci/package/mac-values.sh`):

- the release `<tag>`: the one tag `release-*` on the checked-out commit.
  None, or more than one, is a STOP that names the tags;
- the repository `<owner>/<name>`: the one repository on github.com that a
  remote of the checkout names. None, or more than one, is a STOP;
- the operator's own values, from
  `~/procession-archives/mac-release.values`, a file in no checkout, of mode
  0600, with the lines `team=`, `holder_profile=` and `notary_profile=`. A
  value it lacks is found or asked for, once, and written there: the team is
  that of the keychain's `Developer ID Application` identity (a number is asked
  for where there is more than one team); the profile is the file of point 6,
  and where that is not there it is dragged into Terminal; the notary
  profile's name of point 2 is typed (`sign-mac.sh` only).

An option (`<tag>` as the first argument, `--repo`, `--team`,
`--holder-profile`, `--profile`) wins over what is found, and is not written
down. A wrong value in the file: take its line out, and the next run finds or
asks for it again.

**Building the archive.**

```
sh ci/package/build-mac.sh
```

It publishes nothing, and builds nothing in the checkout: it clones the
tag into `~/procession-archives/<tag>/mac-build/src` and builds there. The
team and the profile go into the key holder it builds and the archive holds
(`pledge-key-holder.app` with the profile in it, unsigned), beside the dialog
program, the property lists of the launch agents and the apps of pledge and
preserve (`apps/pledge.app`, `apps/preserve.app`, unsigned). The build of an app
is the first compile of its views: where it fails, the run stops in step 6, names
the app and shows the
compiler's errors, each with its file and line, and there is no archive. The
workspace tests and the three release builds take a while; how long is not
measured. Expect, in this order (the two `written to` lines in the first run
only):

```
   release <tag>: the tag on the checked-out commit <commit12>
   repository <owner>/<name>: the checkout's remote on GitHub
   team: written to <home>/procession-archives/mac-release.values
   holder_profile: written to <home>/procession-archives/mac-release.values
== 1. the work directory
   <home>/procession-archives/<tag>/mac-build
   /tmp/pb.<6 characters>: the TMPDIR of the builds and the tests, removed when this run ends
== 2. the tag <tag>: here, on GitHub, and its release with the Linux archive and wheel
   commit: <commit>
   release <tag> of <owner>/<name>: published, with procession-<commit12>-x86_64-linux.tar.gz and p_ermit-<version>+g<commit12>-cp312-abi3-manylinux_2_41_x86_64.whl
== 3. Xcode
   Xcode <version>, DEVELOPER_DIR: /Applications/Xcode.app/Contents/Developer
   <the first line of swift --version>
== 4. a clone of the tag, from <checkout>
   <home>/procession-archives/<tag>/mac-build/src: at <commit>, no file changed
== 5. in the clone: cargo fetch --locked, then the workspace tests (they take a while)
   rustc <x.y.z> (...)
   <what cargo fetch prints>
   <the tests; or, where a record of an earlier run of them for this commit is on this Mac: "the workspace tests are not run again: ...">
== 6. in the clone: package.sh, then wheel.sh
   <what package.sh prints: each build, then the build of the key holder and the dialog program ("== make program dialog release-agents ..."), then of each app ("== swift build -c release --product pledge-app ...", then preserve-app), then "packaged the commit <commit>" and the archive's entries>
   <maturin fetched from PyPI, its build, then the wheel's path; "SKIPPED: ... was not loaded" where the Mac's python3 is older than 3.12>
== 7. what came out
   procession-<commit12>-arm64-darwin.tar.gz, both digests checked
   p_ermit-<version>+g<commit12>-cp312-abi3-macosx_<major>_<minor>_arm64.whl, its digest checked
   BUILD-INFO: commit <commit>, release <tag>, package form: the key holder and the dialog built in
   the key holder's bundle holds the profile <holder profile>
   pledge's app: apps/pledge.app, unsigned
   preserve's app: apps/preserve.app, unsigned
   pledge 0.0.0 (release <tag>, built from <commit12>)
== 8. the unsigned archive of <tag>
   <home>/procession-archives/<tag>/mac-build/out/procession-<commit12>-arm64-darwin.tar.gz
   tag: <tag>
   sha256:<64 hex digits>
   the wheel: <home>/procession-archives/<tag>/mac-build/wheel/p_ermit-<version>+g<commit12>-cp312-abi3-macosx_<major>_<minor>_arm64.whl
   sha256:<64 hex digits>
   "client_release": {"tag": "<tag>", "sha256": "sha256:<64 hex digits>"}
   That line is for a site whose persons take this unsigned archive. sign-mac.sh takes the archive from here and prints
   the line of the signed package.
not published: --publish was not given. A run with --publish builds again, and its archive has another digest: pin that one.
```

Compare the commit of step 2 with the one that was tagged. The builds and
the tests get a short temporary directory of the run's own as `TMPDIR`
(the one of a person's session on a Mac is too long for the Unix sockets
the tests bind) and nothing on standard input; the directory is removed
when the run ends. A red test ends the run in step 5 with a STOP (below)
and no archive: report it; it is not worked around. The archive and its
`SHA256SUMS` lie in `~/procession-archives/<tag>/mac-build/out`, where
`sign-mac.sh` takes them; the wheel and a `SHA256SUMS` of its line lie in
`wheel` beside it. For the wheel `/usr/bin/python3` needs `venv` and `pip`,
and the run needs `pypi.org` and `files.pythonhosted.org`.

**A test that cannot run on this Mac.** This is for an archive built by hand,
whose workspace tests run on this Mac. `--skip-test <name>` after the
repository, once per test, leaves the test of that full name out of the
workspace tests; `<name>` is what its result line shows after `test `, for
example

```
sh ci/package/build-mac.sh --skip-test a_dialog_on_the_terminal_of_pledge_serve_takes_the_line_typed_while_it_is_open
```

It is for a test that cannot run on the Mac of the build and that the
Linux job of the release ran (section 4), not for a red test. Leaving a
test out is the operator's choice for that run, and the run says so: expect
the line `left out by --skip-test: <name>` in step 5 before the tests,
again before the last line, and in
`~/procession-archives/<tag>/mac-build/log/left-out`. The name is compared
as a whole: one that no test has leaves nothing out, and the line is
printed all the same. Without the option nothing is left out.

**Publishing the unsigned archive.**

```
sh ci/package/build-mac.sh --publish
```

After an earlier run it first stops and prints the command that moves that
run's directory away (below). It does
everything again, so the archive and its digest are new: what a site pins is
what **this** run prints in step 8, and `sign-mac.sh`, run after it, signs
this build. It stops in step 2 if there is a release (a draft too) or a tag
`mac-unsigned-<tag>` already. After step 8, in place of the last line, expect

```
== 9. the release mac-unsigned-<tag>
   https://github.com/<owner>/<name>/releases/tag/mac-unsigned-<tag>
```

The release has the archive, the wheel and a `SHA256SUMS` of their two lines,
at the commit of `<tag>`, and is a draft until the archive and the wheel,
fetched back from it, have the digests of step 8. To build once only, give `--publish` in the first run.

**Signing.**

```
sh ci/package/sign-mac.sh
```

It publishes nothing. It takes the archive of the newest build of `<tag>`, the
one in `~/procession-archives/<tag>/mac-build/out`. In the first run it asks
for the notary profile's name before step 1. Expect, in this order:

```
   release <tag>: the tag on the checked-out commit <commit12>
   repository <owner>/<name>: the checkout's remote on GitHub
The name of the notary profile in the keychain (the name given to xcrun notarytool store-credentials), then return:
   notary_profile: written to <home>/procession-archives/mac-release.values
== 1. the work directory
   <home>/procession-archives/<tag>/mac
== 2. the archive of <tag> that build-mac.sh made: checked
   commit: <commit>
   archive: procession-<commit12>-arm64-darwin.tar.gz of <home>/procession-archives/<tag>/mac-build/out, both digests checked
   BUILD-INFO: that commit, release <tag>; built on this Mac, no attestation
   the key holder: the profile in its bundle is <holder profile>, its entitlements are the release's three
== 3. the identities of the team <team>
   programs: Developer ID Application: <company> (<team>)
   package:  Developer ID Installer: <company> (<team>)
   the key holder's profile: team <team>, good until <date>
== 4. signing pledge pact preserve, the snapshot helper, the dialog program, the key holder and the apps of pledge (codesign asks for the key of the first identity: Allow, never Always Allow)
   pledge: de.c-it-work.procession.pledge, team <team>, hardened runtime, timestamp <time>
   pact: de.c-it-work.procession.pact, team <team>, hardened runtime, timestamp <time>
   preserve: de.c-it-work.procession.preserve, team <team>, hardened runtime, timestamp <time>
   preserve-helper: de.c-it-work.procession.preserve.helper, team <team>, hardened runtime, timestamp <time>
   pledge-dialog: de.c-it-work.procession.dialog, team <team>, hardened runtime, timestamp <time>
   pledge-key-holder: de.c-it-work.procession.pledge.holder, team <team>, hardened runtime, timestamp <time>
   pledge-key-holder: the release's three entitlements, the profile <holder profile> embedded
   pledge.app: de.c-it-work.procession.pledge.app, team <team>, hardened runtime, timestamp <time>
   pledge.app: no entitlement
   preserve.app: de.c-it-work.procession.preserve.app, team <team>, hardened runtime, timestamp <time>
   preserve.app: no entitlement
== 5. what the signed pledge says it is
   pledge 0.0.0 (release <tag>, built from <commit12>)
== 6. the package (pkgbuild asks for the key of the second identity: Allow, never Always Allow)
   procession-<tag>-arm64.pkg: signed by Developer ID Installer: <company> (<team>), timestamp <time>
== 7. the notary (it takes minutes), the staple, Gatekeeper
   submission <id>: Accepted
   stapled; Gatekeeper: accepted, source=Notarized Developer ID
== 8. the package of <tag>
   <home>/procession-archives/<tag>/mac/release/procession-<tag>-arm64.pkg
   tag: <tag>
   sha256:<64 hex digits>
   "client_release": {"tag": "<tag>", "sha256": "sha256:<64 hex digits>"}
not published: --publish was not given. A run with --publish makes another package, with another digest: pin that one.
```

Compare the commit of step 2 with the one that was tagged, before the first
dialog is answered. The commit is the one GitHub's tag `<tag>` points to; an
archive of another commit, of no release, or none at all in
`~/procession-archives/<tag>/mac-build/out` is a STOP that names the
`build-mac.sh` command to run first.

**What the keychain asks.** Each dialog names the program that asks. The answer
is the keychain's password and **Allow, never Always Allow**: that dialog is
what stands between a program that runs as the operator and the identity
([`mac-key-handles-and-the-identity-on-the-same-mac.md`](../crates/p-ledge/adr/mac-key-handles-and-the-identity-on-the-same-mac.md)),
and Always Allow takes it away for good.

| Who asks | When | For what |
|---|---|---|
| `codesign` | step 4, for each of the eight (pledge, pact, preserve, preserve's snapshot helper, the dialog program, the key holder, pledge's app, preserve's app) | the private key of the Developer ID Application identity, to sign the program |
| `pkgbuild` | step 6 | the private key of the Developer ID Installer identity, to sign the package |
| `notarytool` | step 7, if at all | the notary profile, which it stored itself |
| `gh` | steps 2 and 9, if at all | its own login on GitHub |

A dialog does not say what is signed, so a `codesign` that another program
started looks the same: count them. Their number is the same in every run. One
more than in the run before, a dialog at another time, or one of a program that
is not in the table: Deny, then end the script with Ctrl-C. No dialog at all in
step 4 or 6: that key lets the program pass unasked. Look at it in Keychain
Access (the private key, Get Info, Access Control): "Confirm before allowing
access" is to be chosen, and no program listed.

**A STOP.** In either script, whatever fails ends the run, after what the
tool printed, with the two lines

```
STOP: <what failed>
NOT DONE: <what was not done, and that nothing was published>
```

and the exit code 1, or 2 if it could not start. Nothing is tried again and
no step is skipped. What the tools printed lies in
`~/procession-archives/<tag>/mac-build/log` (`build-mac.sh`) and
`~/procession-archives/<tag>/mac/log` (`sign-mac.sh`). A run wants its
directory there, `mac-build` or `mac`, to be new or empty. A `build-mac.sh`
that stopped before its step 4 has cloned and built nothing and has taken
`mac-build` away again itself: give the command again. After any other
stop, and after a run that ended, the next start of that script stops, and its
STOP line ends with the command that moves the directory to a free name beside
it (`mv '...' '...-1'`): give that command, then the script's again. Nothing
is deleted. If `build-mac.sh` stops because Xcode does not answer, it
prints the licence command of "Once, on the signing Mac", point 5.

**Publishing the package.**

```
sh ci/package/sign-mac.sh --publish
```

After an earlier run it first stops and prints the command that moves `mac`
away (above). It does everything again, with the same dialogs,
so the package and its digest are new: what a site pins is what **this** run
prints in step 8. It stops in step 2 if there is a release (a draft too) or a
tag `mac-<tag>` already; `mac-unsigned-<tag>` does not stand in its way.
After step 8, expect

```
== 9. the release mac-<tag>
   https://github.com/<owner>/<name>/releases/tag/mac-<tag>
```

and nothing more. The release has the package and a `SHA256SUMS` of it, at the
commit of `<tag>`. It is a draft until the package, fetched back from it, has
the digest of step 8; a STOP before that says how to look at the draft and
delete it. The releases are named `mac-<tag>` and `mac-unsigned-<tag>`, since
a tag that begins with `release-` would start the release workflow again. The
tag a site pins is `<tag>` ("What a site states", above), with the digest of
the package of `mac-<tag>`.

None of this has run: no release exists yet, and the tests of the two scripts
run them against stand-ins that model neither Apple, GitHub, cargo nor
`package.sh` (`ci/package/README.md`). The first run of each, without
`--publish`, is the hand check.

**The hand session.** With the package made, one command on the same Mac, in
Terminal of the logged-in session, from the root of the checkout on the
candidate, runs what only a Mac can show and only what is owed:

```
sh ci/hand-test/session.sh --list
sh ci/hand-test/session.sh
```

The first only lists; the second asks once whether to go on. It ends with the
path of its record: send that file back. Its last part is the full sweep,
`sh ci/sweep/sweep.sh` on the candidate, which needs nobody and so is not run by
hand beside the session. A red step of it does not end the session; the record
names it with its log, and names every step that said `SKIPPED` as not shown.
The Mac needs for the sweep what the build does not: `rustfmt` and `clippy`
(`rustup component add rustfmt clippy`) and `restic` on the `PATH`; the session
installs nothing. How long the sweep takes on a Mac is not measured: `--list`
says it once a record holds a time. What the session does, part by part:
[`ci/hand-test/README.md`](../ci/hand-test/README.md). It has not run on a Mac
with the sweep in it.

#### What the package installs

| Where | What | Owner, mode |
|---|---|---|
| `/usr/local/bin/pledge`, `pact`, `preserve` | the three programs, signed | root:wheel, 0755 |
| `/usr/local/libexec/pledge/pledge-key-holder.app` | the key holder, a bundle with its profile in it, signed under `de.c-it-work.procession.pledge.holder` with the three entitlements | root:wheel, 0755 |
| `/usr/local/libexec/pledge/pledge-dialog` | the dialog program, signed under `de.c-it-work.procession.dialog` | root:wheel, 0755 |
| `/usr/local/libexec/pledge/uninstall.sh` | takes the package away (below) | root:wheel, 0755 |
| `/Applications/pledge.app` | pledge's app, signed under `de.c-it-work.procession.pledge.app`, hardened runtime, no entitlement; it registers itself as a login item at its first start, and its menu has the switch | root:wheel, 0755 |
| `/Applications/preserve.app` | preserve's app, signed under `de.c-it-work.procession.preserve.app`, hardened runtime, no entitlement; it registers itself as a login item at its first start, and its menu has the switch | root:wheel, 0755 |
| `/Library/LaunchAgents/de.c-it-work.procession.pledge.holder.asking.plist` and `...automatic.plist` | the property lists of the two launch agents: the program in the bundle, with the argument `asking` or `automatic` | root:wheel, 0644 |
| `/Library/LaunchAgents/de.c-it-work.procession.pledge.serve.plist` | the property list of the launch agent of `pledge serve`: `/usr/local/bin/pledge serve` with no options, started at the load, in the person's graphical session only, and started again by `launchd` (after 10 seconds) when it ends by anything but a successful exit; its two Mach services `de.c-it-work.procession.pledge.bound`, over which pledge serves preserve its bound key, and `de.c-it-work.procession.pledge.target`, over which it gives preserve the site's backup target | root:wheel, 0644 |
| `/Library/LaunchAgents/de.c-it-work.procession.preserve.serve.plist` | the property list of the launch agent of `preserve serve`: `/usr/local/bin/preserve serve` with no options, started at the load, in the person's graphical session only, and started again by `launchd` (after 10 seconds) when it ends by anything but a successful exit | root:wheel, 0644 |
| `/usr/local/libexec/preserve/preserve-helper` | preserve's snapshot helper, signed under `de.c-it-work.procession.preserve.helper`, hardened runtime: it takes, mounts and removes APFS snapshots for preserve | root:wheel, 0755 |
| `/Library/LaunchDaemons/de.c-it-work.procession.preserve.helper.plist` | the helper's launch daemon: root, its one Mach service, started by launchd at the first message, no `RunAtLoad`, no `KeepAlive` | root:wheel, 0644 |

`pledge` finds the holder through `launchd` by the two service names, and the
dialog program by the path built into it; it looks at the dialog before it
starts: root must own it and every directory above it, and neither group nor
others may write there. `/usr/local` and `/usr/local/libexec` are root's on a
Mac that has not been changed; where the person's account owns one of them,
`pledge serve` stops with the directory named, and the owner of the Mac
fixes that. The holder runs once per person who is logged in, in that
person's session, and only when that person's `pledge` sends to it.
`pledge serve` runs as that third launch agent in the same session, for every
person who logs in at the Mac, with the state directory and the socket
directory a `pledge` has without options, so that a person starts nothing in
Terminal. Its standard output and error are not kept: where it does not run,
`launchctl print gui/$(id -u)/de.c-it-work.procession.pledge.serve` says why it
ended last (`last exit code`), and `pledge serve` in a Terminal, after
`launchctl bootout` of that label, says it in words. A `pledge serve` started
in a Terminal holds the same sockets, and the launch agent's then cannot run.
It does not get the Mach service for bound keys either, which `launchd` gives to
the launch agent only.

`preserve serve` runs as the fourth launch agent in the same session, with the
configuration `p-reserve.toml`, the ledger and the socket a `preserve` of a Mac
has without options, in `~/Library/Application Support/p-reserve`. It runs
before the person wrote a configuration, with nothing to back up; after the
file is written or changed it is started again
(`launchctl kickstart -k gui/$(id -u)/de.c-it-work.procession.preserve.serve`).
Its output is not kept either: where it does not run, `launchctl print` of that
label says why it ended last, and `preserve serve` in a Terminal, after
`launchctl bootout` of the label, says it in words (macOS then judges Terminal's
Full Disk Access, not preserve's).

The installer puts each bundle of the package, the app and the key holder,
where the package says, also where a bundle of the same identifier lies
elsewhere on the Mac; `/Applications` keeps its owner and mode.

At the installation the package's scripts run as root. `preinstall` ends the
`preserve serve`, the `pledge serve` and the holder of an earlier release in the session of the person
logged in at the Mac, and `postinstall` loads the holder's two services there and
then `pledge serve`, which connects to them as it starts, and `preserve serve`
(`launchctl bootstrap gui/<uid> <property list>`); where nobody is logged in
at the console, or loading fails, they say so and the services load at the
next login. The same scripts end the snapshot helper of an earlier release
(`launchctl bootout system/de.c-it-work.procession.preserve.helper`, which
releases every snapshot it holds) and load the new one
(`launchctl bootstrap system <property list>`), whoever is logged in. The
scripts fail no installation.

**Taking the package away.** In Terminal on that Mac:

```
sudo sh /usr/local/libexec/pledge/uninstall.sh
```

It ends `preserve serve`, `pledge serve` and the two services of the person logged in, removes the
four property lists, the key holder, the dialog program, the three programs and
`/Applications/pledge.app` and `/Applications/preserve.app` (each only where its
identifier says it is that app; one that is running is not ended: quit it before),
and makes
the system forget the package, and says `pledge package: removed.` It removes
no key and no state: the person's keys stay in the keychain, where only a
holder of this identifier reaches them, and the state directories of pledge and
of preserve (its configuration, ledger and repository password) stay.
It also ends preserve's snapshot helper, unmounts and removes every snapshot
the helper's record still names, by its exact name (never Time Machine's own),
removes the record, the mount directory, the helper's property list and the
helper, and resets Full Disk Access of `de.c-it-work.procession.preserve` and
of the helper (`tccutil reset SystemPolicyAllFiles`); each of these says if it
fails and stops nothing.

**Full Disk Access for preserve.** A backup without it has gaps the person did
not choose, so `preserve run`, and `preserve serve` before each backup, check
first (they open one file that macOS shields, and close it unread) and, where
the grant is missing, back up nothing and record the pair as `failed` with the
cause `no-file-access`; the daemon's `status` says `file_access` (`granted`,
`missing` or `unknown`).
The person grants it once: System Settings, Privacy and Security, Full Disk
Access, add `/usr/local/bin/preserve`. Whether macOS keeps the grant once for the Mac or once in each account, and
whether the uninstall's reset takes it from every account, is not verified until
a Mac with a second account has shown it: on such a Mac the person looks in each
account that runs preserve (`ci/hand-test/README.md`, step 16). The grant follows the team and the
identifier, so it outlives a release. Whether the helper needs it too is
measured on a Mac (hand check H3 of the record); if it does, the run says
`helper-needs-file-access` and the helper
(`/usr/local/libexec/preserve/preserve-helper`) is added the same way.

**A new release** installs over the old one with the same two names, and the
keys stay reached: the group is `<team>.de.c-it-work.procession.pledge.holder`
and the profile of the new release is made for the same App ID. What an
installed holder does once its profile has expired is not known: if the system
then refuses to start it, `pledge serve` stops with `the key holder service is
not there` or `the key holder closed the connection before the version reply`
until a release with a new profile is installed. The date is in step 3 of
`sign-mac.sh`'s output; make the new profile before it.

#### What pledge and pact need there

- pledge reads `config.json` in its state directory;
  `crates/p-ledge/contrib/config.json` is the example. Members, all
  optional: `person` (a login, as in the site file; pledge does not start
  with one outside the grammar), `hosts` (a list of `{host, key}`), `services` (a list
  of `{host, name, url}`), `tls_root` (the PEM text of one certificate, for
  `https` services), `deadline_seconds`, `max_waiting`, `service_group`,
  `key_holder` and `dialog` (below), and `broker` with `address`
  (`host:port`), `server_name`, `tls_root` (PEM
  text), `site_ca` (a public key line) and, optional, `ssh_ca` (a public key
  line) and `site` (the site's name). Here the anchors are values
  in the file, not paths. `pledge setup` writes `person` and `broker` from a
  site bundle ([`a-persons-approval-keys.md`](a-persons-approval-keys.md)). The file is the person's, with no write bit for
  group or others. With `broker.ssh_ca`, `hosts`, `services` and the top-level
  `tls_root` are the fallback: pledge takes hosts' keys and services from the
  entries the services sign (`player.json`, `url` and `host_cert`), and the TLS
  root for those is `broker.tls_root`. A host that `hosts` names with another
  key than its entry's has its requests refused.
- **At the upgrade to a pledge that uses entries** a person whose `config.json`
  was written by hand does nothing for what they had to go on working: with no
  `broker.ssh_ca` no entry is used. To use entries they add `ssh_ca` (and
  `site`) to `broker`, with the key line their administrator gives them, and
  take out `services`. Before that: the key `hosts` has for each host is the one
  the host has now, or its requests are refused. The state directory then has
  `services.json`. Once the site has pinned a release, an older pledge does not
  start with the `broker-state.json` of this one: to go back, stop it and take
  `client_release` and `releases_told` out of that file.
- So three public values are handed to the Mac: the broker's address, the
  TLS root, the approvals CA's public half. A service's `url` is `https` with a
  DNS name; the entry for p-layer is `{host: <the guest's name in the site
  file>, name: "player", url: "https://<its DNS name>:8444/mcp"}`. The path
  is part of the URL: pact posts to the `url` exactly as given, and a
  service answers only the path `/mcp`.
- pact has no settings file. `pact serve` reads one bundle from standard
  input, which `pledge agents start` writes; the bundle carries the
  services, the deadline and the TLS root from pledge's settings, or the
  services from the entries and the broker's TLS root.
- **Where the keys are.** Without `key_holder` in `config.json` the keys are
  in files under the state directory and every question is asked in the
  terminal of `pledge serve`: the development form, which protects nothing.
  `key_holder` and `dialog` name, by absolute paths, the key holder for a Mac
  and the program that shows a request in a window
  ([`crates/p-ledge/doc/holder-for-a-mac.md`](../crates/p-ledge/doc/holder-for-a-mac.md),
  [`crates/p-ledge/doc/dialog-for-a-mac.md`](../crates/p-ledge/doc/dialog-for-a-mac.md)).
  `pledge serve` starts them only if root owns them and every directory
  above them, and neither group nor others can write there; a program that is
  named and cannot be started stops it, and it never falls back to keys in
  files. The keys are then P-256 keys of the Secure Enclave, the three that
  ask need Touch ID or the login password at every signature, and a request
  is approved by that touch, beside the window. That is the form of a build
  from the checkout, whose choice `config.json` keeps; the first approval on
  a Mac builds and signs the two programs by hand
  ([`crates/p-ledge/doc/first-approval-on-a-mac.md`](../crates/p-ledge/doc/first-approval-on-a-mac.md)).
  **A release's `pledge` has no such choice**: its key holder (the services of
  `de.c-it-work.procession.pledge.holder`) and its dialog program
  (`/usr/local/libexec/pledge/pledge-dialog`) are built into it. It always
  uses them and does not start without them, and `config.json` cannot turn
  that off: `key_holder` in it, another `key_holder_service` or another
  `dialog` stops the start and names the member; the built-in values may stand
  there and change nothing. The reason is that `config.json` is the person's
  file, which any program of the same account can change: a `pledge` that
  took its holder from it could be made to start with keys in files, which
  any program of the account can read. "What the package installs", below.
- The person makes the four keys with `pledge keys create delegation`,
  `confirmed`, `automatic` and `connection`, each answered in the terminal
  of `pledge serve`, or at the system's prompt where `key_holder` is set;
  `pledge keys list` prints the public halves that go into the site file,
  and under each its protection and how it stands.
  [`a-persons-approval-keys.md`](a-persons-approval-keys.md) gives the
  steps, what each key is for and the whole `config.json`. What the
  administrator relies on in entering them: a setup or a passed-on key is as
  safe as the person's account at that moment, since a program of that account
  can put keys of its own in their place, and neither the one-time code's tag
  nor a comparison in person shows it (`crates/p-ledge/SPEC.md`, section 7,
  "Who answers on `control.sock`").
- `pledge --version` names the release it was built as and its commit.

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
| `crates/p-layer/contrib/player.json` | `player service` | `the_shipped_example_settings_are_read_by_the_player_service` |
| `crates/p-act/contrib/service-broker-form.json` | probe's reader, which is built on the same layer; the shape every service on it shares | `the_service_layers_broker_form_example_is_read_by_probe` |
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
must be issued by the approvals CA it is configured with, and no CA key is in
the tree.

## 4. The archive

A release on GitHub holds one archive of one commit,
`procession-<commit, 12 characters>-x86_64-linux.tar.gz` for the guests, the
wheel of the Python package `p_ermit` of that commit ("The wheel", below), a
`SHA256SUMS` of those two lines, and an attestation of both. The
release workflow (`.github/workflows/release.yml`) builds them once, in a dry
run that a push of the candidate (the ref `agent/candidate`) starts, and attests
them there; the run of the tag `release-*` that the operator pushes ("From a
release", below) builds nothing and publishes those very files after it has
verified their attestation. The archive for the person's Mac,
`procession-<commit12>-arm64-darwin.tar.gz`, is no part of that release's
files. It is built once in the same dry run, unsigned, by a runner on the
operator's own Mac (section 2), and promoted: `ci/package/release.sh` signs that
archive and publishes it with the package. It has no attestation, since a runner
of the operator's would vouch for nothing more than itself. Its provenance is
the dry run's build, the digest GitHub recorded for it and, for the signed
package made of it, the Developer ID signature and the notarization. Each
archive is made by `ci/package/package.sh` (`ci/package/README.md`) on the
system it is for, after the workspace tests passed there: the Linux one in
the image of `ci/linux/Containerfile` (Debian 13). No build happens on a
guest. For a commit without a release, the Linux archive is built by hand
on the node ("By hand, on the node", below).

In the Linux archive: the binaries `player`, `page` and `preserve` under
`bin`, the unit files, drop-ins and examples under `contrib`, one directory
per crate (`p-layer`, `p-age`, `p-act`), `BUILD-INFO` with the commit, and a
`SHA256SUMS` of its content. `preserve` is built with its repository engine
(`BUILD-INFO` has the line
`binary: preserve (package p-reserve, features: engine-rustic)`) and ships
with nothing under `contrib`; no step of this page installs it. For a
repository over SFTP a host needs `/usr/bin/ssh` (Debian's `openssh-client`).
The binaries are x86_64, the one architecture a release builds for Linux, and
link the glibc of Debian 13 (2.41): there is no arm64 and no musl archive.
The archive's `player` is built with the feature `service`, so it carries
`player service` (`BUILD-INFO` has the line
`binary: player (package p-layer, features: service)`); the archive's
p-layer directory under `contrib` holds `player.json` and the units of the service and its renewal with
their drop-ins. A build with the test feature `service-tests` is refused.

In a directory that holds one archive with its `SHA256SUMS`, and the wheel
where that names one:

```
sha256sum -c SHA256SUMS
tar -xzf procession-*-linux.tar.gz
cd procession-*-linux && sha256sum -c SHA256SUMS
```

Expect `OK` for what the first lists, then for every file. Whether an installed
binary is the archive's is decided by its digest. `page --version` and
`player --version` also name the commit they were built from:
`page 0.0.0 (built from <commit12>)`, where `<commit12>` is the first 12
characters of the commit in the archive's name and in `BUILD-INFO`
(`package.sh` sets `PROBE_BUILT_FROM` for every binary it builds; a build
without it takes the commit from git, with `-dirty` for changed tracked
files, or says `unknown`). A role can assert the installed build by
comparing the output of `/usr/local/bin/page --version` with
`page 0.0.0 (built from <commit12>)`, and the same for `player`.

### From a release

A release is built once and promoted: what the dry run built and tested is what
is signed and published. The mayor names a candidate, the ref `agent/candidate`,
a commit of `agent/main` whose landing check was green. The operator's
`gastown/sync` carries it to GitHub, and its push starts the dry run by itself:

- `build-x86_64-linux` on GitHub's own runner builds, tests and attests the
  Linux archive and the wheel;
- `build-arm64-darwin` runs on a runner on the operator's Mac, in an account of
  its own that holds no credential, and compiles, runs the Mac's tests and
  builds the unsigned Mac archive and wheel with `ci/package/mac-dry-run.sh`.
  The runner is decided to be started by the operator for one run and ended with
  it: no daemon, and no file in `LaunchDaemons` or `LaunchAgents`.

A push to any other branch starts nothing on the Mac. The Mac job waits until
the runner is started. The command that starts it is a script in `ci/runner/`
that is not built yet (`release.sh` names it where the Mac job waits): until it
is, the Mac job of a dry run finds no runner. What is
decided of the runner, and what is not yet read on a Mac:
`doc/adr/a-release-is-built-once-and-promoted.md`.

The promotion is one command, in Terminal on the Mac, in the operator's own
account, in the root of the checkout of procession (in the workspace
checkout, `projects/procession`), after the dry run is green and
`gastown/sync --apply` brought `agent/candidate` there:

```
git switch --detach agent/candidate && sh ci/package/release.sh
```

The first part is there because the sync moves `agent/candidate` and no
working tree: it makes the script the candidate's own. No value is typed with
the command: the candidate is the checkout's `agent/candidate`, the repository
the one the checkout's remote names, the tag the one the dry run baked into
the Mac archive (`release-<date>` of the dry run's day, or the next free
`-2`, `-3` and so on), whatever day the promotion runs. In what is printed and
below, `<owner>` is the GitHub owner of procession, `<tag>` the release's tag,
`<commit12>` the first 12 characters of the commit. It builds nothing. It
needs what the signing of section 2 needs (the Developer ID identities, the
notary's profile, the key holder's profile) and `gh` signed in; on a Mac that
has no values file yet it first asks what `sign-mac.sh` would ask (section 2).
It asks one question, before the tag. How long its steps take is not
measured; each step's line says what it took.

Expect, in this order, each step ending in a line `step N: ... (<time>)`:

1. `the candidate`: the commit of `agent/candidate`, its date and subject. It
   stops where tracked files are changed, where the script and its helpers are
   not the candidate's, or where `main`, here or on GitHub, cannot move
   forward to the commit, and says which. A tag `release-*` that GitHub has on
   the candidate already is a release that was pushed: steps 2 to 5 are then
   past, and steps 7 and 8 go on from the record of the first run.
2. `the dry run`: the runs of the workflow `release` on `agent/candidate` for
   that commit. The newest green one whose two jobs are green and whose two
   artifacts, `x86_64-linux` and `arm64-darwin`, are there (kept 7 days) is
   taken and named; one that has not ended is waited for. A red or cancelled
   run stops here: the `STOP:` line with the failed job and step and the
   address, the end of the failing job's log and the path of the file that
   holds the whole of it, beside the run's log: send that file. Where the log
   cannot be had within 60 s, one line says so and the commands that fetch it
   follow, as they are to be pasted. No run at all, or a run whose artifact has
   expired, stops with the command that starts a new one,
   `gh workflow run release.yml --ref agent/candidate`. A Mac job that no runner
   has taken stops with the command that starts the runner; start it and
   start this again, which waits for the same run.
3. `the Mac archive of the dry run`: the artifact `arm64-darwin` is downloaded
   and its SHA256 compared with the digest GitHub recorded for it; its files
   with its `SHA256SUMS` and with the lines the Mac job printed into its log;
   its `BUILD-INFO` with the commit. The tag is the name `BUILD-INFO` says; a
   name that GitHub or this checkout has on another commit stops here, and the
   candidate needs a new dry run. The three digests are printed, then what the
   Mac job reported: the red tests that did not stop the dry run (`red,
   reported`) and what did not run on the runner's Mac (`NOT run on the
   runner's Mac`, for want of a tool: preserve's engine tests need `restic`, the
   test of `release.sh` needs `jq`). The operator's decision of 2026-12-16
   stands: only a red test of the release path itself, which the gate's list
   (`ci/package/release-gate.list`) names, turns the dry run red.
4. `signing and notarizing that archive`: `sign-mac.sh` on that archive,
   given the commit and the digest the dry run recorded, before any tag
   exists. This is where the keychain asks (section 2, "What the keychain
   asks"): Allow, never Always Allow, at least once for each of the two
   identities. It signs nothing where the archive's digest is another, or where
   the team or the key holder's profile in it is not the operator's own. A
   failed notarization stops the release here, with nothing public.
5. `your word for the tag`: what happens next, the three digests (the
   artifact's, the unsigned archive's, the package's), and that it cannot be
   undone. Type the tag's name, as shown, and press return. Anything else
   stops without a tag.
6. `main moves forward to the candidate and is pushed`.
7. `the tag, its run and its release`: the tag is pushed, its run waited for
   (it builds nothing; it publishes the Linux archive and wheel of the dry
   run after it verified their attestation), the release's three assets
   checked.
8. `the releases mac-unsigned-<tag> and mac-<tag>`: the artifact's archive,
   wheel and `SHA256SUMS`, as they are, and the package of step 4, each as a
   draft, read back against its digests, then published. Then, under
   `send these to the mayor (a site pins them; they are no secret):`, the
   Linux archive's line of the release's `SHA256SUMS`, its address, the
   `client_release` line of each Mac file with its address and the dry run the
   release came from, and the red tests of the Mac job: send those lines.

It ends with `The release <tag> is published.` and, as the last line, `log: `
and the path of the log of the whole run, in
`~/procession-archives/release-logs/`. A run that stops says `STOP:` with the
cause and `NOT DONE:` with what is and is not on GitHub. No call to GitHub
waits without a limit (30 s to 60 s, a push 300 s, a download 900 s): a read
that fails while a run is waited for is asked again, and a line says so. The
same command again goes on where it stopped: what is there already (the
dry run, the signed package of that archive, `main` on GitHub, the tag, the
release) is looked at first and said as `already`; a package signed for the
same archive is not signed again. After the tag is on GitHub a failed run of the
tag is not started again by the script: it prints the commands that do
(`gh run rerun`, and for a draft left behind `gh release delete`, which asks).
Where the tag's run refused because no green dry run of the commit with its
artifacts was there, it also prints the command that starts a dry run (`gh
workflow run release.yml --ref agent/candidate`, so only while
`agent/candidate` is still at the release's commit); the run is then run again.
A new commit on `agent/main` is a new candidate, and needs a new dry run.

What is not seen on a real Mac or on GitHub is in section 15. The Mac archive, the
wheel and the package lie under `~/procession-archives/<tag>/`, and the
digests a site pins are the lines step 8 printed.

The push of the tag starts the workflow `release` (the Actions tab of the
repository on GitHub), as it is at that commit: a commit without
`.github/workflows/release.yml` starts nothing. That run builds nothing: the
dry run built and tested the commit on x86_64 Linux and attested the archive
and the wheel (a red test is reported in the dry run's summary and does not
stop it; no test of this build is on the release gate's list). The tag's run
takes the newest green dry run of the tag's commit on `agent/candidate` (a push
or a dispatch there) whose two jobs are green and whose two artifacts are there,
takes the Linux artifact, verifies the attestation of both files (made on
GitHub's own runners, never on a self-hosted one) and publishes a release named
like the tag, with three assets. The Mac's files are no asset of it: `release.sh`
publishes them (step 8). The tag's run publishes nothing where there is no such
run, its artifacts (kept 7 days) are gone or are of another commit, or an
attestation does not verify; the run's first lines say which:

```
https://github.com/<owner>/procession/releases/download/<tag>/procession-<commit12>-x86_64-linux.tar.gz
https://github.com/<owner>/procession/releases/download/<tag>/p_ermit-<version>+g<commit12>-cp312-abi3-manylinux_2_41_x86_64.whl
https://github.com/<owner>/procession/releases/download/<tag>/SHA256SUMS
```

The repository is public, so these addresses need no credential. The digest
a binding pins is the archive's line of the release's `SHA256SUMS`. The site
states the Linux archive in the binding with that sha256, in one of two
forms (step 7 below):

- by url: the release address above. The guest fetches it, and needs https
  to `github.com` and to `*.githubusercontent.com`, where GitHub redirects
  the download.
- by path: the controller fetches it and the binding names the path; the
  guests need no route to GitHub. On the controller, the Mac, in the root of
  the checkout of procession, for the newest release tag of the checkout:

  ```
  TAG=$(git tag --list 'release-*' --sort=-refname --sort=-creatordate | head -n 1)
  D=$HOME/procession-archives/${TAG:?no release tag in this checkout}
  mkdir -p "$D" && gh release download "$TAG" --dir "$D"
  (cd "$D" && shasum -a 256 -c SHA256SUMS && ls "$PWD"/procession-*-x86_64-linux.tar.gz)
  ```

  The last line also prints the path the binding names. One directory per tag,
  since every release has a `SHA256SUMS`. Expect
  `OK` for the wheel and for
  `procession-<commit12>-x86_64-linux.tar.gz`. The directories `mac-build`
  and `mac` of the Mac scripts (section 2) lie beside the three files.

In either form, the attestation of the Linux archive, the only archive that
has one, is checked with the GitHub CLI on the files the commands above fetch
(for the url form too: run them first), in the root of the checkout (the
wheel's the same way, `"$D"/p_ermit-*.whl`):

```
D=$HOME/procession-archives/$(git tag --list 'release-*' --sort=-refname --sort=-creatordate | head -n 1)
gh attestation verify "$D"/procession-*-x86_64-linux.tar.gz --repo "$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
```

Expect a verified attestation that names the workflow
`.github/workflows/release.yml` on `refs/heads/agent/candidate` (the dry run's,
which built the archive, not the tag's run, which only published it) and the
tag's commit.
`--repo` alone is enough for this check: the attestation is signed for the
repository whichever run made it. The release's notes name the dry run.

**One name, two digests.** The archive built by hand of a commit and the
release's archive of the same commit have the same name and different
digests: `package.sh` makes no claim that the bytes repeat. The pinned
sha256 decides which is meant; when it changes, the role copies or fetches
again and unpacks again.

A run that fails after it made the draft release leaves the draft: before
the run is started again, delete it, in the root of the checkout (the command
asks before it deletes):

```
gh release delete "$(git tag --list 'release-*' --sort=-refname --sort=-creatordate | head -n 1)"
```

Started by hand (`gh workflow run release.yml --ref agent/candidate`, as step 2
of `release.sh` says), the workflow does what a push of the candidate does: it
builds and tests the Linux archive and wheel and keeps them as an artifact of
the run for 7 days, and the Mac job builds the Mac archive; it publishes nothing.
On any other ref both jobs are skipped. GitHub runs a workflow by hand only when
it is on the default branch, so the file must be on `main` before a dispatch
works; a push of the candidate needs no such thing.

### The wheel

The Python package `p_ermit`
([`crates/p-ermit-py/SPEC.md`](../crates/p-ermit-py/SPEC.md)) is an asset of
the release of its own. Its name is

```
p_ermit-<version>+g<commit12>-cp312-abi3-manylinux_2_41_x86_64.whl
```

`<version>` is the one of `crates/p-ermit-py/pyproject.toml` at the tag,
`<commit12>` the first 12 characters of the commit, as in the archive's
name. A site pins the wheel by its address

```
https://github.com/<owner>/procession/releases/download/<tag>/p_ermit-<version>+g<commit12>-cp312-abi3-manylinux_2_41_x86_64.whl
```

and the sha256 of its line in the release's `SHA256SUMS`. It is for CPython
3.12 and later on x86_64 Linux with the glibc of Debian 13 (2.41) or later,
and needs no other package. It installs from the file alone, into the
environment whose interpreter runs the adapter: `uv pip install --no-deps
--no-index` of the file, with `--python` naming that interpreter. The site's
role does that; no step of the operator's.

The Mac's wheel, `...-cp312-abi3-macosx_<major>_<minor>_arm64.whl`, is an
asset of `mac-unsigned-<tag>` (section 2) and has no attestation.

### Which settings keys a release accepts

`BUILD-INFO` has one line per settings file of `player`, which the archive's
own `player keys` printed when it was packaged (`ci/package/README.md`):

```
keys: player /etc/p-layer.toml socket listen admin_group user_group sample_interval debug_wrapper debug_wrapper.id debug_wrapper.command change_socket_account change_socket_group
keys: player /etc/player.json host service_key used_dir listen tls_cert tls_key max_waiting broker broker.address broker.server_name broker.tls_root broker.site_ca daemon_socket host_key url host_cert
```

A roll-out can check that every key it writes is in that file's line
before it writes the file: the line of
`BUILD-INFO` that starts with `keys: player /etc/p-layer.toml ` (or
`keys: player /etc/player.json `). Every top-level key it is about to write
must be one of that line's space-separated words; if one is not, the
release does not accept it. No such line means the release predates the
mechanism. The line shows which keys a release accepts and cannot show a
changed meaning of a key.

For a release without the line, the keys to go by are those of commit
`ab530d0` (read from the code at that commit):

| File | Keys at `ab530d0` |
|---|---|
| `/etc/p-layer.toml` | `socket`, `listen`, `admin_group`, `max_user_priority`, `sample_interval`, `[[debug_wrapper]]` with `id` and `command` |
| `/etc/player.json` | `host`, `service_key`, `used_dir`, `listen`, `tls_cert`, `tls_key`, `max_waiting`, `broker` with `address`, `server_name`, `tls_root` and `site_ca`, `daemon_socket`, `host_key` |

What changed after it, all in `/etc/p-layer.toml`: `change_socket_account`
and `change_socket_group` came with commit `44a747e`; `user_group` came
and `max_user_priority` went with commit `df7e2e6`. `/etc/player.json`
gained `url` and `host_cert` after the line existed. So a release without
the line from
`df7e2e6` or later refuses `max_user_priority`, and one from before
`44a747e` refuses the three newer keys.

### By hand, on the node

The way for a commit without a release. The node is x86-64, the Mac is
aarch64, and a cross build on the Mac is out: `ring` and `libsqlite3-sys`
compile C, and there is no C cross compiler for Linux there. So the archive
is built in a throwaway Debian 13 container on the node, set up by the
recipe of `ci/linux/Containerfile` (the same packages, the same toolchain,
the commit brought in as a git bundle), by the script the release workflow
runs in that image, `ci/package/build-in-container.sh`
(`ci/package/README.md`).

**Written from the scripts, never run.** A compile error or an assumption
that fails there is to be reported, not worked around. The workspace tests and the repository engine's
tests run before the archive is made; a red test is reported and the archive is made.

1. On the Mac, in the checkout of this repository that is at the commit to
   package:

   ```
   git status --short
   git rev-parse HEAD
   git bundle create /tmp/procession.bundle HEAD
   ```

   Expect no output from the first, the commit from the second (below it is
   `<commit>` in what is printed, and its first 12 characters `<commit12>`),
   and `/tmp/procession.bundle` from the third. The bundle
   holds the commit with its history and nothing that is not committed.

2. The container: a fresh unprivileged Debian 13 container on the node,
   made the way the site makes a guest, with at least 4 processors, 8 GiB
   of memory, 40 GiB of disk (the tests and the release builds;
   not measured) and outbound network. It is deleted at the
   end; nothing of the installation depends on it. What it reaches over
   the network: Debian's mirrors (`deb.debian.org`, `security.debian.org`)
   for the packages, `sh.rustup.rs` and `static.rust-lang.org` for the
   toolchain, crates.io (`index.crates.io`, `static.crates.io`) for the one
   `cargo fetch`, and PyPI (`pypi.org`, `files.pythonhosted.org`) for the
   `maturin` that builds the wheel. Copy the bundle and the script in, from the Mac,
   in the checkout of step 1. The first command asks for the container's
   address, which the site gave it when it was made; give it alone and answer
   it, then the two others:

   ```
   printf 'Address of the build container: '; read -r BUILD
   ```

   ```
   scp /tmp/procession.bundle "root@$BUILD:/tmp/procession.bundle"
   scp ci/package/build-in-container.sh "root@$BUILD:/tmp/build-in-container.sh"
   ```

3. In the container, as root, the environment of `ci/linux/Containerfile`:

   ```
   apt-get update
   apt-get install -y --no-install-recommends build-essential ca-certificates curl git openssh-client openssh-server openssl sudo util-linux bsdutils procps passwd login hostname rsyslog restic nodejs python3 python3-venv
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh
   RUSTUP_HOME=/opt/rust/rustup CARGO_HOME=/opt/rust/cargo sh /tmp/rustup-init.sh -y --no-modify-path --profile minimal --default-toolchain 1.97.0 --component clippy
   rm -f /tmp/rustup-init.sh
   chmod -R go+rX,go-w /opt/rust
   printf '%s\n' 'export RUSTUP_HOME=/opt/rust/rustup' 'export CARGO_HOME=/work/cargo-home' 'PATH=/opt/rust/cargo/bin:$PATH' 'export PATH' > /etc/profile.d/ci-rust.sh
   chmod 0644 /etc/profile.d/ci-rust.sh
   useradd --create-home --shell /bin/bash --uid 1000 --user-group builder
   chmod 0644 /tmp/procession.bundle /tmp/build-in-container.sh
   sudo -i -u builder rustc --version
   sudo -i -u builder cargo --version
   ```

   Expect at the end `rustc 1.97.0 (...)` and `cargo 1.97.0 (...)`. The
   toolchain is the one version the container run names by default; the
   package list is the image's, whole, so that the two environments differ
   in the architecture only. The directories under `/work` are made by
   the script in step 4.

4. In the container, as root, the script, with the bundle and the output
   directory `/work/out`:

   ```
   sh /tmp/build-in-container.sh /tmp/procession.bundle /work/out
   echo "exit code: $?"
   ```

   It makes `/work/cargo-home` and `/work/procession` for `builder` and
   gives it `/work/out`, then runs as `builder` in a login shell. It first
   clones the commit from the bundle (the four git commands of
   `ci/linux/inside/clone-bundle.sh`) and prints:

   ```
   == the commit, from /tmp/procession.bundle
   commit: <commit>
   ```

   Expect `<commit>` of step 1. Anything else: stop, the bundle is not of
   that commit.

5. The same run goes on with `cargo fetch --locked` and
   `wheel.sh --fetch` (the two steps that use the network), the workspace tests
   (`cargo test --workspace --locked --offline --no-fail-fast -- --show-output`)
   with `P_ERMIT_REQUIRE_PYTHON=1`, the repository engine's tests
   (`cargo test -p p-reserve-core -p p-reserve ... engine-tests`, with
   `PRESERVE_TESTS_STRICT=1` and `PRESERVE_REQUIRE_SSHD=1`), `package.sh` and
   `wheel.sh`, each after a line that starts with `==`. A red test
   does not stop it: the log ends with `RED, REPORTED, and they do not stop
   this release` and the failing tests, and the archive is made. A test program
   that does not compile stops it before the archive, with `FAIL: the workspace
   tests stopped for a reason that is no red test` (or `the engine tests`).
   `package.sh` prints
   `packaging the commit <commit> for x86_64 linux: player page porter preserve`, a
   line `== cargo build --release --locked --offline -p ... --bin ...`
   before each of the four builds with cargo's own output after it, and at
   the end:

   ```
   packaged the commit <commit>
     archive: /work/out/procession-<commit12>-x86_64-linux.tar.gz
     digests: /work/out/SHA256SUMS
     holds:
   ```

   followed by the list of the archive's entries and the line that says
   how to check them, then what `wheel.sh` prints, ending with
   `wheel: /work/out/p_ermit-...whl`, then `exit code: 0`. A line that starts with `STOP:`
   (it could not begin; exit code 2) or `FAIL:` (a step failed; exit code
   1) says why; report it with everything above it. A test that cannot run
   in the container says `SKIPPED` and passes; note how many there were.

6. On the Mac (the controller), in the checkout of step 1, fetch the three
   files and check the digests. As in step 2, give the first command alone and
   answer it:

   ```
   printf 'Address of the build container: '; read -r BUILD
   ```

   ```
   D=$HOME/procession-archives/by-hand-$(git rev-parse --short=12 HEAD)
   mkdir -p "$D"
   scp "root@$BUILD:/work/out/procession-*-x86_64-linux.tar.gz" "root@$BUILD:/work/out/p_ermit-*.whl" "root@$BUILD:/work/out/SHA256SUMS" "$D"
   (cd "$D" && shasum -a 256 -c SHA256SUMS && ls "$PWD"/procession-*-x86_64-linux.tar.gz)
   ```

   The last line also prints the archive's path. Expect `OK` for the wheel and for
   `procession-<commit12>-x86_64-linux.tar.gz`. The archive's line of
   `SHA256SUMS` is the digest the roll-out pins. The directory is not the
   one of a release of the same commit: the two archives have the same
   name and different digests ("From a release", above).

7. Where the archive lies for the roll-out: its roles take the archive
   as a path on the controller, from where it is copied to the guest, or
   as an https address, each with the sha256, stated by the site as a
   parameter of the binding. An archive built by hand has no address: it
   lies in the directory of step 6,
   `~/procession-archives/by-hand-<commit12>`, outside any tracked files;
   state the path step 6 printed, and the digest from `SHA256SUMS`, in the
   hosting site's binding. The archive of a release is stated by its
   address,
   `https://github.com/<owner>/procession/releases/download/<tag>/procession-<commit12>-x86_64-linux.tar.gz`,
   or by its path on the controller ("From a release", above), with the
   digest of its line in the release's `SHA256SUMS`. Both service bindings,
   the broker's and p-layer's, name the same archive and the same sha256:
   there is one archive per architecture, and each role takes its own
   binary and unit from it. State both values before either guest
   converges.

8. Delete the build container the way the site deletes a guest. On the
   Mac, `rm /tmp/procession.bundle`.

## 5. Keys and certificates

No agent generates, prints or holds any of these. This page names paths and
commands; it holds no key.

| Kind | What | Made by | Lands at |
|---|---|---|---|
| SSH, the approvals CA | signs the broker's certificate and the persons' approval-key certificates | the roll-out's gate, once, into its store; never by hand, never on a guest | private half: never on a guest. Public half: `/etc/page/site-ca.pub`, pledge's `broker.site_ca`, later the service's `site_ca` |
| SSH, the broker's signing key | signs clearances and what the broker says in its own name | the roll-out | `/etc/page/private/broker` and `broker.pub` |
| SSH certificate | the broker's own | issued with the approvals CA | `/etc/page/private/broker-cert.pub` |
| SSH, a person's four keys | delegation, confirmed, automatic, connection | the person, with `pledge keys create` on the Mac | the Mac; the public halves in the site file |
| SSH certificates | a person's `confirmed` and `automatic` keys | issued with the approvals CA | `/etc/page/certificates/kim-confirmed-cert.pub`, `kim-automatic-cert.pub` |
| SSH, the host key of the p-layer guest | certifies the service's key | the guest's own, Ed25519 or ECDSA P-256 | the guest; the public half in the site file's `hosts` |
| X.509, the TLS root | what pledge, pact and the service verify a TLS certificate with | the operator, by hand, on their own machine: a throwaway (section 6) | private half: never on a guest. Certificate: `/etc/page/tls/ca.pem`; pledge's `tls_root` on the Mac |
| X.509, a guest's TLS pair | the broker's listener and the listener of `player service` | the key on the guest, the certificate signed with the root by the operator (section 6) | `/etc/page/tls/host.key`, `host.pem`; `/etc/player/tls/host.key`, `host.pem` |

What the code asks of the approvals CA and its certificates:

- The CA key is an SSH key of type `ssh-ed25519` or `ecdsa-sha2-nistp256`;
  no other type is read (`SUPPORTED_KEYS` in `crates/p-act/src/sign.rs`).
  The same holds for every key it certifies. It is the anchor for
  signatures only, never the TLS root: pledge refuses a `site_ca` that is
  the key of its `tls_root`.
- A certificate is an OpenSSH **user** certificate with **exactly one
  principal**, **no critical option and no extension**, issued by that CA
  and no other. The principal is `broker` for the broker's own,
  `<person>:confirmed` or `<person>:automatic` for a person's approval key
  (`kim:confirmed`, `kim:automatic`).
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
ssh-keygen -q -s <approvals CA private key> -I broker -n broker -V <validity> -O clear <broker.pub>
ssh-keygen -q -s <approvals CA private key> -I kim-confirmed -n kim:confirmed -V <validity> -O clear <kim's confirmed key>.pub
ssh-keygen -q -s <approvals CA private key> -I kim-automatic -n kim:automatic -V <validity> -O clear <kim's automatic key>.pub
```

Each writes `<name>-cert.pub` beside the public key given. `-O clear` is
required: without it ssh-keygen adds extensions and the certificate is
refused. `<validity>` is ssh-keygen's own form (the check script of the
administrators' group uses `-1d:+30d`).

None of this is TLS. The approvals CA above is an SSH key and signs approval
certificates; the TLS root of section 6 is an X.509 certificate and lets a
client reach the right server. They are two keys, made by two parties, and
pledge refuses a configuration in which they are the same key.

## 6. TLS by hand: a throwaway root and one pair per guest

A roll-out takes each guest's TLS pair from the site's own CA (section 14,
point 6); this section is the way by hand, where no site CA stands behind
the installation. The operator makes
one throwaway root on their own machine and signs one server certificate
per guest with it. Nothing renews these; a file replaced by hand needs a
restart by hand. This is not the approvals CA of section 5.

### What the programs check

Read in the code and in the TLS library the lock file names (rustls 0.23,
its certificate verifier rustls-webpki 0.103, the `ring` provider).

- **TLS 1.3 only**, on every connection of this system: the broker's
  listener, pledge's and a service's connection to the broker, pact's to a
  service.
- **Server side only.** No program presents a client certificate and no
  listener asks for one. Who a caller is, is settled by signatures inside
  the connection. A server certificate needs no client authentication.
- **One trust anchor, no system roots.** A client trusts the root it was
  given and nothing else: pledge the certificates in `broker.tls_root`
  (PEM text in `config.json`; one or more certificates and nothing else),
  a service exactly one certificate in the file `broker.tls_root` names,
  pact exactly one certificate, which it gets in the bundle from pledge's
  `tls_root`.
- **The name.** The client checks the server's certificate for the name it
  dials: pledge for `broker.server_name`, or the host part of
  `broker.address` if that is absent; `player service` the same from
  `/etc/player.json`: it dials `broker.address` and verifies
  `broker.server_name`, the broker guest's DNS name, which the hand-made
  broker certificate must carry in its subject alternative name; pact for the host of the service's
  `url`. The name must be in the certificate's subject alternative name;
  the common name is not looked at. pact takes a DNS name only (an `https`
  URL with an IP address is refused before anything is sent). pledge would
  take an IP address as the name, which then needs an IP entry in the
  subject alternative name; use the DNS name.
- **The server's certificate** is an X.509 version 3 certificate, not a
  CA (a certificate with CA:TRUE is refused as a server's), valid now. If
  it has an extended key usage, that must include server authentication; a
  certificate without the extension is taken. Key usage is not looked at.
- **The root** is the anchor as given; chains of more than root and server
  certificate are possible and not needed here.
- **Key types.** For a server's key the library signs with ECDSA P-256 or
  P-384, Ed25519, or RSA. For a certificate's signature it verifies ECDSA
  P-256 and P-384 with SHA-256 or SHA-384, Ed25519, and RSA of 2048 to
  8192 bits with SHA-256, SHA-384 or SHA-512. This page uses ECDSA P-256
  for both keys.
- **The two files of a server.** The certificate file is PEM, the
  server's certificate first, then any intermediates; with a root that
  signs directly it holds one certificate. The key file is PEM. `page`
  takes the first private key in it and applies **no rule on owner or
  mode** to either file (`prepare` in `crates/p-age/src/main.rs` reads
  them as plain files): whatever `page-svc` can open is read. The shared service layer is stricter (`read_pair` in
  `crates/p-act/src/service/http_tls.rs`): exactly one private key, which
  must belong to the first certificate; the certificate file under the
  settings rule (owned by root or the service's account, no write bit for
  group or others); the key file under the secret rule (owned by root or
  the service's account, **no permission bit for group or others**).
- **The forms of a private key file.** Both listeners hand the key to the
  `ring` provider of rustls 0.23 (`with_single_cert` in
  `crates/p-age/src/tls.rs`, `any_supported_type` in `read_pair`), which
  takes RSA, ECDSA P-256 and P-384 as PKCS8 or SEC1 (`BEGIN PRIVATE KEY`,
  `BEGIN EC PRIVATE KEY`), and Ed25519 as PKCS8 only. What an installer
  needs: PEM; a P-256 key as PKCS8 or SEC1; an Ed25519 key as PKCS8; **one
  key per file**. With more than one, `page` takes the first
  (`PrivateKeyDer::from_pem_slice`) and `player service` refuses the file
  (`holds more than one private key`). A key that is none of these is
  refused by both (`page`: `tls: ...`; the service: `is not a key that can
  be used to sign`). This page makes P-256 keys.
- **When the files are read.** `page` reads `tls_cert` and `tls_key` once,
  at start. pledge reads its settings at the start
  of `pledge serve`. A service on the shared layer reads its pair at start
  and again every 60 seconds, and its two anchors once at start.

### What to make

| File | Content | Made where |
|---|---|---|
| the root's key | ECDSA P-256 | the operator's machine; never on a guest, never in the site's store; destroyed afterwards |
| the root's certificate | self-signed, CA:TRUE, valid a few weeks | the operator's machine; the only thing that leaves it |
| the guest's key | ECDSA P-256; owned by the service's account, 0600 | on the guest, where it stays |
| the guest's certificate | subject alternative name `DNS:<the name clients dial>`, CA:FALSE, server authentication, valid a few weeks | signed on the operator's machine from the guest's signing request |

`<broker name>` below is the DNS name of the broker guest exactly as
pledge's `broker.address` (or `server_name`) and a service's settings will
name it.

The DNS names of the MVP:

| Guest | DNS name | Port | In the certificate | Where a client names it |
|---|---|---|---|---|
| broker (`page`) | `broker.home.c-it-work.de` | 8443 | `DNS:broker.home.c-it-work.de` | `broker.server_name` in pledge's `config.json` and in `/etc/player.json`; the host part of `broker.address` (`broker.home.c-it-work.de:8443`) |
| p-layer (`player service`) | `player.home.c-it-work.de` | 8444 | `DNS:player.home.c-it-work.de` | the host of the `url` in `player.json`, which the service's entry names, or of the `player` entry in pledge's `services` (`https://player.home.c-it-work.de:8444/mcp`), which pact dials |

So `<broker name>` is `broker.home.c-it-work.de`, and the p-layer guest's
pair of the last item of "Who reads what" is made for
`player.home.c-it-work.de`. These are DNS and TLS names only: they are
independent of the host's name of section 2, the one in the site file and
in `/etc/player.json` as `host`.

### The commands

Written from the documentation of OpenSSL 3 (the `openssl` of Debian 13;
on a Mac the system's `openssl` is LibreSSL, for which they were not
checked: use an OpenSSL 3 there). **None of them was run.** The operator
runs them; no agent does, and no key is made by one.

On the operator's machine, the root, once:

```
mkdir -m 0700 ~/mvp-tls && cd ~/mvp-tls
cat > root.cnf <<'EOF'
[req]
distinguished_name = dn
prompt = no
x509_extensions = v3_root
[dn]
CN = procession MVP throwaway TLS root
[v3_root]
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
EOF
openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out root.key
openssl req -x509 -new -config root.cnf -key root.key -sha256 -days 30 -out root.pem
openssl x509 -in root.pem -noout -subject -dates -ext basicConstraints
```

Expect no output from the first two `openssl` calls, and from the third
the subject, two dates 30 days apart and `CA:TRUE`.

On the broker guest, as root, the key and the signing request. This comes
after the guest's first converge (section 9: step 1, then the stop at
step 2): the key is
given to `page-svc`, and `chown` can give a file only to an account that
exists. The roll-out accepts only the service account as the key's owner,
since a root-owned key at 0600 could not be read by the account.

```
install -d -o root -g root -m 0755 /etc/page/tls
cd /etc/page/tls
( umask 077; openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out host.key )
chown page-svc:page-svc host.key && chmod 0600 host.key
openssl req -new -key host.key -subj "/CN=<broker name>" -out /root/page.csr
```

Copy
`/root/page.csr` to `~/mvp-tls` on the operator's machine; it holds no
secret.

On the operator's machine, in `~/mvp-tls`, the certificate:

```
cat > page.ext <<'EOF'
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = DNS:<broker name>
EOF
openssl x509 -req -in page.csr -CA root.pem -CAkey root.key -CAcreateserial -sha256 -days 30 -extfile page.ext -out page.pem
openssl verify -CAfile root.pem page.pem
openssl x509 -in page.pem -noout -dates -ext subjectAltName
```

Expect `Certificate request self-signature ok` and the subject from the
signing, `page.pem: OK` from the verification, and the name under
`X509v3 Subject Alternative Name`.

Copy `page.pem` and `root.pem` to the broker guest and put them in place,
as root there:

```
install -o root -g root -m 0644 page.pem /etc/page/tls/host.pem
install -o root -g root -m 0644 root.pem /etc/page/tls/ca.pem
rm -f /root/page.csr
ls -l /etc/page/tls
```

Expect `host.key` as `-rw------- page-svc page-svc`, the two others
`-rw-r--r-- root root`. The key is the service account's own file, mode
0600, on both guests; the certificate and the root are root's, 0644.

### Who reads what

- On the broker guest: `page`, as `page-svc`, reads `host.pem` and
  `host.key`. Nothing reads `ca.pem` there but a person checking.
- On the Mac: the text of `root.pem` goes into pledge's `config.json`, as
  `broker.tls_root` (for the broker) and as the top-level `tls_root` (for
  `https` services named by hand, from where pact gets it in the bundle; for
  services from entries it is the first). pact has no file of its own.
- On the p-layer guest, for `player service`: its pair is made the same
  way under `/etc/player/tls` with its own name (the guest's DNS name that
  pact dials, the host of the service's `url`), the key owned by
  `player-svc`, 0600; `root.pem` as `/etc/player/tls/ca.pem`, the
  `broker.tls_root` of `/etc/player.json`.

### Checking the pair by hand

Before any start, `page check` (section 7) reads the pair exactly as
`page serve` would: a pair it cannot use is named in a line
`page check: certificate or key file: ...` or `page check: tls: ...`, a file
it cannot read in `page check: cannot read <path>: ...`. It does not prove
that a client accepts the certificate. For that, with the broker started
(section 9), on the broker guest:

```
openssl s_client -connect <broker name>:8443 -servername <broker name> -CAfile /etc/page/tls/ca.pem -tls1_3 </dev/null
```

Expect `Verify return code: 0 (ok)` and `TLSv1.3` in the output. A pair
`page` cannot use ends its start instead, with a line
`page serve: certificate or key file: ...` or `page serve: tls: ...`. From
the Mac, `pledge serve` saying that it is connected is the same proof with
the real client.

### Afterwards

When the installation is taken down: delete `~/mvp-tls` on the operator's
machine (the root's key is in it and must not outlive the test), remove
`/etc/page/tls` on the guest (section 12 removes `/etc/page`), and take the
root's text out of pledge's `config.json`. When the certificates end
before that (30 days), the broker keeps running and clients stop
connecting; make new ones the same way and restart `page.service`.

## 7. Checking the files without serving

Both programs of the guests have a verb that reads and refuses what
`serve` would, in its order, and binds, makes and writes nothing. They are
in the build this page describes. Run one after each file is written and
before a start.

`page check [--config FILE]` (default `/etc/page.json`). Exit 0 with two
lines on standard output:

```
page check: `page serve` would start with /etc/page.json
page check: not checked: binding the `listen` addresses and admin.sock (an address in use, a port that cannot be bound, another broker on admin.sock), giving admin.sock and the state directory to `administrators_group`, and whether a log that is not there can be made
```

Exit 1 with one line `page check: <what serve would say>` on standard
error; exit 2 for a wrong command line.

`player check [-c|--config PATH]` (default `/etc/p-layer.toml`, or the
defaults if it is missing). Exit 0 with:

```
player check: `player serve` would start with /etc/p-layer.toml or the defaults
player check: /run/p-layer is not there: `player serve` makes it (0755); under systemd, RuntimeDirectory= makes it
player check: not checked: binding the socket and `listen` (an address in use, a port that cannot be bound, a path too long for a socket), what is at the socket's path, and whether a missing socket directory can be made
```

The middle line appears only while the socket's directory does not exist,
as before the unit's first start. Exit 3 with one line `player: ...` as
`serve` would end.

Who runs `page check`. Run as the service account outside the unit
(`sudo -u page-svc /usr/local/bin/page check`, the form the roll-out
uses), it passes or fails
exactly as under the unit, whether or not that process carries the
administrators' group: it reads neither the process's supplementary
groups nor the environment, a runtime directory or `admin.sock`.
`page check` and `page init` read no environment variable, no `HOME` and
no terminal: the only variable p-age reads is a test hook. The
group's name is looked up in the group database only and refused if
unknown, if its gid is 0, or if it is the caller's primary group
(`resolve_group` in `crates/p-age/src/admin.rs`). What it needs of the
caller: its uid owns the state directory (`check_state_dir` in
`crates/p-age/src/perm.rs`); `register.json` is there, 0600 and readable;
the settings, the site file and the approvals CA's public half are owned by
root or the caller, not writable by group or others, and readable, as are
`tls_cert` and `tls_key`. With `log` set to `"stderr"`, as installed here,
nothing of the log is looked at; with a file instead, it can be opened for
appending, or, if it is not there, its directory exists (`FileLog::check`
in `crates/p-age/src/log.rs`). A missing or refused `directory.json` is no
refusal. The limit: after binding, `serve` gives `admin.sock` and the
state directory to the administrators' group (`give_to_group` in
`crates/p-ermit/src/socket.rs`, `open_dir_to_group` in
`crates/p-age/src/perm.rs`), which needs the
process to carry that group; `check` does not try this and says so in its
second line. So a passing check does not prove that the drop-in gave the
unit the group: after the start, look for the ready line in the journal or
run `page status` as an administrator.

`p-usher` has a check of its own (`p-usher --check`); it is not part of
this installation.

## 8. The smoke step: each binary once, by hand

After the guests exist and before the binaries are installed: does the
binary run on this guest, and does it read its files. As root, in the
unpacked archive. Nothing is installed, and everything made is removed at
the end.

### `player`, on the p-layer guest

```
mkdir -m 0700 /root/player-smoke
sed 's|^socket = .*|socket = "/root/player-smoke/run/p-layer.sock"|' ./contrib/p-layer/p-layer.toml > /root/player-smoke/p-layer.toml
test -x /usr/bin/ssh-keygen && echo ssh-keygen ok
bin/player --version
bin/player check --config /root/player-smoke/p-layer.toml
bin/player serve --config /root/player-smoke/p-layer.toml
```

- `ssh-keygen ok`: the prerequisite of section 2 is there. Without the
  line, install `openssh-client`.
- `--version` prints `player 0.0.0 (built from <commit12>)`, the commit of
  the archive's name.
- `check` prints the lines of section 7, with the throwaway path and the
  line that `/root/player-smoke/run` is not there, and exits 0.
- `serve` prints `player: serving on /root/player-smoke/run/p-layer.sock`
  and stays in the foreground. That line comes before the socket is bound;
  if it is followed by `player: ...: cannot bind the socket: ...` and the
  prompt, it did not start (exit code 3).
- In a second terminal on the guest:
  `curl --unix-socket /root/player-smoke/run/p-layer.sock http://localhost/api/host`
  prints one JSON object with `schema_version` and `cpus`; so does
  `bin/player host --format json --config /root/player-smoke/p-layer.toml`
  (exit 0).
- Stop it with Ctrl-C: it exits 0 and removes the socket.
- Remove: `rm -rf /root/player-smoke`.

### `page`, on the broker guest

Run it once the TLS pair of section 6 is in place, that is after the
guest's first converge has made `page-svc` and the pair has been placed
(section 9, step 2). (Before that, `check` and `serve` end with
`cannot read /etc/page/tls/host.pem: ...`, which still shows that the
binary runs and reads its settings.) The throwaway
settings name the example site file and directory, the
guest's own TLS pair, and, as a stand-in for the approvals CA's public half,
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
  "tls_cert": "/etc/page/tls/host.pem",
  "tls_key": "/etc/page/tls/host.key",
  "broker_key": "/root/page-smoke/broker",
  "site_ca": "/etc/ssh/ssh_host_ed25519_key.pub",
  "state_dir": "/root/page-smoke/state",
  "log": "stderr"
}
EOF
test -x /usr/bin/ssh-keygen && echo ssh-keygen ok
bin/page --version
bin/page init --config /root/page-smoke/page.json
bin/page check --config /root/page-smoke/page.json
bin/page serve --config /root/page-smoke/page.json
```

- `ssh-keygen ok`, as on the p-layer guest. Without it the broker still
  starts, but `status` reports `ssh-keygen-unusable` and exits 7.
- `--version` prints `page 0.0.0 (built from <commit12>)`, the commit of
  the archive's name.
- `init` prints `page init: the register is made`.
- `check` prints
  ``page check: `page serve` would start with /root/page-smoke/page.json``
  and its "not checked" line, and exits 0. If it exits 1, its one line
  says what `serve` would refuse; `serve` then ends the same way.
- `serve` prints, on standard error,
  `page: ready: the administrators' socket and the listeners are up` and
  stays in the foreground. Before that line it may print lines about the
  broker's certificate and the directory. Log entries come on standard
  error too, one JSON object per line (lines starting with `{`); this
  step makes none unless `directory.json` and the site file disagree. If it ends instead, the line
  starts with `page serve:` and names what it could not use (the settings,
  the site file, a TLS file, the register, the approvals CA's key); exit code 1.
- In a second terminal on the guest:
  `bin/page status --config /root/page-smoke/page.json` answers with the
  list of what holds and exits 7 (no valid certificate of its own). Exit 3
  would mean no broker answers.
- Stop it with Ctrl-C.
- Remove: `rm -rf /root/page-smoke`.

This step for `page` is written from the code and has not been run: that
`check` and the broker pass without the broker's key and certificate, and
what `status` then prints, is read in `crates/p-age/src/core.rs` and
`crates/p-age/SPEC.md`.

## 9. The broker guest, in order

As root on the guest. Each step is what a roll-out does, in its order; the
commands are the hand form.

The roll-out makes the account first and then asserts the three TLS files
of section 6, before it fetches the release or writes anything under
`/etc/page`. On a fresh guest the first converge therefore makes the
account and stops at that assert, with a message that names the three
paths, the owner and mode each must have, and what it found. The operator
then places the files and converges again. The account must exist first
because the key is given to it: `chown` needs an existing account, and a
root-owned key at 0600 could not be read by it.

1. The packages, the groups and the account.

   ```
   apt-get install -y sudo openssh-client
   groupadd --system page-admins
   useradd --system --no-create-home --shell /usr/sbin/nologin page-svc
   usermod -aG page-admins kim
   ```

   Expect no output after apt's. `id page-svc` lists `page-svc` only. The
   last line makes `kim` an administrator of the broker; it needs the
   account `kim` on this guest. Where the site has its group of
   administrators already, the `groupadd` line falls away and that group's
   name stands wherever this page says `page-admins`.

2. The three TLS files, by hand, as section 6 says: `/etc/page/tls/host.key`
   (`page-svc`, `page-svc`, 0600), `/etc/page/tls/host.pem` and
   `/etc/page/tls/ca.pem` (root, root, 0644). The first converge stops
   before this step; converge again once they are in place. A roll-out
   takes their paths, writes none of them, and stops if one is missing,
   has another owner or mode, or the account cannot read it.

3. The release. The roll-out fetches the archive named in the binding,
   checks its sha256 and keeps it unpacked under `/usr/local/lib/releases`; by
   hand, unpack it there and `cd` into its directory for the steps below.

4. The binary and the unit.

   ```
   install -o root -g root -m 0755 bin/page /usr/local/bin/page
   install -o root -g root -m 0644 ./contrib/p-age/page.service /etc/systemd/system/page.service
   install -d -o root -g root -m 0755 /etc/systemd/system/page.service.d
   printf '%s\n' '[Service]' 'SupplementaryGroups=page-admins' > /etc/systemd/system/page.service.d/administrators.conf
   chmod 0644 /etc/systemd/system/page.service.d/administrators.conf
   ```

   The drop-in gives the broker's process the administrators' group, which
   it needs to hand `admin.sock` to that group. Its name is the one in
   `administrators_group` of the settings. Without a group in the settings
   there is no drop-in.

5. The directories.

   ```
   install -d -o root -g root -m 0755 /etc/page /etc/page/certificates
   install -d -o page-svc -g page-svc -m 0700 /etc/page/private
   install -d -o page-svc -g page-svc -m 0700 /var/lib/page
   ```

   The last line makes the state directory, once. The unit does not make
   it: a unit that named it would have systemd set its group back at every
   start, and the broker refuses its own 0710 under another group. A
   roll-out makes the directory only when it is not there, and never
   changes the mode or group of one that is.

6. The files, each with the owner and mode of section 2: the settings
   (`install -o root -g root -m 0644 ./contrib/p-age/page.json /etc/page.json`),
   the site file, `directory.json`, the approvals CA's public half, the persons'
   certificates, the broker's key with its public half and its certificate.
   The three TLS files are in place since step 2.

7. The register, once. A missing register refuses every start by design,
   and an existing one is never made again (`page init` refuses).

   ```
   sudo -u page-svc /usr/local/bin/page init
   ```

   Expect `page init: the register is made`. A roll-out runs this only
   when `/var/lib/page/register.json` does not exist.

   Then the check, as the service account:

   ```
   sudo -u page-svc /usr/local/bin/page check
   ```

   Expect the two lines of section 7 and exit code 0. A roll-out runs it
   after every file it writes and does not start the unit on exit 1.

8. Start.

   ```
   systemctl daemon-reload
   systemctl enable --now page.service
   systemctl status page.service --no-pager
   journalctl -u page.service --no-pager -n 20
   ```

   Expect `active (running)` and, in the journal, the line
   `page: ready: the administrators' socket and the listeners are up`.
   Only that line says that the broker serves; systemd reports the unit
   started as soon as the program runs. The log is in the same journal:
   `journalctl -u page.service -o cat --no-pager | grep '^{'` prints the
   entries, one JSON object per request; the other lines start with
   `page`.

9. The first check, as `kim`, without sudo:

   ```
   /usr/local/bin/page status
   ```

   Expect exit code 0, a line `administrators: group page-admins (gid N)`,
   a line `directory: source model, as of <as_of>`, and the broker's
   certificate with its days left. The exit codes: 0 in order; 3 no broker
   answers (not running, or the caller is not in `page-admins`); 5
   degraded (the register cannot be stored, or no valid `directory.json`);
   6 an enabled person has no valid certificate for a purpose; 7 the broker
   has no valid certificate of its own. Run as root it works and says
   `page: recorded as root; run without sudo to be recorded by name`.

   The directory line has three forms: `directory: source <source>, as of
   <as_of>` when a `directory.json` is loaded; `directory: none (<why>)` or
   `directory: none` when not. The roll-out's last assert matches the first
   form. With a directory loaded a line `directory age seconds: N
   (directory_max_age_seconds: not set)` follows it.

After the first start `ls -ld /var/lib/page` shows `drwx--x---` with the
group `page-admins`, and `admin.sock` in it `srw-rw----`.

### A second start

A stopped broker leaves `/var/lib/page` as it had it: `page-svc`, the
administrators' group, 0710, with `register.json` (0600) and a stale
`admin.sock`. Nothing else touches the directory: the unit does not name
it, so systemd changes neither its mode nor its group. What the broker
does with what it finds at the next start, in this order:

1. It reads the register, and before that looks at the directory: 0700 is
   taken; 0710 is taken only if the directory's group is the
   administrators' group of the settings. The group of `register.json`
   plays no part (its mode must have no bit for group or others), nor does
   that of the stale socket.
2. Then it binds: a directory of its own at 0700 or 0710 is made 0700; a
   stale `admin.sock` that nobody answers on is removed; the new socket is
   given to the group (0660), then the directory (0710).

| What the broker finds | The start |
|---|---|
| what it left: 0710 with the administrators' group; or 0700 | works |
| 0710 with another group, or with no group in the settings; any other mode | fails with `page serve: /var/lib/page can be read or written by someone but its owner (mode 710); it must be 700` (the mode it found) |

The second row needs a hand on the directory or on the settings: someone
changed the directory's group, or `administrators_group` was changed or
removed while the directory stayed at 0710. Then, as root,
`chmod 0700 /var/lib/page` and start again; the broker gives the directory
to the group of the settings itself.

The first thing to look at on a real guest:

```
systemctl restart page.service
journalctl -u page.service --no-pager -n 20
ls -ld /var/lib/page
```

Expect the ready line again and `drwx--x--- page-svc page-admins`.

Two tests show the broker's side:
`a_state_directory_left_at_0710_by_the_last_run_is_accepted_at_start` (the
register is read and the socket bound) and
`the_directory_is_the_guard_at_every_step_of_bind` (a 0710 directory is
made 0700 before anything is bound). The refusal was measured once with
the same call and another group.

What needs a restart (`systemctl restart page.service`): a changed
settings file or site file, a renewed TLS pair. What does not: a changed
`directory.json`, and a certificate added to or removed from
`/etc/page/certificates` (each read again within about a minute).

### The hosts list and the order of a first roll-out

The broker starts with `"hosts": []`. A call for a host that is not in the
list is refused `bad-request` when the broker vets it, before it is held:
the person sees nothing, and the agent gets refused, invalid. The site file
is read only at start, so a host added to the list counts only after a
restart. The order of a first roll-out:

1. The broker, with an empty hosts list.
2. The service guest.
3. Its SSH host key's public half into the site file's `hosts`.
4. The broker again, with a restart.

## 10. The p-layer guest, in order

As root on the guest, in the unpacked archive (the roll-out keeps it under
`/usr/local/lib/releases`, as on the broker guest).

The roll-out's role for this guest, its first half, the root daemon
(written from the deploying side's description, not run on a host):

- The binary and the unit come from the release unchanged.
- `/etc/p-layer.toml` is written with keys the daemon reads. `Config` in
  `crates/p-layer/src/config.rs` accepts among others `socket`, `listen`
  and `sample_interval`, which take effect, `admin_group` and
  `[[debug_wrapper]]`, which are read, checked and without effect, and
  `user_group`. The role writes `socket` and `sample_interval`, and the
  three keys of the change path: `user_group`, derived from the site's
  entitlement `rt-tuning` (at c-it-work it renders `ent-rt-tuning`),
  `change_socket_account = "player-svc"` and
  `change_socket_group = "player-change"`, with the group `player-change`
  whose only member is `player-svc`. `listen` is not written, so no TCP
  listener opens. This is what a site built on the deployment project
  does, not procession's contract.
- The new file is checked with `player check --config <new file>` before it
  replaces the old one.
- After the start, a request over the view socket is repeated until it
  answers.
- The hardening drop-in is not installed. The shipped unit carries no
  sandboxing directive, so nothing in it asks for nesting in an
  unprivileged container (section 13).

The hand form:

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

   The readiness check of the daemon from the command line, as any user on
   the guest:

   ```
   /usr/local/bin/player host --format json
   ```

   Expect the record of `/api/host` as one JSON object and exit 0: the
   daemon answered. Exit 3 means it could not be reached (the message names
   the socket and asks whether `player serve` is running) or it failed; 4
   means a usage error or a request the daemon refused. The command reads
   `/etc/p-layer.toml` for the socket as `serve` does; `--config PATH`
   names another file. `player threads`, `player irqs` and `player kernel`
   take the same options and exit the same way.

3. The account of the person: `kim`, an ordinary login, with the uid the
   site's person row states.

4. The service, `player service` (section 2), in this order. The heavy
   point: `player service setup` certifies the service key with the
   guest's **live** host key (`host_key`, `/etc/ssh/ssh_host_ed25519_key`),
   and the broker verifies the service's requests against the public half
   the site file's `hosts` lists for this host. So these must be
   byte-identical, as our code compares them: the host's name (`host` in
   `/etc/player.json`, the `host` of the site file's entry, the host part
   of the certificate's principal `player@<host>`, and `service.host` of
   every call), and the key (the site file's public half for the host is
   the public half of the live `/etc/ssh/ssh_host_ed25519_key`).

   1. The guest exists, with its live SSH host key.
   2. The deploying side imports the live host key's **public half** into
      the model's slot for this host's key (it is not generated anew) and
      commits it. *Their commands, not ours.*
   3. The broker is converged again and restarted, so that its site file's
      `hosts` now names this guest with that key (section 9, the hosts
      list). *Their commands.* The role compares the live public half with
      the committed one before setup and refuses on a difference.
   4. The service half, as root on the guest (the role's form is theirs;
      the hand form here):

      ```
      useradd --system --user-group --no-create-home --shell /usr/sbin/nologin player-svc
      install -d -o root -g root -m 0755 /etc/player /etc/player/tls /var/lib/player
      install -d -o player-svc -g player-svc -m 0700 /var/lib/player/used
      install -o root -g root -m 0644 ./contrib/p-layer/player.json /etc/player.json
      # edit /etc/player.json: host, broker.address, broker.server_name, url;
      # without a site SSH CA remove url and host_cert
      # the TLS files of section 6 under /etc/player/tls (host.key player-svc's, 0600), and /etc/player/site-ca.pub
      /usr/local/bin/player service setup --config /etc/player.json
      chown player-svc: /etc/player/service-key
      chmod 0600 /etc/player/service-key
      sudo -u player-svc /usr/local/bin/player service check --config /etc/player.json
      for u in p-layer-agents.service p-layer-agents-setup.service p-layer-agents-setup.timer; do
        install -o root -g root -m 0644 ./contrib/p-layer/$u /etc/systemd/system/$u
      done
      systemctl daemon-reload
      systemctl enable --now p-layer-agents.service p-layer-agents-setup.timer
      sudo -u player-svc /usr/local/bin/player service status --config /etc/player.json
      ```

      Expect from `setup` the line that it made the service's key and a
      certificate valid 30 days; from `check` the line that `serve` would
      start and the line of what it did not check (`check` runs as
      `player-svc`: the TLS key is `player-svc`'s, and the shared layer
      reads a key only as its owner or when root owns it, so as root `check`
      refuses `tls_key`); from `status`
      `player service status: ready: ...` and exit 0. Exit 3 from `status`
      names the first thing not ready (the daemon, the broker settings, or
      nothing accepting on `listen`). `serve` refuses to start as root and
      exits 3 on refused settings; the unit does not restart on 3. The
      chown is needed once: a renewal by the timer keeps the key and gives
      the new certificate to the key's owner, and the running service reads
      the certificate at every signature, so it needs no restart.

## 11. The first checks a person does

1. On the Mac, as `kim`:

   ```
   ssh -L 8080:/run/p-layer/p-layer.sock kim@<p-layer guest>
   ```

   and in a browser on the Mac `http://localhost:8080/`. Use `localhost`
   (or `127.0.0.1`, `[::1]`); under another name the daemon answers 403.
   Expect four pages: `/` Host (a map of the CPUs with their busy share,
   the load), `/threads` (every thread of the guest with policy, priority,
   affinity, command line, and a filter form), `/irqs`, `/kernel`. A page
   shows the reading of the moment it was asked for; reload it for a new
   one. In a container the IRQ and Kernel pages show the node's interrupts
   and command line, and Threads shows the guest's processes only.

   The same four views are on the guest's command line:
   `player host`, `player threads`, `player irqs` and `player kernel`, each
   `--format text|json` (`text` is the default).
2. On the Mac, with `pledge serve` running and its `config.json` naming the
   broker: pledge says that it is connected and shows the standing. On the
   broker guest `page status` still exits 0.
3. On the broker guest, as `kim`: `page block kim` prints
   `blocked and stored: kim`, pledge on the Mac shows the block,
   `page unblock kim` lifts it. `/var/lib/page/register.json` names the uid
   and the account that blocked.
4. A call through `pact` to p-layer: `pact tools` lists `player_host`,
   `player_threads`, `player_irqs`, `player_kernel`; `player_host` runs
   without a dialog under the default ceilings, `player_threads` asks and
   returns the person's own threads only. `pact tools` also lists the
   three change tools; a change needs `change_socket_account`,
   `change_socket_group` and `user_group` in `/etc/p-layer.toml`, which the
   deployment's role writes (section 10). In this container the
   change a person approves is the affinity of a thread of their own, or
   its nice value upward (section 2).

## 12. Undo

Broker guest, as root:

```
systemctl disable --now page.service
rm -f /etc/systemd/system/page.service
rm -rf /etc/systemd/system/page.service.d
systemctl daemon-reload
rm -rf /var/lib/page /etc/page /etc/page.json /usr/local/bin/page
userdel page-svc
groupdel page-admins
```

This removes the register with every block and delegation in it, and the
broker's key. `/var/lib/page` is removed by hand here, since the unit never
owned it. The log stays in the journal until the journal's own retention
drops it. p-layer guest, as root:

```
systemctl disable --now p-layer-agents.service p-layer-agents-setup.timer p-layer.service
rm -f /etc/systemd/system/p-layer-agents.service /etc/systemd/system/p-layer-agents-setup.service /etc/systemd/system/p-layer-agents-setup.timer
rm -rf /etc/systemd/system/p-layer-agents.service.d /etc/systemd/system/p-layer-agents-setup.service.d
rm -rf /etc/player /etc/player.json /var/lib/player
userdel player-svc
rm -f /etc/systemd/system/p-layer.service /etc/p-layer.toml /usr/local/bin/player
rm -rf /etc/systemd/system/p-layer.service.d
systemctl daemon-reload
```

`/etc/player` holds the service key and the TLS key: removing it ends
that key; the site file's entry for the host stays until the deploying
side removes it.

`/run/p-layer` goes with the unit. The account `kim` is not this
installation's and stays. The TLS files went with `/etc/page`; what to
destroy off the guests is in section 6.

## 13. Unit sandboxing

The two units carry no sandboxing line, because such lines need mount
namespaces and a unit that asks for them does not start in an unprivileged
container without nesting. The drop-ins beside the units hold them; install
one as `hardening.conf` in the unit's drop-in directory where the guest has
nesting, then `systemctl daemon-reload` and restart the unit. If the unit
then fails with `status=226/NAMESPACE`, the guest does not support them:
remove the drop-in. Neither drop-in has been tried anywhere.

## 14. Differences to settle

Where the code today and what the roll-out's side asks do not meet, or a
point is open. Neither side is bent here.

1. **The owner and mode of a TLS key.** Settled, and the rule is not
   widened. `read_pair` in `crates/p-act/src/service/http_tls.rs` reads
   the key with `read_secret_checked`, and `check_secret_owner_and_mode`
   in `crates/p-ermit/src/settings.rs` refuses a file with any permission
   bit for group or others, and one owned by neither root nor the running
   user; a key owned by root at 0600 passes the rule and cannot be opened
   by the service's account at all. This installation gives the key to
   the service's account at 0600 on both guests (`page-svc` on the broker
   guest, `player-svc` on the p-layer guest); certificates and the root
   are root's, 0644. The roll-out does not hand a service the host's key
   file in place: a drop-in gives it to the unit with `LoadCredential=`
   (point 6). `page` itself applies no rule to `tls_key` today (`prepare`
   in `crates/p-age/src/main.rs` reads it as a plain file) and gets the
   same secret rule later.
2. **Section 6 against the roll-out's text on the hand-made TLS**, where
   the code decides. `page` takes the first private key of a key file
   that holds several; only the shared layer refuses a second one and a
   key that does not belong to the first certificate. `page` has no rule
   on the owner or mode of its TLS files at all, so a key that others can
   read is not refused by it today; the roll-out's own assertion is the
   only guard until it gets the rule of point 1. One self-signed certificate as both root and server certificate
   is not possible when it is a CA: the library refuses a CA certificate
   as a server's.
3. **The anchors are paths for a service and values for pledge.** A
   service's `broker.tls_root` and `broker.site_ca` name files
   (`BrokerBlock` in `crates/p-act/src/service/settings.rs`); pledge's
   hold the PEM text and the key line (`BrokerEntry` in
   `crates/p-ledge/src/config.rs`).
4. **The change socket** of section 2 is the roll-out's form, confirmed by
   the designer: root's socket in `/run/p-layer`, group `player-change`,
   0660; the daemon admits exactly the uid of the configured account; two
   settings, the account and the group, looked up by name at start, where
   an unknown name, uid 0 or gid 0 stops the start and fails
   `player check`; without them no change socket is bound. The daemon
   binds it with `change_socket_account` and `change_socket_group`
   (`Config` in `crates/p-layer/src/config.rs`, `bind_change` in
   `crates/p-layer/src/server.rs`), serves `POST /act` on it, and answers
   every other path with the refusal `not_built`.
5. **The site file's form.** The built broker reads the stage 2 form of
   section 2 (`SiteFile` in `crates/p-age/src/site.rs`): lists, no
   `services`, no `ca`, no `settings`. `crates/p-age/SPEC.md` says the
   forms freeze with stage 3.
6. **A TLS key from systemd's credentials.** Decided by the operator on
   2026-11-28 and built by the roll-out: every site has its own CA, and
   both guests take their TLS pair from it. A drop-in `tls.conf` gives
   the unit (`page.service`, `p-layer-agents.service`) the host's key with
   `LoadCredential=tls.key:<the host's key>`; systemd copies it at each
   start into `/run/credentials/<unit>/`, and the settings name `tls_key`
   there; the certificate and the root are read in place. The copy is
   made only at start, so a new key needs a restart, which the roll-out
   does; a renewed certificate under the same key is read again within a
   minute. A unit's credentials exist only while it runs, so the roll-out
   runs `check` in a transient unit given the same credential. Not
   verified: whether the copy passes the secret rule (a regular file, no
   permission bit for group or others, owned by root or the running
   user). systemd delivers it either owned by the account at 0400, which
   passes, or root-owned with an access list for the account, which shows
   as a group bit and is refused. The roll-out's hand check H10 sees it
   on each guest. If it finds the key refused, how the rule changes here
   is not decided, and nothing is widened meanwhile.

Settled on 2026-11-24 and built here: the administrators' group reaches
the unit through a drop-in, not through the shipped unit; both programs
have a `check` verb; the names of section 2, the ports 8443 and 8444 and
`/usr/local/bin` are accepted; the archive reaches the roll-out as a path
on the controller or an https address with its sha256; a changed settings
file, site file,
`directory.json` or TLS pair needs a restart, which the roll-out does (the
broker since takes a changed `directory.json` by itself);
the unit stops the broker with SIGINT, the one signal it ends in order on;
the state directory is made by the installer and named by no line of the
unit, so that a restart finds it as the broker left it; the log goes to
standard error (`"log": "stderr"`, `StderrLog` in
`crates/p-age/src/log.rs`) and the journal keeps and rotates it, so there
is no log file to rotate; `--version` names the commit the binary was
built from (section 4).

## 15. Not verified

- The release workflow (section 4): its first run, a dry run on
  2026-11-30 at 8a674dd, built and tested on x86_64 Linux in docker, with
  one test target red for a fault of its fixture. It then had a macOS job on
  GitHub's hosted runner, which gave it no runner: on 2026-11-30 twice on
  `xcode-27`, the macOS 27 image, a preview, and on 2026-12-01 once on
  `macos-26` ("The job was not acquired by Runner of type hosted"). That job
  is gone. The workflow as it is now (2026-12-23) has not run: a dry run that a
  push to `agent/candidate` starts, with a Linux job on GitHub's runner that
  builds and attests and a Mac job on a runner on the operator's Mac that builds
  the unsigned archive, and a tag run that only verifies and publishes the Linux
  files of that dry run. Not seen: the time and the disk a run takes, the artifacts
  handed from the dry run to the tag's run, the attestation made in the dry run and
  its verification in the tag's run (`gh attestation verify` with
  `--signer-workflow`, `--source-ref`, `--source-digest`, `--deny-self-hosted-runners`),
  the draft and its publishing, a fetch by url without a credential; that GitHub
  takes `branch=agent/candidate` and no event filter on its list of runs and gives
  `head_branch` of a dispatch as `agent/candidate`; that a skipped job's conclusion
  is `skipped` and a run with it is a success; that a run's artifacts carry
  `workflow_run.head_sha`; that a job that waits for a runner stays queued and
  that a second push while it waits cancels the older pending Mac run (the job's
  concurrency group); that the runner takes the labels `self-hosted`, `macOS`,
  `ARM64` and `procession-mac`. The four actions it uses were pinned from their
  release tags without a run.
- The runner on the operator's Mac (`ci/runner/`): its start command and the
  hook that refuses a job outside the allowed events, refs and workflow are not
  built, and nothing of the workflow has run on that runner. What the start as
  a job in the account's own launchd domain rests on is read on the Mac by
  `sh ci/runner/account-trial.sh jobprobe`, which no record here says has run.
  Not seen on a Mac: whether the Mac's test steps (the Swift tests of the key holder and
  the dialog, `mac-apps`, the flow tests) pass in an account that no person
  logs in to and that is entered through launchd, and what they take of time,
  memory and disk under `taskpolicy -b`; that a job started from a plist in the
  account's own launchd domain has itself as its responsible process for TCC;
  that nothing of the account's domain outlives the job but Apple's own agents;
  that the runner's job runs outside the person's session; that a failing hook
  ends the job before its first step and which variables it sees; whether a
  standard account may install a crontab; what the Mac's account and the
  runner's registration (`generate-jitconfig`) do against the real GitHub; and
  GitHub's repository settings that the design counts on (approval for fork
  pull requests, no secret, no environment, collaborators and deploy keys), which
  the guest cannot read.
- `ci/package/release.sh` as the promotion (section 4, "From a release") has not
  run on a Mac or against GitHub. Its earlier form ran once on a Mac, on
  2026-12-08 at `6d13e43`: its compile passed (3 min 54 s), it found `main`
  pushed, started a dry run, found it and waited for its end, which was a
  failure; the failing job's log could not be had, and the run stopped only
  after 102 minutes. The promotion, `ci/package/mac-dry-run.sh` and the limits have
  run only against stand-ins, on Linux (`ci/package/tests/release-test.sh`,
  `ci/package/tests/mac-dry-run-test.sh`). Not seen: how `perl` and `ps` end a
  call on a Mac, a connection to GitHub that stalls, a question of ssh for a
  passphrase under a limit, whether `gh` answers for a run's jobs, artifacts and
  logs as the stand-in does (the artifact's `digest` field and the zip's redirect,
  the job's log, the log line that carries the Mac job's digests), `unzip` as
  macOS has it, the push of `main` and of a tag, the branch name a tag's run
  carries, the release's fields, the keychain's dialogs (at least one for each
  of the two identities; how many `codesign` brings in all is not seen), the
  notary, the staple and Gatekeeper on an archive that came from a runner's
  account. The Mac's tests of the dry run came after that run and have run only
  against a stand-in for the candidate's sweep, on Linux: whether each step
  passes on a Mac, the key holder's fake required in the workspace tests
  included, how long they take, and whether any of them puts a question on a
  screen is not seen. The check that a signed package carries only the operator's
  own team and holder profile
  (`a_signed_package_carries_only_the_operators_own_team_and_holder_profile`) is
  in `ci/package/tests/run-tests.sh`, which runs on a Mac only, and has not run.
- The Mac archive (section 2): `ci/package/build-mac.sh` has not run, only
  its tests against stand-ins that model neither GitHub, Xcode, cargo nor
  `package.sh`. `package.sh` has not run on a Mac with a real Xcode, nor
  there for a release: the darwin archive was made once by it on a Mac, with
  a stand-in for `xcodebuild` and of no release (`ci/package/README.md`).
  Not seen either: the workspace tests in a fresh clone on the Mac and
  whether they leave a file there that `package.sh` refuses, the time a run
  takes, a build under a `DEVELOPER_DIR` that `xcode-select` does not name,
  the licence command, `gh release view` with the fields the script asks
  for, the release `mac-unsigned-<tag>`.
- `preserve` with its engine in the release (section 4): `package.sh` made
  the x86_64 archive with it on Debian 13 outside the release container on
  2026-12-07 (`ci/package/README.md`, "What has run"). The workflow has not
  built it, and it has not run on a host or on a distribution other than Debian
  13. The engine's tests, which the release build now runs before it packages,
  have not run in the release container.
- The way by hand on the node (section 4), and with it
  `ci/package/build-in-container.sh`: written from the scripts, never run
  on Linux.
- The wheel (section 4): `ci/package/wheel.sh` has not fetched its
  `maturin` itself and has not run in the release container or on a Mac, and
  no release holds a wheel. Not seen: GitHub keeping the `+` of its name, a
  fetch of it by url, an install of it on a host, and the Mac's wheel
  loading from a downloaded file.
- The apps of pledge and preserve in the package (section 2): never compiled
  with SwiftUI, bundled by the real build, signed, installed or removed. Not seen:
  that `pkgbuild` takes the component list as written, that `codesign` shows no
  entitlement of an app, that the installer leaves `/Applications` as it was,
  and that a release's `pledge` lets each signed app in and drops its program
  signed ad hoc (the hand steps are built, `package-run.sh --phase app` and
  `--phase preserve-app`, and have run only against stand-ins).
- The signing on the Mac (section 2): nothing signed under the
  identifiers, no package built, notarized, published or installed.
  `ci/package/sign-mac.sh` ran only against stand-ins, and never on an
  archive `build-mac.sh` really made. Not seen either: what the keychain asks
  and how often, and the package or the unsigned archive on another person's
  Mac.
- `player service` never ran on a host or on Linux: its tests run on a Mac
  against a scripted broker and the daemon's own code on a fixture tree.
  No real broker, pledge, pact or agent; no TCP or TLS listener of it was
  bound; `setup`, `check` and `status` were not run by hand; the order of
  section 10, step 4, and its commands were not run.
- No unit was started; `systemd-analyze verify` was not available where
  the units were written. The example files are read by their programs'
  readers in tests (section 3), on a Mac.
- No unit was started, so neither the first start nor a restart of
  `page.service` was seen: that systemd leaves `/var/lib/page` alone when
  no line of the unit names it is how such a unit is expected to behave,
  not something observed.
- The smoke step of `page` (section 8).
- The log in the journal: no unit was started, so no entry was seen in
  `journalctl`. A test sees the entry as a JSON line on the standard
  error of `page serve`
  (`the_log_goes_to_standard_error_when_the_settings_say_so_and_no_file_is_made`).
- `--version` naming the archive's commit: shown on the Mac with
  `PROBE_BUILT_FROM` set by hand, not in an archive made by `package.sh`.
- Everything of section 6: no openssl command there was run, no certificate was made, no TLS connection was tried.
- The Linux archive was never made on Linux, and no check of this
  repository has built for x86-64 Linux.
- TLS between the guests and from the Mac; pledge against a broker on
  another machine.

## 16. Hand check: changing a person's own thread

Written for the commit that added this section; never run. A result is
recorded with the date, the commit and the environment, and is valid for
that commit only. It covers what no test here can: every real syscall
(cpuset narrowing, the kernel's refusals, the clamp of `setpriority`,
`SCHED_RESET_ON_FORK`), a real `/proc/<pid>/limits` and a live task's
facts, `SO_PEERCRED` admission of `player-svc`, and the act's line reaching
the journal.

On a Debian 13 VM (not a container), as root unless stated.

Setup:

- `/etc/p-layer.toml`: `user_group = "<grp>"`,
  `change_socket_account = "player-svc"`,
  `change_socket_group = "player-change"`. `kim` is a member of `<grp>`.
- If the hardening drop-in is installed, it must no longer carry
  `RestrictRealtime=true`: its own comment says that line refuses a
  realtime policy. Then: `systemctl restart p-layer`
- As `kim`: `sleep 600 &` (P is its pid). `tid`, `start_time` and `comm`
  come from: `player threads --text sleep --format json`
- Each request is sent as:
  `sudo -u player-svc curl -s --unix-socket /run/p-layer/change.sock -H 'Content-Type: application/json' -d '<body>' http://localhost/act`

Checks:

- H1: nice from 0 to 5: done. `ps -L -o tid,ni -p P` shows 5, and
  `journalctl -u p-layer -n 3` shows the act line. Then nice from 5 to 0:
  `nice_below_limit` (stock limits).
- H2: nice with from 3 while the live value is 5: `value_moved`. A wrong
  `start_time`: `target_changed`. A sleep started by root:
  `not_own_thread`.
- H3: under stock limits, policy other 0 to fifo 10: `rt_not_permitted`.
  Then `prlimit --pid P --rtprio=10:10`; fifo 10: done (`chrt -p P` shows
  `SCHED_FIFO` priority 10); fifo 11: `rt_priority_over_limit`.
- H4: as `kim`, `systemd-run --user --scope -p AllowedCPUs=0 sleep 600 &`,
  then affinity from its current set to every online CPU: done with
  effective 0.
- H5: with P at rtprio limit 10 (H3): `chrt -R -r -p 5 P`, then policy
  rr 5 to fifo 5 through the daemon. `chrt -p P` must show
  `SCHED_FIFO|SCHED_RESET_ON_FORK`.
- H6: as `kim`, curl on `change.sock`: Permission denied (the file mode).
- H7: once end to end: an agent's MCP call to `player_set_nice` or `player_set_affinity`, approved
  by `kim`: done, and the journal line carries the call id the agent saw.
