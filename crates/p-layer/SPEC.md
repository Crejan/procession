# p-layer - specification

A player for realtime hosts: starts, places and tunes the processes of a
host and shows them running. One daemon per host, a web UI, a script-friendly
CLI and a TUI. Binary `player`.

It merges two earlier tools: clockwork (host view and tuning: CPU topology,
threads, IRQs, kernel parameters) and the process lifecycle of labcommander
(workspaces of systemd user units, start and stop, persistent tuning, debug
wrappers, logs). Siblings: p-usher enforces where RT threads may run, p-rover
diagnoses, p-roc is the shared library.

License: MIT OR Apache-2.0. Distribution: crates.io (`cargo install p-layer`).

## Problem

Working on a realtime host means starting a set of programs, pinning each to
the right CPUs at the right priority, checking where their threads and the
IRQs that feed them actually run, and changing that while they run. Today
that is `systemctl --user`, unit files edited by hand, `chrt`, `taskset`,
`/proc/irq/*/smp_affinity_list`, `journalctl` and `top`, each with its own
view, and a tuning that lives either in a unit file or only in the running
process, with nothing showing which.

## Scope

- One host, one daemon (`player serve`), many users.
- User services in workspaces (systemd user units), not system units.
- Tuning of threads, IRQs and units: affinity, policy, priority, nice.
- Monitoring of units, threads, CPUs and IRQs at about 1 Hz.
- Non-goals: no enforcement (p-usher), no diagnosis rules of its own (it
  shows p-rover's findings), no IPC monitoring (p-lumber), no automatic
  tuning, no multi-host dashboard in v1.

## Architecture

```
browser ──ssh -L──┐
player CLI ───────┼──> /run/p-layer/p-layer.sock ──> player serve (root)
player tui ───────┘         HTTP + WebSocket          ├─ p-roc (proc, sys, knobs)
                                                      ├─ user managers (D-Bus, as the user)
                                                      └─ journal
```

- `player serve` runs as a system service and listens on a Unix socket.
  HTTP for pages and commands, one WebSocket per client for live data.
- **Identity from the socket.** The daemon reads the peer's uid with
  `SO_PEERCRED`. A browser reaches the socket through SSH local forwarding
  (`ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:8080:/run/p-layer/p-layer.sock host`, the browser at
  `http://127.0.0.1:8080/`): sshd connects as the
  logged-in user, so the uid is that user's. No passwords, no TLS, no
  sessions of the daemon's own.
- **A forwarded port shows and changes nothing.** It is open to every
  account on the client machine, and each of them arrives with the
  forwarding user's uid. So the uid of a forwarded connection grants
  views only; the README says so. A change from a browser comes through a
  session the person's pledge opened (see Agents and browser sessions).
- **Socket mode.** The socket has mode 0666 in a directory owned by the
  daemon's user and writable only by it. Every directory above it, up to
  the root, is owned by root or the daemon's user and is not writable by
  its group or by others unless it is sticky; a symlink on the way has one
  of these two owners, and the directories it leads through are checked
  alike. The daemon checks this when it binds and refuses to start
  otherwise. Every local account may connect; identity is the kernel's. The daemon shows every process's
  command line to every local account, also where `hidepid` or
  `ProtectProc` would hide it from the caller.
- An optional TCP listener (`listen`, default off, loopback only) serves
  read-only: it has no peer identity.
- **Which requests are served.** A request is served only when it carries
  exactly one `Host` and that is a loopback name (`localhost`, `127.0.0.1`
  or `[::1]`, with or without a port), on every route and both listeners:
  a page whose own name was rebound to this machine is served nothing. An
  `Origin`, when present, must name the authority of `Host`; this refuses
  the WebSocket of a page from another site. A request whose
  `Sec-Fetch-Site` is present and neither `same-origin` nor `none` is
  refused, so a page of another site, or of another port of the same
  machine, cannot time a view. No CORS header is sent and no preflight is
  answered. No `GET` changes state.
- The CLI and the TUI use the same socket and the same API.
- **No account exhausts the daemon.** The connections of one uid are
  capped (those that pass a descriptor with their first message, the CLI's
  and the TUI's, apart from the others, which a forwarded `player web` may
  hold), and the work of one tick is bounded. The numbers are set after a
  measurement on a real host; they are not fixed yet.

## Authorization

| Who | May |
|---|---|
| everyone | view everything (as `ps` does) |
| a member of `user_group` | manage units of their own workspaces; tune their own threads |
| admin (root or `admin_group`) | the above for every user; IRQ affinity, IRQ thread priority, kernel threads, enable lingering |

Who may have changes made is decided by membership in the group that the
setting `user_group` names, as primary or supplementary group, read from the
account database at every act. It binds every path of a person: an
approved call through the service and a person using the CLI on the host
directly. The admin row (root or `admin_group`) is separate and not bound
by it. The key has no default: the group is the site's. With the key
absent or empty, or no such group, no person may change anything, the
views are unaffected, and `player check` names it and exits 0. There is no uid range and no rule for root, for the service's account or
for a login shell. A site that puts root into the group lets an approved
call for login root retune any thread whose four uids are 0, within the
target's limits. Built for an approved call through the service and for the
CLI's own threads (the person is the uid the kernel read from the socket).

An administrator is root (uid 0) or an account that is a member of
`admin_group`, read from the account database at every act like `user_group`
(the account's uid must name the same login back). The CLI's acts are made
as the one the kernel read from the socket: an administrator tunes any
thread, a kernel thread and an IRQ thread included, and an IRQ's affinity;
the rows that bound a person (the thread's owner, a kernel thread, the
allowed set, the target's limits) do not bound them, and `user_group` does
not either. What stays is what makes a value one the kernel can take: a
policy offered (other, fifo, rr), CPUs that are online, a value in its range.
Anyone else is refused `not_admin` on an IRQ, and keeps the person's rows on
a thread (`not_own_thread`, `kernel_thread`): asking for the act another way
gives no more. Built for the CLI; not built for the service and the pages:
not before stage 3 (the operator's P2 of 2026-11-24), and then it needs the
delegation to name the admin group, checked in the daemon too, with the host
confirming the membership.

A thread is a person's own when all four of its uids (real, effective,
saved, filesystem) equal the person's uid. A kernel thread is never
changed for a person.

Tuning limits for non-admins:
- A FIFO or RR setting, and an affinity for a thread that is FIFO or RR,
  need an affinity inside p-usher's allowed set (read through p-roc from
  p-usher's status file when present and well-formed, else from
  `/etc/p-usher.toml`); otherwise they are refused with the reason, since
  p-usher would move the thread anyway. An empty allowed set refuses
  nothing. The set bounds no other change and never a thread whose result
  is not realtime. An allowed set that cannot be read refuses these two
  changes; it is never taken as empty. An empty `/etc/p-usher.toml`, or one
  cut off before `allowed_cpus`, reads as a file without that key: the set
  is then the isolated CPUs, none on a host without `isolcpus`, so without a
  status file these two changes may be allowed where the whole file refuses
  them, and the thread keeps what it got. The file is therefore replaced by
  a rename, never written in place.
- The bound for raising a realtime priority and for lowering nice is the
  target process's own soft `RLIMIT_RTPRIO` and `RLIMIT_NICE`, read from
  `/proc` at the act, the same as `chrt` or `renice` by hand. Switching a
  thread to FIFO or RR from another policy needs a soft `RLIMIT_RTPRIO`
  above 0; lowering a realtime priority, raising nice and leaving realtime
  are not bounded. Limits that cannot be read refuse lowering nice and any
  FIFO or RR setting; they are never taken as a default.
- With stock limits (both 0) a person gets affinity, nice upward and
  leaving realtime. On a host where the site grants limits (some site
  profiles give every login rtprio 90 and nice -20), `user_group` is the
  only gate between a person and those priorities on their own threads.

## Agents and browser sessions

A change that does not come from the CLI or the TUI on the host comes
through the approval system ([`doc/approvals.md`](../../doc/approvals.md)),
by one path for a person's agent and for a person's browser.

- **The service.** `player service` is the service `player` of the
  approval system: a process of its own under an account of its own,
  built on p-act's service layer. It takes signed calls, rates each one
  for its parameters, obtains approval and clearance, and hands an
  approved act to the daemon over a socket that only its account can
  open: the person, the call's identifier, the act. It decides nothing
  about who may what.
- **The service's entry.** With the settings `url` (where agents reach it)
  and `host_cert` (the path of the host's SSH host certificate), both or
  neither, the service enters itself in the broker's list of services
  ([`doc/approval-formats.md`](../../doc/approval-formats.md), section 13):
  once it listens, and again when its certificate or the host's has
  changed. With neither it sends nothing. Entering never stops or delays
  serving: a failure is a line in the service's log, the same one at most
  once an hour, and a second line of `player service status`, which changes
  no exit code. `status` reads it from `broker-entry.json` in `used_dir`.
  `player service check` makes an entry and verifies it, sends nothing, and
  exits 3 if it would not be good. The code is the shared service layer's.
- **The service's account and the change socket.** The account is
  `player-svc`. Whoever holds it can act as any member of `user_group`,
  within the table of what may be changed. Two settings of the daemon,
  `change_socket_account` and `change_socket_group`, name the account and
  the group; they are looked up by name at start. Both absent means no
  change socket. One alone, an unknown name, uid 0 or gid 0 stops the
  start and fails `player check`. The change socket is the file
  `change.sock` beside the view socket, root's, of that group, mode 0660;
  the daemon admits exactly the uid of the configured account and drops
  any other peer unanswered. On it the daemon serves the act on a
  person's own thread, `POST /act` (affinity, nice, policy), and `POST /unit`
  and `POST /undo` (below); every other request is answered as not built.
- **The change tools.** `player_set_affinity`, `player_set_nice` and
  `player_set_policy` take `tgid`, `tid`, `start_time`, `comm`, `from`
  and `to`; the daemon acts only while the live value is `from`. A call
  rates by its own `from` and `to`: affinity, nice, a policy to `other`
  and a lower priority of the same realtime policy are open, recoverable,
  brief; a policy into realtime, to a higher realtime priority, or fifo and
  rr swapped is open, recoverable, outage, as are parameters that do not
  parse and a realtime policy kept at its priority.
- **The person becomes a uid.** The person named in the approval must be
  a POSIX login that resolves on the host to a uid. No such account, a uid
  that two names share, or no answer from the account database refuses
  the act. The daemon applies the authorization table to that uid with the
  groups the host gives it, `user_group` among them (see Authorization); an
  admin act also needs the delegation to name the admin group, and not before
  stage 3 (the operator's P2 of 2026-11-24), checked in the daemon. The journal
  records the uid and the call's identifier. Built for a person's own
  thread; the admin act is not built for the service.
- **The unit acts and the undo.** Ten tools of the service take the rest of
  what the CLI does for a person's own: `player_start`, `player_stop`,
  `player_restart`, `player_enable`, `player_enable_replace` and
  `player_disable` (`ws`, `unit`), `player_tune_unit` (`ws`, `unit` and the
  four values, an empty string for one not set), `player_debug` (`ws`,
  `unit`, `preset`), `player_debug_clear` and `player_undo` (an optional
  `id`, else the person's last change). An approved call is a `POST /unit`
  or `POST /undo` on the change socket with the person's login and the call's
  identifier, which the daemon takes through the functions of the CLI's routes
  (the same checks, one code path) for the person that the login resolves to
  in `user_group`; an administrator's act is not built for the service, so
  the undo of one is refused `not_admin`, and a unit's tuning goes by the
  person's rows on its threads also where the account is an administrator's.
  The journal line of a unit act carries `call=`. Built, as are the controls
  of the pages (the Units and Changes pages). Rated as the operator's decision D7
  has them, so that none of them but the removal of a wrapper is ever
  automatic: open, recoverable, brief for the removal of a wrapper; open,
  lasting, outage for start, restart, enable and enable_replace (they run a
  command the call does not show); secret, lasting, outage for a debug
  wrapper; open, recoverable, outage for stop, disable, a unit's tuning and
  the undo (an undo whose old value the service cannot see). Not built:
  lingering and an IRQ's affinity, which are an administrator's.
- **A browser session is a delegation.** The person opens it as they
  start an agent: `pledge agents start`, with its presence check, piped
  into `ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:8080:<socket of player web>
  host player web`. `player web`
  holds the delegated key in memory, serves the pages over a socket of
  the user's own, and signs a call for each change a page asks for. The
  delegation's two ceilings decide what the person is asked: an act rated
  at or below the automatic ceiling is approved unasked, one above it is
  put to the person on their own machine, and an act rated at the top of
  a scale is always put to them. The session ends with the delegation,
  when the person or an administrator withdraws it, or when `player web`
  exits.
- **The session in the browser.** `player web` prints the address to
  open, with a secret of this session in its fragment; the page keeps it
  in the tab's session storage, takes it out of the address and sends it
  with each change. Without it `player web` signs nothing. A view needs
  no secret.
  Built (`player web`, feature `web`): it reads the bundle from standard
  input as `pact` does (the key and certificate stay in its memory, and, as
  `pact` does before it reads, the process is made without core files and,
  on Linux only, not dumpable), serves
  on a socket of the person's own (mode 0600, only that uid may connect;
  default `player-web.sock` in `/run/user/<uid>`), and prints
  `http://127.0.0.1:<port>/#<secret>`, the secret being 32 bytes from the
  system's random source. The forward and the address name one loopback
  address, `127.0.0.1`, because a port held by another account of the client
  machine then stops ssh (`ExitOnForwardFailure=yes`) before the command
  runs, so no secret is printed; `localhost` would bind two addresses and ssh
  goes on with one. It serves the daemon's pages as the daemon renders
  them for a session (the same pages, with the script `session.js` and, on
  each thread of the Threads page, a `Tune` control that opens the forms of
  the three thread changes: affinity, nice, policy) and the assets, and only
  these; the checks on `Host`, `Origin` and `Sec-Fetch-Site` are the
  daemon's, on every route. A change is `POST /web/act`; the header
  `X-Player-Session` must hold the secret (compared in constant time) before
  the body is read, and nothing is signed otherwise. The values of the form
  are checked by the service's own rule for each position before the call is
  signed, the call is the tool `player_set_affinity`, `player_set_nice` or
  `player_set_policy` of the bundle's service `player` (its `host` is the
  bundle's only one, or `--host`), it waits as an agent's call does, and the
  page shows the outcome. The session ends when the person's certificate
  ends, when the connection that carried the command ends (standard output
  is closed), or on SIGTERM, SIGHUP or SIGINT; the socket file goes with it.
  The daemon's own change routes are no part of the session, and a change
  made on the daemon's socket through a forwarded port is refused as before
  (S1 A). The pages of a session carry a control for each act of the service:
  on the Units page the verbs of a unit, its tuning form and a debug wrapper
  to set or clear, on the Changes page an undo on each change. Not built:
  lingering and the IRQs, the admin acts.
- **An agent** reaches the service by MCP with its own delegation, as it
  reaches any service.

## Workspaces and units

From labcommander:

- A workspace is a directory of `.service` files: `<ws>/<hostname>/` for
  this host, `<ws>/` as shared fallback. A user registers workspaces in
  `~/.config/p-layer/workspaces.toml` or in the UI.
- Units are linked into the user's systemd manager (`LinkUnitFiles`), so the
  workspace stays the source; link state is enabled, disabled or conflict
  (another file of that name is linked). Replacing a conflicting link is an
  explicit action.
- Lifecycle: start, stop, restart, enable, disable, daemon-reload. State
  shown: active and sub state, main PID, restarts, start time.
- A user's units only outlive their session with lingering; the UI shows
  whether it is on, and an admin can enable it. Built: `player linger <login>
  [--off]`, an administrator's act that the daemon makes itself through
  logind (`SetUserLinger`, non-interactive) on the system bus, for any
  account; it writes in no path a person controls. Refused `not_admin`
  before logind is asked, and `logind_refused` where logind refuses.
- **Acting as the user.** Talking to a user manager and writing into a
  workspace happen in a short-lived child that has dropped to the user's
  uid and groups before it connects to `/run/user/<uid>/bus` or opens a
  file. The daemon never writes as root into a path a user controls.
  Built for the lifecycle: the child is the daemon's own program run as
  `player unit-helper` with a cleared environment (`HOME`, `USER`,
  `LOGNAME`, `PATH`, `XDG_RUNTIME_DIR`), nothing but its three standard
  streams, killed after 45 s (with the group it leads, the helper being in its
  own; its pipes are read with that deadline and closed when it ends); at
  most two run for a uid at once. A caller waits for the answer of a unit
  act or a unit's tuning longer than that, 50 s (a job is given up at 30 s
  and answered `job_pending`), so that the answer reaches it; a view and a
  thread's act keep 10 s. It reads
  the person's `workspaces.toml` and the workspace directory, and calls
  systemd over D-Bus; it writes nothing itself (`LinkUnitFiles` is the
  user manager's act). A workspace is named by the last component of its
  directory, and the units of one are its `*.service` files (no template).
  A unit's `link` is `enabled`, `disabled` (also: not linked) or `conflict`;
  `start`, `restart` and `enable` link the file first, a conflict is
  refused `unit_conflict`, and `enable --replace` replaces a link, never a
  file of the person's (`unit_conflict_file`). The user manager is reached
  on its bus only: a host without `/run/user/<uid>/bus` is refused
  `user_manager`. The helper also writes, as the person: the tuning keys of
  a workspace's unit file and the debug drop-in (below), each replaced in one
  step; the daemon's hardening drop-in leaves `/home` writable for it
  (`ProtectSystem=full`).

## Tuning

Every change is a p-roc `Change`: it records the value it replaces, is
checked against the live value before it is applied, and is logged to the
journal with the uid that asked for it. The UI offers undo of a user's
recent changes (the reverted `Change`).

A revert is an ordinary change, checked against the same rules: it
succeeds where the limits allow the old value, so with stock limits the
undo of a nice raise is refused. The old value comes from the daemon's own
record, never from the call. An undo does not outlive a daemon restart. A
change that has a later change of the same knob on the same thread is not
undone before that one (`not_latest_change`); an undone change leaves the
record. Built for the CLI: a person's own threads, and an administrator's acts
on any thread and on IRQs (an administrator's act is undone by the
administrator's rules, and refused `not_admin` once they are none). An IRQ
is a subject of its own: a later change of another IRQ holds nothing back.
Undoing an IRQ's affinity writes the old mask back; the CPU the kernel picks
inside the mask (`effective_affinity_list`) may not be the one before.

- **Unit (persistent).** `CPUAffinity`, `CPUSchedulingPolicy`,
  `CPUSchedulingPriority`, `Nice` written into the workspace unit file
  (atomically, the rest of the file and its comments kept), then applied
  live to every thread of the unit's processes that still carries the
  unit's previous setting, which is what a restart would produce. Built
  (`player tune <unit>`): the threads come first, each knob of each thread
  that still carries the file's previous value is one act of the thread
  tuning by the same rules, and a refusal leaves the file as it was; then the
  helper, as the person, writes the file, if it still has what was read
  (`unit_file_moved`), and the manager reloads. A key the file does not set
  counts as systemd's default (all online CPUs, `other`, 0, 0). A unit that is
  not running has the file written and nothing else checked: its limits are
  those of the person's own manager at the next start. Values that only a
  drop-in sets are not seen, and a key is set, not taken away (but a
  `CPUSchedulingPriority=` goes where the policy becomes `other`).
- **Thread (live).** Affinity, policy, priority, nice of a single thread;
  not persistent. The UI marks a thread whose live setting differs from its
  unit file.
- **IRQ (admin).** Affinity of an IRQ, priority of its IRQ thread; effective
  affinity shown next to the requested one. Not persistent; the UI says
  where a boot-time pinning (a script, irqbalance) would undo it.
- **From p-rover.** For a unit's main process, `prover analyze --static`
  runs in-process (p-rover is also a library); its findings and their
  `Change`s are shown and can be applied through the same path.

## Debug wrappers

From labcommander: presets `strace`, `ltrace`, `valgrind`, `perf record`,
`heaptrack`, plus custom commands from the config. labcommander's `gdbserver`
preset is not one here (below).

- Implemented as a drop-in, `~/.config/systemd/user/<unit>.d/50-p-layer-debug.conf`,
  that resets `ExecStart=` and sets the wrapped command. The workspace unit
  file is not touched; removing the drop-in removes the wrapper.
  (labcommander rewrote `ExecStart` and kept the original in an
  environment variable.)
- Output files go to `$XDG_RUNTIME_DIR/p-layer/<unit>.<tool>`, not `/tmp`.
- **`gdbserver` is no built-in preset.** Its port, even on loopback, is open to
  every account of a host (the rule above for a loopback port), whoever
  connects first controls the debugged program and through it the person's
  account, and Debian 13's gdbserver 16.3 cannot listen on a Unix socket. A
  site whose hosts have one trusted account each adds it as a wrapper of
  its own; `--once` ends the session when the person leaves:

  ```toml
  [[debug_wrapper]]
  id = "gdbserver"
  command = "/usr/bin/gdbserver --once 127.0.0.1:2345"
  ```

  A unit that carries the preset's drop-in from before is still listed with
  its wrapper and cleared as before; setting `gdbserver` is refused
  (`wrapper_unknown`, with the reason) until the site has added it. Not built:
  a relay through a Unix socket that only the person reaches, which would give
  start under gdb back on shared hosts.
- A wrapper takes effect on the next start; the UI says so.

Built (`player debug <unit> <preset>`, `--clear`): the presets and the
configured `[[debug_wrapper]]` ids, as the drop-in above (it also sets
`RuntimeDirectory=p-layer` and `RuntimeDirectoryPreserve=yes`, so that the
output directory is there); the preset commands are `strace -f -tt -o {out}
--`, `ltrace -f -o {out} --`, `valgrind
--log-file={out}`, `perf record -g -o {out}`, `heaptrack -o {out}`, each as
`/usr/bin/<tool>`. A unit with no `ExecStart=`, several, or a prefix other
than `-` and `:` is refused (`exec_start`), and a drop-in of that name that
`player` did not write is neither replaced nor removed
(`debug_dropin_foreign`). A command of the person's own is not built: the
site's own commands are the `debug_wrapper` entries.

## Monitoring

| View | Content |
|---|---|
| Host | topology map (packages, cores, SMT siblings, NUMA, role per CPU) with load per CPU; load average and run queue; isolation sources; p-usher state and recent interventions; count of p-rover findings |
| Units | per workspace: state, PID, CPU %, RSS, threads, fds, restarts, switch rates, minor/major faults, I/O bytes, uptime, tuning (file vs live) |
| Threads | filter by kind, CPU, policy, unit, text; per thread: start time (with the tid it names the thread within a boot), policy, priority, nice, last CPU, allowed set, CPU %, switch rates, kind, description |
| IRQs | per IRQ: name, chip, devices, affinity and effective affinity, rate per CPU, IRQ thread and its priority, description; `LOC` and IPI rates per CPU |
| Kernel | cmdline parameters with descriptions, isolation, RT throttling, irqbalance |
| Logs | journal of a unit, paged by cursor, live tail |

In the host view the CPUs are those `/sys/devices/system/cpu/online` names, which in a container can be only the guest's; the siblings come from the kernel's topology and can name CPUs that are not listed; the view gives no CPU count of the host.

Values are sampled at 1 Hz, and only for what some client subscribes to.
p-usher's state comes from its status file (`/run/p-usher/state.json`).

Role per CPU: isolated when sysfs isolated or `isolcpus=` names it, else
housekeeping; `isolated_by` lists every source that names the CPU.

The thread filter takes `kind`, `cpu` (a CPU in the thread's allowed set),
`policy`, `unit` and `text`, as a query string on `/api/threads` and in the
topic `threads?<filter>`.

## Web UI

- Server-rendered HTML (`askama`), `htmx` with its WebSocket extension for
  live updates, the topology map as SVG rendered by the server. No Node, no
  build step: templates and the few vendored files (`htmx`, its WebSocket
  extension, a stylesheet) live in `crates/p-layer/templates/` and
  `assets/` and are embedded into the binary, so `cargo install` ships them
  and the UI works offline.
- Pages: Host, Units, Threads, IRQs, Kernel, and Changes (the person's own
  changes, each with its undo); light and dark. The Units and Changes pages are
  made for the person who asks (the helper reads as them; the record is theirs),
  not from a sampled view, and not live.
- The page layout of clockwork's views is the reference; its Vue code is not
  ported.

## WebSocket protocol

One WebSocket per client at `/ws`. A page names what it shows in the URL
and gets bare fragments (see Pages below). For every other client every
message is one JSON object in an envelope:

```json
{ "v": 1, "type": "...", "id": "optional request id", "topic": "...", "data": {} }
```

- Client → server: `subscribe { topics, format: "json" }`,
  `unsubscribe { topics }`, `ping`.
- Server → client: `snapshot` (the full state of a topic, each tick),
  `event` (lifecycle changes, applied changes, journal lines), `error`,
  `pong`.
- Topics: `host`, `units/<workspace>`, `unit/<name>`, `threads?<filter>`,
  `irqs`, `kernel`, `logs/<unit>`, `events`.
- `format: "json"` sends the typed records of the HTTP routes, for the TUI
  and the CLI. Another value is refused.
- Commands go over HTTP (`POST /api/...`, JSON in, JSON or an HTML fragment
  out) in v1. The envelope reserves `type: "command"` with `id`, and a
  matching `result`, so commands can move onto the socket later without a
  new protocol version.

`topics` and `format` stand inside `data`; `format` is required. A
subscribe is not acknowledged. The first subscribe on a connection gets a
snapshot at once, a later one at the next tick. Unknown members are
refused. Limits: 32 topics per connection, 64 KiB per message, 128
characters for `id` and 256 for a topic.

**Pages.** A page connects to `/ws?format=html&topic=<topic>`, with
`topic` once for each topic it shows (the `ws-connect` attribute of htmx's
extension). A `format` or a topic that is refused refuses the upgrade,
with the error body of the HTTP API. On such a connection every message of
the server is the live part of a page as the page itself holds it, its
outer element marked `hx-swap-oob`, sent each tick; a part that cannot be
read says so in its place. The server reads no message from the client.
The topics and the limits are those above.

## HTTP API

```
GET  /api/host | /api/threads | /api/irqs | /api/kernel
GET  /api/workspaces | /api/units/<ws> | /api/units/<ws>/<unit>/logs?cursor=
POST /api/units/<ws>/<unit>/{start,stop,restart,enable,disable,force-enable}
POST /api/units/<ws>/<unit>/tuning        { affinity?, policy?, priority?, nice? }
POST /api/units/<ws>/<unit>/debug         { preset } / DELETE
POST /api/users/<login>/linger            { enable }
POST /api/threads/<tid>/tuning            { affinity?, policy?, priority?, nice? }
POST /api/irqs/<n>/affinity               { cpus }
GET  /api/changes
POST /api/changes/<id>/revert
GET  /ws
```

Responses carry `schema_version`; an error names the check that refused it
(authorization, allowed set, priority limit, value moved since it was read).
Adding a member to a view record does not change its `schema_version`;
removing a member or changing a member's meaning does. The threads record
gained each thread's start time under this rule and stays at version 1.

Rates over plain GET: `null` in the first reading, then relative to the
previous reading, whoever asked for it; a reading younger than half
`sample_interval` is returned again.

## CLI and TUI

Both run on the host, as the user, and can do everything the pages can.

- `player <command> [--format text|json]`. Exit codes as in p-rover (0 ok,
  3 failed, 4 refused); `player serve` exits 3 when it cannot start.
  - `player check [--config PATH]` loads and validates the configuration
    as `player serve` does and applies `serve`'s check to the directories
    above the socket's directory and, if it exists, to that directory; if
    it does not exist, it says that `serve` makes it (under systemd,
    `RuntimeDirectory=` does). It binds,
    makes and writes nothing, exits 0 or 3 with `serve`'s message, and says
    in one line what only binding shows.
  - `player --version` prints the crate's version and the commit the binary
    was built from: `player 0.0.0 (built from <commit>)`.
  - `player keys` prints one line per settings file the build reads
    (`/etc/p-layer.toml`, and `/etc/player.json` with the service): the
    path, then the keys its reader accepts, taken from that reader's code,
    in declared order, separated by single spaces, a nested key as
    `table.key`. It reads no file, asks no daemon and exits 0. The release
    archive records the lines in `BUILD-INFO`.
  - Views: `host`, `threads [--kind] [--cpu] [--policy] [--unit] [--text]`,
    `irqs`, `kernel`; the records of the HTTP routes.
  - Tuning: `tune --tid <tid> [--cpus] [--policy] [--priority] [--nice]`
    (a thread, and as admin a kernel thread or an IRQ thread), `irq <n>
    --cpus`, `changes` (the caller's recent changes, each with its id),
    `undo [<id>]` (reverts one, by default the caller's last). Built:
    `tune`, `irq`, `changes`, `undo`. `tune` takes the live
    values as `from`, applies affinity, policy and nice in that order and stops
    at the first refusal, naming what it did before; the routes are
    `POST /api/threads/<tid>/tuning`, `POST /api/irqs/<n>/affinity`,
    `GET /api/changes` and `POST /api/changes/<id>/revert`, and a change is accepted only on a
    connection whose first message passed a file descriptor (S1 A: an SSH
    channel carries bytes only, so nothing sent to a forwarded port can
    pass one; the daemon reads the first bytes of every connection with
    `recvmsg` and closes what came with them). A relay that the user writes
    and runs on the host to speak the handshake is the residual. The
    priority of an IRQ thread is `tune` on its tid. `irq` takes the IRQ's live
    affinity as `from` and answers with the CPUs the kernel serves it on.
  - Units: `ws list`, `ws add|remove <dir>`, `status [<unit>]`,
    `start|stop|restart|enable|disable <unit>`, `enable <unit> --replace`
    (replaces a conflicting link), `tune <unit> [--cpus] [--policy]
    [--priority] [--nice]`, `debug <unit> <preset> | --clear`, `logs <unit>
    [-f]`. `ws add` and `ws remove` write the user's `workspaces.toml`
    themselves, without the daemon. Built: `ws`, `status`, `start`, `stop`,
    `restart`, `enable` (with `--replace`) and `disable`, each with `--ws
    <name>` where a unit's name is in more than one workspace, on
    `GET /api/workspaces`, `GET /api/units/<ws>` and `POST
    /api/units/<ws>/<unit>/{start,stop,restart,enable,disable,force-enable}`;
    the acts are behind S1 A and `user_group` (or an administrator). Also
    built: `tune <unit>` (with `--ws`), `debug <unit> <preset>` and
    `debug <unit> --clear`, `logs <unit> [-f]` (a view: the pages of the
    route, asked again every second for `-f`) and `linger <login> [--off]`
    (an administrator's act; not in the list above, for lingering belongs to
    an account, not to a unit).
  - The browser: `web [--port <n>] [--socket <path>] [--host <name>]
    [--config <path>]` reads a delegation from standard input, prints
    `http://127.0.0.1:<port>/#<secret>` (port 8080 unless given) and serves
    until it is ended (see Agents and browser sessions). Built, for the
    three thread changes.
- `player tui [--config <path>]`: the views live (host with its CPU map,
  threads, IRQs, kernel, units, a unit's log, the person's changes), and on
  the selected row the action the CLI has for it, sent as the request the CLI
  sends. **T1, the confirmation:** a change is sent only after a screen that
  shows what will be done, the live values beside the new ones and the
  request itself; `Enter` applies and `Esc` leaves, and for what a Change
  cannot undo (a unit's start, stop, restart, enable replacing a link, a debug
  wrapper set or cleared) `Enter` is followed by a second key, `y`, that the
  screen names, so a stopped realtime process is never one key away; any other
  key does nothing, and says so. A key that changes the screen (a form, the
  confirmation, its second key, an answer) is the last key of its read: the
  rest of what was typed or pasted with it is dropped, and so is what the
  terminal received while the program asked the daemon, so that `Enter` and
  `y` apply only what was drawn before they were pressed. Built, as
  the CLI does it: the views are read over the HTTP routes once a second,
  not over the WebSocket (whose topics for units and logs are not built).
  Not in it: `ws add|remove` and `linger`, which are commands of their own.

## Configuration

`/etc/p-layer.toml`, every key optional:

```toml
socket = "/run/p-layer/p-layer.sock"
# listen = "127.0.0.1:3100"          # read-only TCP, off by default
admin_group = "wheel"                # root and its members are administrators
sample_interval = "1s"               # at least 100ms

[[debug_wrapper]]                    # in addition to the presets
id = "ltrace-net"                    # letters, digits, _ and -, not a preset's
command = "/usr/bin/ltrace -e socket+connect -o {out}"   # absolute path, one line, no %
```

`user_group` names the group whose members may have changes made (see
Authorization). It has no default; the group is the site's. Built for an
approved call through the service.
`change_socket_account` and `change_socket_group` name the change
socket's account and group, both or neither (see Agents and browser
sessions).

## Privileges

`player serve` runs as root under systemd (`contrib/p-layer.service`). The
unit carries no sandboxing line, so that it starts in an unprivileged
container; the hardening is a drop-in beside it
(`contrib/p-layer-hardening.conf`) for a host where such lines work. The
drop-in fits the daemon, drops none of the capabilities named below and
hides no process. It carries no `RestrictRealtime`, which would refuse a
realtime policy on a person's own thread. One of its lines goes when IRQ
tuning is built: `ProtectKernelTunables` (it made `/proc/irq` read-only; it is
gone from the drop-in); another, `ProtectHome`, went with workspaces (the unit helper reads the person's home), and `ProtectSystem=strict` became `full` (the helper writes the person's unit files and drop-ins under `/home`). It needs `CAP_SYS_NICE`
(other users' threads), write access to `/proc/irq/*` (root-owned files) and
`CAP_SETUID`/`CAP_SETGID` (acting as a user); in practice root. Without
them it serves read-only and says which capability is missing.

One root daemon serves every user and acts as the user in a short-lived
child (see Acting as the user). labcommander ran an agent per workspace as
the user, with `CAP_SYS_NICE` set on the binary, which lets any user
re-prioritise any process.

## Porting source

- clockwork (`backend/`): readers and writers → p-roc; routes → HTTP API;
  `descriptions` → p-roc `describe`; the watchdog → p-usher. Vue frontend
  not ported.
- labcommander: `core/domain.rs` (`UnitConfig`, `UnitStatus`,
  `ProcessInfo`, `UnitMetrics`, `LinkInfo`, debug wrappers),
  `adapter-system-linux` (systemd over D-Bus, unit file editing, process
  metrics), the CLI commands and the TUI's process view.
- Not ported: the iceoryx2 transport, agent discovery and the per-workspace
  agent (one daemon per host replaces them), the IPC monitor and benchmarks
  (p-lumber), the async ports-and-adapters layer (p-roc's rooted readers
  and a fake systemd backend cover testing).

## Tests

- HTTP and WebSocket handlers against p-roc fixture trees and a fake
  systemd backend: subscribe, snapshot, event, error envelope.
- Authorization table: user × target × action → allowed or the refusal
  reason; RT outside the allowed set; priority over the limit.
- Unit file editing: tuning keys written, other lines and comments kept,
  atomic replace; debug drop-in written and removed.
- Change path: applied, skipped because the value moved, reverted.
- `SO_PEERCRED` identity on a real socket; TCP listener refuses commands.
- Integration (Linux, root-gated): a user unit in a temp workspace started,
  tuned, wrapped and stopped.

## Phases

1. Read-only daemon: socket, identity, WebSocket, Host, Threads, IRQs and
   Kernel pages.
2. The CLI on the views; tuning of threads and IRQs with authorization,
   the change journal and undo, in the CLI. Built (`tune`, `irq`, `changes`,
   `undo`, S1 A): a person's own threads, and the administrator's acts on
   any thread and on IRQs; not built: a change journal beyond the daemon's
   stderr lines.
3. Workspaces and lifecycle, logs, debug wrappers, in the CLI. Built:
   workspaces, `status`, and `start`, `stop`, `restart`, `enable`,
   `disable`, the tuning of a unit, debug wrappers, logs and lingering.
4. The service `player` and `player web`:
   - `player service` with the views, for agents. Built.
   - A person's own thread (affinity, nice, policy), for agents. Built.
   - `player web`: the browser session, with the three thread changes as
     the forms of the Threads page. Built.
   - The other acts the CLI has, for agents and, through `player web`, for
     the controls in the pages: the unit verbs, a unit's tuning, debug
     wrappers and undo. Built. Not built: lingering and IRQ affinity (the
     admin acts).
5. The TUI: the views and the actions of the CLI. Built, with T1.
6. p-rover findings and p-usher state in the UI.

## Later

Multi-host overview, system units, `SCHED_DEADLINE`, cgroup cpusets,
traced `analyze` from the UI, commands over the WebSocket, the iceoryx2
services of a unit (from `plumber nodes --format json`, matched by pid,
without linking iceoryx2 into p-layer).
