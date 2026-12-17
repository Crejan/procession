# p-layer

A player for realtime hosts. Binary `player`. The contract, including what
is not built yet, is [`SPEC.md`](SPEC.md); this page says what the code does
today.

## What is built

The read-only daemon of phase 1, and changes to a person's own thread
(affinity, nice, policy) through the change socket and the service:

- `player serve`: a daemon on a Unix socket (`socket`, default
  `/run/p-layer/p-layer.sock`, mode 0666). It reads who connects from the
  kernel (`SO_PEERCRED`). Everyone may view everything; the identity decides
  the change routes (see the CLI's `tune`, `changes` and `undo` below). The socket's directory must
  be a real directory (not a symlink), owned by the user the daemon runs as
  and not writable by group or others (sticky or not). Every directory above
  it up to `/` must be owned by root or that user and not be writable by
  group or others, unless it is sticky, as `/tmp` is; a symlink on the way
  must have one of these two owners, and the directories it leads through
  are checked alike. Otherwise `player serve` refuses to start and names the
  path and the check. Only owner and mode bits are looked at: an access
  control list that the mode does not show (macOS, NFSv4) is not seen. A
  missing directory is made 0755, so use a directory of its own, such as
  `/run/p-layer`, not `/tmp` itself.
  At most 256 connections at once, and of one uid (root's too) at most 8 that
  passed a descriptor with their first message (the CLI and the TUI) and at
  most 8 that did not (pages and sessions, which a forwarded `player web`
  holds),
  a WebSocket session counted until it ends; a connection over a cap is
  dropped unanswered. The 8s are not measured yet.
- The change socket, only with both `change_socket_account` and
  `change_socket_group` set: `change.sock` in the socket's directory
  (`/run/p-layer/change.sock`). The account and the group are looked up by
  name once at start; an unknown name, a failed lookup, uid 0 or gid 0, or
  only one of the two keys refuses the start. The socket is bound, made
  0600, given to the group, made 0660 and looked at again; any difference
  refuses the start. It admits exactly the configured account's uid (not
  root, not the group's members): any other peer is dropped unanswered,
  with a throttled line on stderr. At most 8 connections at once, a
  request head of at most 64 KiB, and one request per connection. It
  serves `POST /act` (see [Changing a thread](#changing-a-thread)), and
  `POST /unit` and `POST /undo` for the unit acts and the undo of an
  approved call (see [Units and undo through the service](#units-and-undo-through-the-service));
  every other path is answered 404 with the check `not_built`. The engine of the
  acts exists only when the change socket is configured.
- `player check [--config PATH]`: reads and checks the settings as `serve`
  does, the change socket's account and group, the directories above the
  socket's directory, and that directory if it is there, with `serve`'s
  checks; binds and makes nothing. It exits 0, or 3 with `serve`'s message. It says
  what it did not check: what only binding shows.
- `player keys`: one line per settings file this build reads
  (`/etc/p-layer.toml`, and `/etc/player.json` with the feature `service`):
  the path, then the keys it accepts, taken from the code that reads it,
  separated by single spaces, a nested key as `table.key`. Reads no file,
  asks no daemon, exits 0. `ci/package/package.sh` puts the lines into
  `BUILD-INFO`.
- The views on the command line, from the running daemon over its socket,
  as the calling user; each takes `-c/--config PATH` (the socket is the
  file's `socket`, as for `serve`) and `--format text|json` (`text`
  default: tables with a header line; `json`: the route's record as it
  came):
  - `player host`: the record of `/api/host`.
  - `player threads [--kind K] [--cpu N] [--policy P] [--unit U] [--text T]`:
    the record of `/api/threads` with the filter; the route checks it
    (`--unit` is refused there: not built).
  - `player irqs`: the record of `/api/irqs`.
  - `player kernel`: the record of `/api/kernel`.
- Changes on the command line, to your own threads, through the same socket
  (`-c/--config`, `--format` as above). The daemon takes the person from the
  kernel (`SO_PEERCRED`), applies `user_group` and the same table as for an
  agent's act, and writes the same journal line to stderr. A change is
  accepted only on a connection whose first message passed a file
  descriptor, which the CLI does and a forwarded port cannot (SPEC, Identity
  from the socket):
  - `player tune --tid T [--cpus LIST] [--policy other|fifo|rr] [--priority N]
    [--nice N]`: reads the thread, takes its live values as `from`, and
    applies affinity, policy, nice in that order; the first refusal stops it
    and what was done before is printed. A value the thread already has is
    left alone. Prints a line per change with its id. For an administrator
    (root, or a member of `admin_group`) it takes any thread, a kernel
    thread and an IRQ thread included, bound by no limit of the target and
    not by `user_group`; for anyone else, only their own threads, as before.
  - `player irq N --cpus LIST`: an administrator's act (root, or a member of
    `admin_group`): the CPUs IRQ N may be served on, written to
    `/proc/irq/N/smp_affinity_list` while the live value is the one read for
    the call. Prints the change with its id, the CPUs the kernel serves it on
    (`effective_affinity_list`) where it tells, and that an undo does not
    restore the kernel's pick inside the mask. Not kept over a reboot. A
    caller who is no administrator is refused `not_admin`; an IRQ that does
    not exist `irq_gone`; the kernel's refusal (a managed IRQ, or a daemon
    without the capability) `kernel_refused`. The priority of an IRQ thread
    is `player tune --tid <its tid> --policy fifo --priority N`.
  - `player changes`: your recent changes in the daemon's record (64 per uid,
    lost on restart; agents' acts for you are in it), oldest first.
  - `player undo [ID]`: puts the old value of one change back (by default the
    last; ID is its id or the first eight or more characters), by the same
    rules as any change, so it is refused where they refuse the old value
    (with stock limits, the undo of a nice raise; an administrator's act is
    undone by the administrator's rules, and by an administrator still). An
    undone change leaves the record; an undo of a change with a later one of
    the same knob on the same thread or IRQ is refused `not_latest_change`.

- Workspaces and the lifecycle of their units, on the command line, through
  the same socket (`-c/--config`, `--format` as above). A workspace is a
  directory of `.service` files that you register with `player ws add`
  (`<dir>/<hostname>/` of it where that directory exists, else `<dir>/`); it is
  named by the last component of its path, and two registered directories do
  not share a name. The daemon takes the person from the kernel
  (`SO_PEERCRED`) and runs a short-lived child of its own program
  (`player unit-helper`) that has dropped to that account's uid and groups
  before it runs a line of the helper; the child talks to the user's systemd
  manager on its bus (`/run/user/<uid>/bus`, zbus), never the daemon. Only the
  caller's own workspaces are served. The acts need `user_group` (or an
  administrator) and S1 A as a change on a thread does; the views need
  neither:
  - `player ws add DIR`, `player ws remove NAME-OR-DIR`: write
    `~/.config/p-layer/workspaces.toml` (`workspaces = ["/dir", ...]`, replaced
    atomically; the file is rewritten whole, so a comment in it is not kept)
    as you, without the daemon. `player ws list`: `GET /api/workspaces`, each
    workspace with its units and whether lingering is on.
  - `player status [UNIT] [--ws NAME]`: `GET /api/units/<ws>`: per unit its
    `link` (`enabled`, `disabled`, also where it is not linked, or `conflict`:
    another file of that name is in use), the manager's active and sub state,
    main PID, restarts and since when it is active. A unit that is running
    though its link was taken away still shows its state.
  - `player start|restart|enable UNIT [--ws NAME]`: link the workspace's file
    into the manager first (`LinkUnitFiles`, then a reload) where it is not,
    then act; `start` and `restart` wait for the manager's word on the job
    (30 s at most) and a job that ends other than `done` is refused
    `job_failed`. `player enable UNIT --replace` replaces a link to another
    file of that name, never a file of yours (`unit_conflict_file`).
    `player stop|disable UNIT`: act on a unit the manager has; `disable`
    takes the link away with the enable links, as systemd does. A unit in more
    than one workspace needs `--ws`. The routes are
    `POST /api/units/<ws>/<unit>/{start,stop,restart,enable,disable,force-enable}`.
    One line per act goes to stderr:
    `player: unit login=<l> uid=<u> ws=<w> unit=<n> verb=<v> result=<r>`.
  - `player tune UNIT [--ws NAME] [--cpus L] [--policy P] [--priority N]
    [--nice N]`: `POST /api/units/<ws>/<unit>/tuning`. The helper, as you,
    writes `CPUAffinity=`, `CPUSchedulingPolicy=`, `CPUSchedulingPriority=` and
    `Nice=` into the workspace's file (the rest of it and its comments are
    kept; a key it does not have is added at the end of `[Service]`), after
    the threads of the running unit (its cgroup's, below your own manager)
    that still carry the file's previous value of a knob have been given the
    new one, each as one act of the thread tuning with the rules of a thread
    of your own, and the ids `undo` takes. A refusal of a thread leaves the
    file as it was. A key the file does not set counts as systemd's default
    (all online CPUs, `other`, priority 0, nice 0). A unit that does not run
    has the file only, bound by what your manager accepts at its start; values
    set by a drop-in are not seen. `status` shows the file's keys.
  - `player debug UNIT PRESET`, `player debug UNIT --clear`:
    `POST` and `DELETE /api/units/<ws>/<unit>/debug`. The presets are
    `strace`, `ltrace`, `valgrind`, `perf-record` and `heaptrack`, and the
    `[[debug_wrapper]]` entries of the configuration. `gdbserver` is not a
    preset: its port is open to every account of the host, so whoever connects
    first controls the debugged program. A site whose hosts have one trusted
    account each adds it:
    `[[debug_wrapper]]`, `id = "gdbserver"`, `command = "/usr/bin/gdbserver --once 127.0.0.1:2345"`.
    A unit that carries the old preset's drop-in is still listed and is cleared
    as before; setting `gdbserver` is refused with that reason until the site
    has added it. The wrapper is the drop-in
    `~/.config/systemd/user/<unit>.d/50-p-layer-debug.conf` (it resets
    `ExecStart=` and puts the wrapper in front of the unit's one command; a
    unit with several `ExecStart=`, or with a prefix other than `-` and `:`,
    is refused); the unit file is not touched. It takes effect at the next
    start, and its output file is `$XDG_RUNTIME_DIR/p-layer/<unit>.<id>`.
    A drop-in that `player` did not write is never replaced or removed. The
    answer says where the wrapper's program is missing.
  - `player logs UNIT [-f]`: `GET /api/units/<ws>/<unit>/logs?cursor=`, the
    journal of the unit (`journalctl --user`, run as you), the last 200
    entries, then, with `-f` or `cursor=`, up to 200 after the cursor of the
    last page; `-f` asks again every second. A view: it needs neither
    `user_group` nor S1 A.
  - `player linger LOGIN [--off]`: `POST /api/users/<login>/linger`
    `{"enable": true}`, an administrator's act (root, or `admin_group`), made
    by the daemon itself through logind (`SetUserLinger`) on the system bus,
    for any account. `ws list` and `status` show whether it is on. One line
    per act goes to stderr:
    `player: linger login=<l> uid=<u> target=<t> target_uid=<n> enable=<0|1> result=<r>`.
  - At most two helpers of one uid run at once (`busy`), and a helper that
    takes more than 45 s is killed with its group. The CLI, the TUI and the
    service wait 50 s for the answer to an act of a unit or a unit's tuning
    (a view, 10 s), so that `job_pending` after 30 s reaches the caller. Not
    measured yet.

  Exit 0, 3 when the daemon cannot be reached (the message names the
  socket) or fails, 4 when it refuses the request (the message is its
  `check` and `message`) or on a usage error. A string of a record is
  printed as the daemon wrote it when it passes p-ermit's rule (no control
  character, no bidirectional mark), else escaped by that rule
  (`p_ermit::text::escape`); `--format json` prints nothing and exits 3
  when the record fails the rule.
- `GET /api/host`, `/api/threads`, `/api/irqs`, `/api/kernel`: JSON records
  with `schema_version`, read through p-roc.
- `GET /`, `/threads`, `/irqs`, `/kernel`: the pages Host, Threads, IRQs
  and Kernel, each the record of its JSON route written as HTML by the
  server, in a light and a dark scheme. See [Pages](#pages).
- `GET /assets/...`: the stylesheet and htmx, embedded into the binary.
- `GET /ws`: the WebSocket of the SPEC, with the topics `host`, `threads`,
  `threads?<filter>`, `irqs` and `kernel`: in JSON envelopes, with
  `subscribe`, `unsubscribe` and `ping` in, `snapshot`, `error` and `pong`
  out; and for a page that names its topics in the URL as bare HTML parts.
  See [WebSocket](#websocket).
- A request is refused unless it carries exactly one `Host` header and that
  header names `localhost`, `127.0.0.1` or `[::1]`, with or without a port,
  on every route and both listeners. A page whose own name was rebound to
  this machine is thereby served nothing.
- A request that carries an `Origin` is refused unless the origin names the
  host of its `Host` header. A request without `Origin` passes: it is not
  from a browser page, or it is a plain `GET`.
- A request that carries a `Sec-Fetch-Site` is refused unless that is
  exactly one `same-origin` or `none`, on every route and both listeners
  (the ADR
  [a-request-from-another-site-is-refused](adr/a-request-from-another-site-is-refused.md)).
  A link on another site to a page is therefore refused: type the address
  or bookmark it. No CORS header is sent, and a preflight is answered 405
  like every method but `GET`.
- The optional TCP listener (`listen`, loopback addresses only). It serves
  the same read-only routes, at most 256 connections at once; it has no
  peer uid, so no cap per uid.
- `/etc/p-layer.toml` with the keys of the SPEC, every key optional, read
  under the rules of p-ermit (owner, mode, unknown and repeated keys
  refused).
- With the cargo feature `service` (off by default; it pulls p-act and
  `ring`): `player service serve`, the service `player` of the approval
  system on p-act's shared service layer, approvals from the site's broker
  only. It refuses to run as root, reads `/etc/player.json`
  (`contrib/player.json`: the shared layer's broker form, `url` and
  `host_cert` of the service's entry, and p-layer's `daemon_socket` and
  `host_key`; `host` has no default), serves MCP over
  HTTP or HTTPS on `listen`, and offers four read-only tools:
  `player_host`, `player_irqs` and `player_kernel` rated exposure open,
  `player_threads` rated exposure internal (command lines), all with damage
  and disruption none. An approved call is a `GET` of the daemon's route
  over its socket; the record goes back through the shared answer rule.
  It also offers the three change tools `player_set_affinity`,
  `player_set_nice` and `player_set_policy`
  (see [Changing a thread](#changing-a-thread)), and ten tools for the other
  acts of a person's own: `player_start`, `player_stop`, `player_restart`,
  `player_enable`, `player_enable_replace`, `player_disable` (parameters `ws`,
  `unit`), `player_tune_unit` (`ws`, `unit`, `affinity`, `policy`,
  `priority`, `nice`, an empty string for a value not set),
  `player_debug` (`ws`, `unit`, `preset`), `player_debug_clear` and
  `player_undo` (an optional `id`, else your last change). See
  [Units and undo through the service](#units-and-undo-through-the-service).
  Through the service the threads view holds only the threads whose uid's
  account name is the call's person, byte for byte (a uid without a name is
  nobody's); its `unreadable` list is emptied and `person` names whose view
  it is. The other views are host-wide, as on the socket. A call
  that never reached the daemon (no daemon there) ends `unavailable`; one
  written to the daemon that got no complete answer ends `failed`. The
  service stays up either way.
  `player service check` (run as the service's account: it reads the TLS
  key under the secret rule) reads what `serve` would and binds nothing, and
  refuses a missing used-identifier directory (`serve` runs as its account
  and cannot make it under a root-owned parent); `player service status`
  exits 0 when the daemon answers `/api/host`, the broker settings load and
  something accepts on `listen`, else 3 with the first reason, and says in a
  second line whether the service is in the broker's list of services;
  `player service setup [--if-due]` makes or renews the service's key and
  its certificate as `player@<host>` from the host key.

## The browser session

`player web` (cargo feature `web`, which `service-tests` includes; the
release build does not carry it yet) is a browser session for a person's own
threads. It reads the bundle that `pledge agents start` writes from standard
input, serves the daemon's pages on a socket of your own (mode 0600,
`/run/user/<uid>/player-web.sock` unless `--socket` names one) and prints the
address to open, with the session's secret in its fragment:

```sh
HOST=host.example   # the machine that runs the daemon
HOST_UID=1000       # your user id there (ssh $HOST id -u)
PORT=8080           # the port to open on this machine
pledge agents start --service player@$HOST \
  | ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:$PORT:/run/user/$HOST_UID/player-web.sock $HOST player web
```

The forward names `127.0.0.1` and the command prints
`http://127.0.0.1:<port>/#<secret>`. A forward to `localhost` binds
`127.0.0.1` and `::1`, and ssh goes on where only one of them could be
bound, so an account of this machine that holds the other could serve the
page and read the secret from the address. With one named address, a port
that another account holds stops ssh before `player web` runs, and no secret
is printed. Open the address as printed, not under `localhost`.

The page keeps the secret in the tab's session storage and takes it out of
the address. The pages are those of the daemon with controls: a `Tune`
control on each thread (a form for the affinity, the nice value and the
policy), on the Units page the verbs of a unit (start, stop, restart, enable,
disable, and enable replacing a conflicting link), a debug wrapper to set or
clear and a `Tune` form for the unit's file, and on the Changes page an
`Undo` on each change. Each is posted to `POST /web/act` with the secret in
`X-Player-Session`. Without it nothing is signed. With it the session
composes the call of the tool of that act, signs it with the delegation,
waits for the approval as an agent's call does (what a change cannot undo,
such as a stop, a restart, a wrapper or a change into realtime, is put to
you; a nice raise may not be), and shows the outcome. The daemon's own
sockets are not the session's: a change posted there through a forwarded port
is refused as before.

Not built: lingering and an IRQ's affinity (administrator's acts: the service
and the pages have them not before stage 3, and then only when the delegation
names the admin group), the
live view (the pages are as of the moment they were asked for), the Logs page.
No browser has run the page's script: `session.js` was run against stubs of the
page's objects in `node`.

### Units and undo through the service

The tools above go to the daemon's change socket as `POST /unit` and
`POST /undo`, with the person's login and the call's identifier, and then
through the same functions as the CLI's routes of the view socket (one code
path, so the same checks): the login must resolve to one uid in `user_group`,
the helper runs as that person, a unit's tuning acts on the running threads
by the thread rules of that person. An administrator is no more than a person
here: an administrator's own act is not built for the service, so the undo of
one is refused `not_admin`. The daemon's journal line of a unit act carries
`call=<id>`. Ratings (the operator's decision D7): `player_debug_clear` is open,
recoverable, brief; `player_start`, `player_restart`, `player_enable` and
`player_enable_replace` are open, lasting, outage (they run a command the call
does not show); `player_debug` is secret, lasting, outage; `player_stop`,
`player_disable`, `player_tune_unit` and `player_undo` are open, recoverable,
outage. So all but the removal of a wrapper are always put to you, and none of
them can be approved automatically.

## The TUI

`player tui [-c/--config PATH]` shows the views live in your terminal and
makes the acts of the commands above on the selected row. It runs as you, on
the daemon's socket, with the requests the commands send (a change carries
the descriptor of the first message, so S1 A holds as for the CLI), and the
daemon decides as it does for them. It needs a terminal on standard input
and output (exit 4 without), and a daemon that answers at the start (exit 3
otherwise); a daemon that goes away later is a line on the screen, and the
screen goes on asking. No library: the terminal is `libc` termios and ANSI
sequences, the views are read over the HTTP routes once a second (the
topics `units/...` and `logs/...` of the WebSocket are not built).

Tabs `1` Host, `2` Threads, `3` IRQs, `4` Kernel, `5` Units, `6` Changes
(`Tab` cycles); arrows or `j`/`k`, Page Up and Down, Home and End move the
selection, `<` `>` (or Left and Right) scroll sideways, `/` on Threads sets
the text filter, `q` quits. On the selected row:

- a thread: `t` asks for CPUs, policy, priority, nice (an empty field is
  left as it is);
- an IRQ: `t` asks for the CPUs;
- a unit: `s` start, `x` stop, `r` restart, `e` enable, `E` enable
  replacing a conflicting link, `d` disable, `t` tune (the form of a
  thread), `b` debug wrapper (asks for the preset), `B` take it away, `l`
  its journal (`Esc` back);
- anywhere: `u` puts your last change back.

**The confirmation.** No key makes a change by itself. A form's `Enter`, or
the key of a unit's act or `u`, opens a screen that says what will be done
with the values read from the row beside the new ones, and as its last line
the request as it is sent (method, path, body). `Enter` sends it and `Esc`
leaves; for what a change cannot undo (a unit's `s`, `x`, `r`, `E` and the
debug wrapper `b`, `B`) `Enter` opens a second screen, which names the key
`y` that sends it. Any other key does nothing and the line above the hints
says so; nothing is sent until the act's own keys have been pressed. While a form, a confirmation or an answer is
on the screen the views are not read again, so the act does not change under
your eyes; the answer (or the daemon's refusal with the check that refused
it) stays until a key. The daemon does not take the live value you saw as a
condition: it reads the thread again when the request arrives, as for the
CLI. `a_change_is_sent_only_after_the_confirmation` holds the rule.

Not in the TUI: `ws add` and `ws remove` (they write your own file without
the daemon: use the command), `linger` (it belongs to an account, not a
row), `--ws` is not needed (the row names its workspace), and the live
topics of the WebSocket.

## What is not built

- Live updates in the browser. The server side is there
  (`/ws?format=html&topic=...`), the browser side waits for htmx's
  WebSocket extension, which is not vendored yet. Until then a page shows
  the reading of the moment it was asked for; reload it for a new one.
- The Logs page (the logs are on the command line), and p-usher's state and p-rover's findings on
  the Host page.
- The admin acts for agents and the pages (an IRQ's affinity, lingering,
  a kernel thread, an administrator's undo: not before stage 3, and then they
  need the delegation to name the admin group), the change journal (an act's line goes to stderr only), the
  topics `units/...`, `unit/...`, `logs/...` and `events`, the `unit` filter
  of threads, a live tail of logs over the WebSocket (the CLI asks again), a
  wrapper command of a person's own (only the presets and the configured
  ones), the removal of a unit's tuning key, and a unit's threads in cgroups
  below its own (only the unit's own cgroup is read).
- Every CLI command but `serve`, `check`, `keys`, `service`, the views,
  `tune`, `irq`, `changes`, `undo`, `ws`, `status`, `start`, `stop`,
  `restart`, `enable`, `disable`, `debug`, `logs`, `linger`, `web` and `tui`.
- A user manager that is reachable only on its own socket
  (`/run/user/<uid>/systemd/private`): systemd names itself there by a
  name zbus 6.3 refuses, so a host needs the user bus (Debian:
  `dbus-user-session`); without it the unit routes say `user_manager`.
- A cap of changes per person per minute, and the service's units.
- Acting as a user is built for the unit helper only (it writes the person's
  own unit files and drop-ins). The daemon needs `CAP_SETUID` and `CAP_SETGID`
  for it, unless it runs as the person; the admin acts need it to run as root
  (or with `CAP_SYS_NICE` and write access to `/proc/irq`), and so does
  lingering (logind refuses anyone else).
- p-usher's state and p-rover's findings in the host view (phase 5).
- No test opens a page in a browser.

## Run

```sh
player serve                      # /etc/p-layer.toml, or the defaults if it is missing
player serve --config ./p-layer.toml
player check --config ./p-layer.toml   # what serve would refuse, nothing bound
player threads --kind irq              # the threads view of the running daemon, as a table
player kernel --format json            # the record of /api/kernel
```

`player serve` exits 0 on SIGTERM or SIGINT and removes its sockets; it
exits 3 when the configuration is refused or a listener cannot be bound.
Every command exits 4 on a usage error.
Reading needs no privilege; what the running user cannot read is listed in
the `unreadable` member of a record.

As a service: `contrib/p-layer.service` runs `player serve` as root with
`/run/p-layer` made by systemd, and `contrib/p-layer.toml` is the settings
file with its defaults. The unit carries no sandboxing lines, so that it
starts in an unprivileged container; `contrib/p-layer-hardening.conf` is
the drop-in for a host where they work. None of the three has run under
systemd yet. The names, modes and the order of a first start are in
[`doc/mvp-install.md`](../../doc/mvp-install.md).

From another machine, forward a local port to the socket, then open the
pages in a browser on that machine, or ask for a record:

```sh
HOST=host.example   # the machine that runs the daemon
PORT=8080           # the port to open on this machine
ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:$PORT:/run/p-layer/p-layer.sock $HOST
# in a browser: http://127.0.0.1:8080/
curl http://127.0.0.1:8080/api/host
```

Anyone who can open the forwarded port on the client machine reads what the
logged-in user may read. The forward names `127.0.0.1`, as `player web`'s
does, so that a port another account holds stops ssh and does not leave a
second address for it to serve.

The daemon answers only under a loopback name. In a browser, open the
forward as `http://127.0.0.1:<port>` (`localhost` and `[::1]` are loopback
names the daemon accepts, but the forward binds `127.0.0.1` only), not under
another name of the client machine. curl on the socket needs a loopback
host in its URL: `curl --unix-socket /run/p-layer/p-layer.sock http://localhost/api/host`.

## Pages

| Page | Shows |
|---|---|
| `/` Host | the topology map, the load average and the run queue, the isolation sources |
| `/threads` Threads | every thread, or those a filter admits: the form sends `text`, `kind`, `policy`, `cpu` as the query string |
| `/units` Units | your workspaces and their units: link, state, main PID, restarts, active since, the tuning keys of the file and the debug wrapper; read as you, by the helper, when the page is asked for |
| `/irqs` IRQs | every IRQ with its affinity, IRQ thread and rate per CPU; the timer and inter-processor rows |
| `/kernel` Kernel | the command line with descriptions, the isolation sources, RT throttling, irqbalance |
| `/changes` Changes | your changes since the daemon started, newest first, with the id `undo` takes |

- A page is written from the record its JSON route returns, by the
  templates in `templates/` (askama). It reads nothing a second way.
- The topology map is an SVG the server draws: a frame per package and NUMA
  node, in it a frame per core, in it the core's CPUs side by side. A CPU
  shows its number, its role (`ISO` or `HK`) and its busy share as a bar
  and a percentage.
- A rate is the change since the previous reading of that view, whoever
  asked for it; the first reading has none and shows a dash.
- The scheme follows the browser (`prefers-color-scheme`). There is no
  switch.
- Text from the host (a thread name, a command line, an IRQ name, a kernel
  parameter) is escaped by the rule of p-ermit in the record and for HTML
  by the template. No template marks a value safe.
- A page and an asset carry a `Content-Security-Policy` that allows this
  origin only and no inline script or style, `X-Frame-Options: DENY` and
  `Referrer-Policy: same-origin`, beside the `X-Content-Type-Options:
  nosniff` of every answer. An asset's URL in a page carries the hash of the file
  (`?v=`); under that URL it may be cached for good.
- `assets/style.css` is ours. `assets/vendor/` holds what is not:
  `htmx.min.js`, with its version and SHA-256 in `assets/vendor/MANIFEST`,
  which a test compares with the embedded bytes. Only a `.css` or `.js`
  file is served.
- Without JavaScript the pages work as they are: links and one `GET` form.

Each page keeps its changing part in one element (`#host-live`,
`#threads-live`, `#irqs-live`, `#kernel-live`). That element is one
template; the WebSocket sends the same template with `hx-swap-oob="true"`.
Once htmx's WebSocket extension is in `assets/vendor/` as `ws.js`, with
its MANIFEST line, every page loads it and its `<main>` carries
`hx-ext="ws"` and a `ws-connect` with the page's topic, such as
`/ws?format=html&topic=host`. The threads page's topic holds its filter; a
filter whose topic is over the limit leaves the page unconnected. No
browser has run any of this.

## Configuration

```toml
socket = "/run/p-layer/p-layer.sock"
# listen = "127.0.0.1:3100"          # read-only TCP, off by default
sample_interval = "1s"
# change_socket_account = "player-svc"   # both or neither; without them no change socket
# change_socket_group = "player-change"
# user_group = "<group>"                 # who may have their own threads changed; unset: nobody
```

`user_group` names the group whose members may have their own threads
changed through p-layer. Absent or empty, nobody may; a value with a NUL,
whitespace or ':', or longer than 256 bytes, refuses the start. A group
that is not on the host does not stop the start; `player check` says so,
or that the key is not set, in one line. `admin_group` (default `wheel`)
names the group whose members, and root, are administrators; it is looked up
at every act and a group that is not on the host leaves root the only one.

Who may have changes made: the login of a call is resolved at every act,
from the account database, nothing cached (`src/person.rs`). It must be a
well-formed login with an account, the account's uid must name the same
login back, and the account must be in `user_group`, as its primary group
or listed as a member; else the call is refused (`person_unknown`,
`person_uid_shared`, `person_not_entitled`, or
`account_database_unavailable` when the database does not answer). There
is no other gate: no uid range, no rule for root or a service account.
A site that puts root into the group lets an approved call for the login
root retune any thread whose four uids are 0, within the target's limits.
Every act on the change socket resolves its login this way, outside the
engine's lock.

`change_socket_account` is the one account admitted on the change socket,
`change_socket_group` the group it is given to; see the change socket
above.

`sample_interval` is the time between two snapshots of a subscribed topic,
at least 100ms; a shorter one is refused when the file is read.
A reading younger than half of it is given again instead of taking a new
one, so many clients cost one sample per interval.

## HTTP

A page is HTML, an asset a stylesheet or a script, every other answer
JSON; each carries `X-Content-Type-Options: nosniff`, refusals and the
answers on the change socket included. An error is JSON on every route:
`{ "schema_version": 1, "error": { "check": "...", "message": "..." } }`
with the check that refused the request: `host` (403), `origin` (403),
`fetch_site` (403), `path` (404), `method` (405), `filter` (400),
`websocket` (400), `read` (500); on the upgrade of a page's WebSocket
`format`, `topic`, `filter` and `query` (a field that is neither `format`
nor `topic`), each 400; on the change socket `host` and `origin` (403), `not_built` (404), `method` (405), `length` (411), `too_large`
(413), `content_type` (415), and the replies of `POST /act` below.
The form of `/threads` sends its empty fields; the page takes an empty
field as absent, and refuses a `text` with a control character or a
bidirectional mark, since it shows the text again.

| Route | Record |
|---|---|
| `/api/host` | `cpus` (per online CPU: `package`, `core`, `siblings`, `node`, `role`, `isolated_by`, `busy_percent`), `loadavg`, `isolation` (every source), `unreadable`; `cpus` are the CPUs that `/sys/devices/system/cpu/online` names, which in a container can be only the guest's; `siblings` come from the kernel's topology and can name CPUs that are not listed; the view gives no CPU count of the host |
| `/api/threads` | `threads` (per thread: `pid`, `tid`, `start_time` (`stat` field 22, clock ticks since boot), `uid`, `comm`, `cmdline`, `kind`, `state`, `policy`, `priority`, `nice`, `last_cpu`, `allowed`, `cpu_percent`, `voluntary_per_s`, `involuntary_per_s`, `description`, `doc_url`), `unreadable` |
| `/api/irqs` | `cpus` (the CPU of each column), `irqs` (per IRQ: `name`, `chip`, `devices`, `affinity`, `effective`, `counts`, `total`, `per_s`, `thread` with `tid`, `policy`, `priority`, `description`, `doc_url`), `named` (`LOC`, `CAL`, `RES`, `TLB`), `unreadable` |
| `/api/kernel` | `parameters` (every token of the command line, with `description` and `doc_url` where known), `isolation`, `rt_throttling`, `irqbalance`, `unreadable` |

- A rate (`busy_percent`, `cpu_percent`, `..._per_s`, `per_s`) comes from
  two readings and is `null` in the first one.
- `role` is `isolated` for a CPU named by
  `/sys/devices/system/cpu/isolated` or by `isolcpus=`, else
  `housekeeping`.
- The thread filter is a query string: `kind` (`user`, `kernel`, `kworker`,
  `irq`, `softirq`, `ksoftirqd`, `rcu`, `migration`), `cpu` (a CPU in the
  allowed set), `policy` (`other`, `fifo`, `rr`, `batch`, `idle`,
  `deadline`), `text` (in the name or the command line, letter case
  ignored). An unknown or repeated key is refused.
- A string from the host (a thread name, a command line, an IRQ name) is
  escaped by the rule of p-ermit and clipped: names at 256 characters,
  command lines at 512.

## Changing a thread

The change path, end to end: an agent calls one of the service's change
tools; the person approves it; the service posts the act to the daemon's
change socket as the person's login; the daemon checks it against the
table of `src/authz.rs` and the live thread, writes, and answers.

The tools take six parameters by position, all required: `tgid` (the
pid), `tid`, `start_time` and `comm` as `player_threads` shows them,
`from` (the value that view shows) and `to` (the value asked for).

| Tool | `from` and `to` | Rating |
|---|---|---|
| `player_set_affinity` | CPU lists such as `0-3,6` | open/recoverable/brief |
| `player_set_nice` | -20 to 19 | open/recoverable/brief |
| `player_set_policy` | `other 0`, `fifo 1`-`fifo 99`, `rr 1`-`rr 99` | brief to `other`, or a lower priority of the same realtime policy; outage into realtime, to a higher realtime priority, or fifo and rr swapped |

A call rates by its own `from` and `to`; parameters that do not parse rate
as the worst case, open/recoverable/outage, and an outage always needs the
person's confirmed approval. A realtime policy kept at its priority rates
outage too. Rating by `from` is sound because the daemon writes only while
the live value is still `from`.

What a person sees: the approval dialog shows the tool, its six
parameters and the rating, as for any call. What the agent sees is the
outcome only:

- `done`, with one record `{"schema_version":1,"result":"done","call_id",
  "knob","from","to","effective"}`. `effective` is the value read back
  after the write; the kernel may have narrowed it (an affinity cut to the
  thread's cpuset, a clamped nice).
- `refused` with `not-allowed` or `invalid`: the daemon's table refused it
  before anything was written (not the person's thread, over a limit, a
  value out of range, the thread changed or gone, the live value no longer
  `from`). The exact check is in the service's log as
  `daemon:refused:<check>`.
- `unavailable`: nothing was started (the daemon could not be reached,
  refused the request before acting, or could not read what it needs).
- `failed`: the act may have happened; the daemon's journal line names the
  call.

On the host, the daemon writes one line per act to stderr (the journal
under systemd): `player: act call=<uuid> login=<l> uid=<u> tgid=<n> tid=<n>
start_time=<n> comm=<c> knob=<k> from=<v> to=<v> result=<r>` and
`effective=<v>` when a value was read back. An act that may have hit a
replaced or vanished thread adds a line `player: alarm: ...` before it.

`POST /act` on the change socket, `Host` a loopback name, no `Origin`,
`Content-Type: application/json` and a `Content-Length` of at most 4096
bytes (413 before the body is read); the body must arrive within 10
seconds. The body and the replies are in `src/act.rs`: 200 done, 422 a
refusal with its `check` and `class` (`refused/not-allowed`,
`refused/invalid` or `unavailable`), 400 `malformed` (one throttled line
on stderr), 500 `failed`. Each act runs on a blocking thread under one
lock, so two acts never interleave.

`POST /unit` and `POST /undo` take the same head checks and a body of at most
4096 bytes, `src/manage.rs` has its members: `login`, `call_id`, `op`
(`start`, `stop`, `restart`, `enable`, `disable`, `force-enable`, `tune`,
`debug`, `debug-clear`, `undo`), and the members that op names. They answer as
the view socket's routes of the CLI do (the helper's record, or an error body
with its `check`), and an undo as `POST /act` does. They need the helper of the
unit routes (`player serve` finds its own program); without it they are
answered 404 `not_built`.

## WebSocket

`/ws` without a query: one JSON object per text message.

```json
{ "v": 1, "type": "subscribe", "id": "a1", "data": { "topics": ["host", "threads?kind=irq"], "format": "json" } }
{ "v": 1, "type": "snapshot", "topic": "host", "data": { "schema_version": 1 } }
{ "v": 1, "type": "error", "id": "a1", "topic": "weather", "data": { "check": "topic", "message": "no such topic" } }
```

- `subscribe` and `unsubscribe` carry `data.topics`; `subscribe` also
  `data.format`. Neither is acknowledged. A topic that is refused gets one
  `error` with `topic`; the other topics of the message are subscribed.
- `ping` is answered with `pong` and the same `id`.
- `format` is `"json"`, the only one. Every sample interval, each
  subscribed topic gets a `snapshot` whose `data` is the record of the
  HTTP route. A view nobody subscribes to is not sampled.
- `error` carries `data.check`: `envelope`, `type`, `format`, `topic`,
  `filter`, `read`.
- At most 32 topics per connection and 64 KiB per message; an `id` of at
  most 128 characters and a topic of at most 256, neither with a control
  character or a bidirectional mark.

`/ws?format=html&topic=<topic>`, `topic` (percent-encoded) once per topic:
the connection of a page. Every sample interval each topic's changing part
(`#host-live`, `#threads-live`, `#irqs-live`, `#kernel-live`) is sent as a
text message of its own, as the page holds it, its outer element marked
`hx-swap-oob="true"`, in no envelope. A view that cannot be read sends that
element with the reason in it. Whatever the client sends is dropped unread;
a ping is answered and a close ends the connection. The topics and the
limits are those above, and a query that is refused refuses the upgrade.

## Tests

`cargo test -p p-layer` runs the daemon on a real Unix socket against a
p-roc fixture tree. Where no Unix socket can be bound, a test prints
`SKIPPED`; with `PLAYER_TESTS_STRICT` set that is a failure.
`cargo test -p p-layer --features service-tests` adds the service against a
scripted broker and the daemon on a real socket (needs `ssh-keygen`; the
feature is for tests only, never for a release).
