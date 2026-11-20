# Trying place for real

Most of p-lace has only ever run in tests: no browser has opened a page, no TCP port has been bound, no PAM, `sudo` or systemd has
been involved. This file is the shortest way to change that: part 1 on this Mac (server, command line, browser, the host commands
without PAM); part 2 is what a Linux container step needs for `install`, `gate`, `claim` and the units.

**What was run before writing this.** On the machine the crate is built on (a sandbox that cannot bind TCP) I ran, exactly as
written below, steps 1 to 4 and the command-line part of step 6 over the Unix socket with `listen = ""`: the config file, `place serve`,
`import --check`, `import`, `list`, `reserve`, `who`, `busy` (exit 3), `show`, `token create --read`, `token list`, SIGTERM and the
socket being removed. **Not run, because they need TCP or a browser:** the `listen` address, the proxy script's forwarding, every
page, the event stream, and the host `sync`/`claim` over http. Each such step says so.

## 1. On this Mac

### 1.1 Build

```sh
cd /Users/jancre/dev/ws/procession          # the workspace (or the worktree of agent/p-lace)
cargo build -p p-lace                        # binary: target/debug/place
```

### 1.2 A directory, the settings, a small import file

The settings file is checked like every settings file of the workspace: a regular file, owned by you, no group or other write bit.
All paths are absolute. `admin_groups` makes people in those groups administrators; `staff` is the group of your own Mac account
(`id -Gn` lists yours), so the command line is an administrator; `site-admins` and `users` are for the two "people" in the browser.

```sh
export PLACE_TRY=$HOME/place-try
mkdir -p $PLACE_TRY && chmod 700 $PLACE_TRY
cat > $PLACE_TRY/p-lace.toml <<EOF
[server]
listen = "127.0.0.1:8470"
socket = "$PLACE_TRY/place.sock"
database = "$PLACE_TRY/state/place.db"
admin_groups = ["site-admins", "staff"]
EOF
chmod 644 $PLACE_TRY/p-lace.toml
cat > $PLACE_TRY/try.json <<'EOF'
{
  "schema_version": 1,
  "source": "tryout",
  "resources": [
    {"id": "ws01", "kind": "workstation", "name": "Workstation 01", "labels": {"room": "r101"},
     "attributes": {"cpu": "16 cores", "memory_gib": 128},
     "links": [{"title": "Dashboard", "url": "https://grafana.example.org/d/node?var-host={{ id }}"}],
     "reserve_groups": ["users", "staff"], "capabilities": {"notice": {"mode": "warn"}}},
    {"id": "rt03", "kind": "realtime-host",
     "reserve_groups": ["users", "staff"], "capabilities": {"notice": {"mode": "enforce"}}},
    {"id": "drill1", "kind": "tool", "reserve_groups": ["users", "staff"], "capacity": 2}
  ]
}
EOF
# a short way to call it (a function, so it also works in zsh)
place() { /Users/jancre/dev/ws/procession/target/debug/place --config "$PLACE_TRY/p-lace.toml" "$@"; }
```

(The state directory `$PLACE_TRY/state` is made by the server, mode 0700, the database 0600.)

### 1.3 Start the server (terminal 1)

```sh
place serve
```

It stays in the foreground and logs to stderr. It listens on the Unix socket `$PLACE_TRY/place.sock` and on `127.0.0.1:8470`.
Ctrl-C (or SIGTERM) stops it and removes the socket. *Not run here: the TCP listener.* If port 8470 is taken, change `listen`.

### 1.4 The command line (terminal 2; run `place() {...}` there too)

The command line talks to the server through the socket; the person is your Mac account (its groups come from the system).

```sh
place me                                  # you, your groups, "administrator"
place import $PLACE_TRY/try.json --check  # what it would do; applies nothing
place import $PLACE_TRY/try.json
place list
place reserve ws01 --purpose "trying it" --for 2h
place who ws01 ; place busy ws01 ; echo "exit $?"      # 3 = reserved
place show ws01 --history 10
place share ws01 bob                      # refused: place has not seen "bob" yet (unknown-person), see 2.4
place extend ws01 --open-ended
place note ws01 "new GPU driver"
place release ws01
place --format json list                  # the same, as JSON with schema_version
place token create --read                 # a secret, shown once
place token list
```

Things worth trying because they are refusals: reserving `ws01` twice (`held`), `place release ws01 --holder someone` (`unknown-reservation`),
`place resource add x --kind k` (works: you are an administrator), `place import` of a file that names an id of another source (refused whole).

### 1.5 The pages in a browser

**There is no safe way to open `http://127.0.0.1:8470/` directly, and none is built in.** place has no login: it learns who is calling
from headers an authenticating proxy adds, and trusts them only when the TCP peer is a trusted proxy (`127.0.0.1` by default). A browser
sends no such headers, so a direct visit is "the proxy sent no identity" (401), which is the product doing its job. I did not add a
switch that trusts any header or any user for a try-out: such a switch is exactly what must not exist.

So the try-out puts a **stand-in proxy** in front: `contrib/tryout-proxy.py`, 70 lines of Python 3 (no packages). It removes the
identity headers a client sent (as a real proxy must), adds the person you give it, and forwards. It has **no authentication**: anyone
who can reach its port on this machine is the person it names, so it listens on `127.0.0.1` only and you run it for as long as you try
things. It also removes `Authorization`, so API tokens are used against port 8470 directly (below).

Two "people", two terminals (3 and 4), then two browser windows (a private window for the second keeps cookies apart, though place
sets none):

```sh
cd /Users/jancre/dev/ws/procession/crates/p-lace
python3 contrib/tryout-proxy.py --user alice --groups users     --name "Alice A" --port 8481
python3 contrib/tryout-proxy.py --user boss  --groups site-admins --name "The Boss" --port 8482
```

Open `http://127.0.0.1:8481/` (Alice) and `http://127.0.0.1:8482/` (the administrator).

What to try, and what to look at (the points marked **?** have never run in a real browser):

1. The list: three cards, filters (`kind`, `label`, `state`), "mine" first. Times are shown in your time zone **?** (a script converts them).
2. Alice reserves `ws01` with a purpose and an end (the date-time field **?**). The card changes.
3. **Live:** keep the administrator's window open on the list; reserve as Alice: the administrator's page should refresh by itself
   within about a second **?** (htmx's SSE extension reading `/api/v1/events` through the proxy, which relays it unbuffered **?**). If
   it does not, open the browser's developer tools, Network tab: is `events` open and receiving? Console: any error?
4. On Alice's resource page: extend, "No end", share with `boss`, hand over to `boss`, stop sharing, release (a confirmation dialog **?**).
   Each action should refresh the page; a refusal (try handing over to someone place never saw) should show a red line `code: message`.
5. As the administrator on a resource Alice holds: "Release (administrator)" with a confirmation that names Alice.
6. Administration: make a person token (the secret appears once, in a box **?**), a read token, a host token for `ws01`, revoke one; a
   new virtual resource.
7. Hostile text: set a note or purpose to `<script>alert(1)</script>` and `" onmouseover="alert(1)`: it must show as text and nothing runs.
8. Developer tools, Console: there must be **no Content-Security-Policy violation** and no script error on any page. That is the check
   that matters most: htmx 2.0.4 and its extension were written for pages that allow more than ours does.

Please report (a screenshot is enough) any page that looks wrong; the layout has never been seen by anyone.

**Checklist of what has never run in a real browser** (tick each; where it fails, note what the Console and the Network tab say):

- [ ] No Content-Security-Policy violation and no script error in the Console on `/`, `/resources/ws01` and `/admin` (the page policy has no inline script, no eval, no external origin; htmx 2.0.4 is configured for that).
- [ ] `htmx.min.js`, `sse.js` and `app.js` load (Network tab, status 200, in that order) and `window.htmx` exists (Console: `htmx.version` prints `2.0.4`).
- [ ] The extension `place-json` is active: a change (Reserve) sends `Content-Type: application/json` and a JSON body (Network, request headers and payload); the typed members are right (`until` as an ISO time, `share` as a list).
- [ ] A form's success refreshes the page's `#content` without a full page load (Network: a `GET /resources/ws01` by htmx, response HTML; the page changes in place).
- [ ] A refusal (reserve a held resource, hand over to an unknown person) shows a red `code: message` line and leaves the page as it was.
- [ ] A `DELETE` (Release) reaches the server with its JSON body and `Content-Type` (htmx sends DELETE parameters in the URL unless told otherwise; the page's `htmx-config` says `methodsThatUseUrlParams: ["get"]`).
- [ ] `hx-confirm` dialogs appear for Release, Retire and Revoke, and cancelling sends nothing.
- [ ] `hx-ext` inherited from `<body>` (`place-json`) and `hx-ext="sse"` on `<main>` both apply (the SSE connection shows as an open `events` request, type `eventsource`).
- [ ] **Live:** a change made in the other window refreshes this window within about a second, through the stand-in proxy (which relays the stream unbuffered); and while a field in a form is being typed in, the refresh waits.
- [ ] After the server is stopped and started again, the page reconnects to the event stream by itself (htmx-ext-sse reconnects) and live updates resume.
- [ ] A token's secret appears once in its box after "New token" and is not stored in the page after a reload.
- [ ] Times show in this browser's time zone (hover shows the UTC time), also after a refresh swapped new content in (`htmx:afterSettle`).
- [ ] The date-time fields (`End`, `End (optional)`) produce the right instant (reserve until 18:00 local: the card shows 18:00 local).
- [ ] `<script>alert(1)</script>` and `" onmouseover="alert(1)` in a purpose or note are shown as text, and nothing runs, also after a live refresh.
- [ ] The layout: cards, tables and forms are readable at a narrow width and in the dark colour scheme (nobody has looked).

API with a token, directly (not through the proxy):

```sh
TOKEN=place_...                                  # from `place token create --read`
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:8470/api/v1/resources | python3 -m json.tool | head -30
curl -s -H "Authorization: Bearer $TOKEN" -X POST -H 'Content-Type: application/json' -d '{}' http://127.0.0.1:8470/api/v1/resources/ws01/reservations   # 403: a read token only reads
```

(The proxy rule has a consequence worth seeing once: a request from `127.0.0.1` itself, such as one from `curl`, is from a trusted peer, so
`curl -H 'Remote-User: root' -H 'Remote-Groups: site-admins' http://127.0.0.1:8470/api/v1/me` **is** root, with no authentication. That is the
loopback try-out's nature: whoever can reach `127.0.0.1:8470` is a proxy. A request from another address with such headers is refused (400).
Do not widen `trusted_proxies` beyond what you mean.)

### 1.6 The host commands without PAM (still on the Mac)

The host side is for a machine that has `/run/place`, PAM and `sudo`. On the Mac you can still run what does not need them, against
the server above. `http://127.0.0.1:8470` is allowed because it is a strict loopback literal (`127.x.y.z` or `::1`); `http://localhost` is refused (a name needs `https`), and any other server needs `https` with a DNS name and `tls_root` (a PEM with the site's one root; there are no public roots).

```sh
place token create --host ws01            # note the secret
mkdir -p $PLACE_TRY/run
echo place_...secret... > $PLACE_TRY/host-token && chmod 600 $PLACE_TRY/host-token
cat >> $PLACE_TRY/p-lace.toml <<EOF

[host]
server = "http://127.0.0.1:8470"
token_file = "$PLACE_TRY/host-token"
resource = "ws01"
EOF
place host sync --once --state-dir $PLACE_TRY/run       # writes $PLACE_TRY/run/reservation.json
cat $PLACE_TRY/run/reservation.json
place host busy --state-dir $PLACE_TRY/run ; echo "exit $?"
PAM_USER=nobody place host notice --state-dir $PLACE_TRY/run          # prints who holds it, if someone does
PAM_USER=nobody place host gate --state-dir $PLACE_TRY/run ; echo "exit $?"    # 0, ws01 is in warn mode
SUDO_UID=$(id -u) SUDO_USER=$(id -un) place host claim --state-dir $PLACE_TRY/run --purpose "from the host"
place host install --root $PLACE_TRY/root               # only writes files under that directory: look at them
```

Note: with a `[host]` table with a `server`, `place reserve`/`release` try `sudo -n /usr/bin/place host claim`, which does not exist on a Mac;
use `--socket "$PLACE_TRY/place.sock"` (or remove the table) for the ordinary commands. *None of this host part has run over http yet.*
Change `ws01`'s notice mode to `enforce` in `try.json` and import again, claim as another person from the proxy, and see `gate` exit 1.

### 1.7 Clean up

Ctrl-C the server and the proxies, then `rm -rf $PLACE_TRY`.

## 2. A Linux container step (what it needs)

Goal: exercise `place host install`, the PAM `notice` and `gate` lines, `claim` through `sudo`, and the units, which a Mac cannot.

**Image:** Debian 12 or Ubuntu 24.04 with
`libpam-modules` (has `pam_exec.so`), `pamtester` (runs a PAM service's phases without a login: `pamtester place-test bob acct_mgmt` is the
gate, `pamtester place-test bob open_session` is the notice), `sudo`, `openssh-server` (only if you want a real `ssh bob@localhost`;
not needed with `pamtester`), `systemd` (for `systemd-analyze verify` of the two units and `systemd-tmpfiles --create`; a running systemd
as PID 1 needs a privileged container, not needed to *verify* units), `python3`, `curl`, `ca-certificates`, and **`nodejs`**: two tests (`tests/app_js.rs`, and the `node --check` test in `tests/ui.rs`) run the page script under node and are skipped without it (a failure when `PLACE_TESTS_STRICT` is set).

**The binary:** `cargo build --release -p p-lace` for Linux (in the container, or cross) installed as `/usr/bin/place`, because the PAM lines,
the sudo rule and the unit name that path. Nothing but cargo is needed at build time (`rusqlite` bundles SQLite; a C compiler is).

**Accounts (made in the Dockerfile or an entrypoint):** `alice` (in `rt-users`), `bob` (in `rt-users`), `admin1` (in `rt-admins`), a group
`rt-users`, a group `rt-admins`, `root`. Passwords are not needed with `pamtester` (it asks PAM for the account and session phases only).

**Files:**
- `/etc/p-lace.toml` (root, 0644): a `[server]` (`listen = "127.0.0.1:8470"`, `admin_groups = ["rt-admins"]`) and `[host]`
  (`server = "http://127.0.0.1:8470"`, `token_file = "/etc/p-lace/host-token"` (and for https also `tls_root = "/etc/p-lace/root.pem"`), `resource = "rt03"`, `pam_services = ["place-test"]`).
- `/etc/p-lace/host-token` (root, 0600): from `place token create --host rt03` (run the server first, as a `p-lace` or `root` account).
- `/etc/pam.d/place-test`: a copy of a minimal stack, e.g. `account required pam_permit.so` / `session required pam_permit.so`;
  `place host install` adds the two marked lines. (To test the real `sshd` instead, list `sshd` in `pam_services`.)
- `/etc/sudoers.d/p-lace` from `contrib/p-lace-sudoers.example` (group `rt-users`).
- An import file with `rt03` (`"notice": {"mode": "enforce", "exempt_groups": ["rt-admins"]}`, `reserve_groups: ["rt-users"]`), and the
  people seen once by the server (`place me` as each, through a proxy script or `--direct`, so that hand-overs and shares have persons).

**What it exercises, and the order:** `place serve` (background) → import → token → `place host install` → `systemd-analyze verify
/etc/systemd/system/p-lace-host.service` → `place host sync --once` → as `alice`: `place reserve --for 1h` (goes through `sudo -n ... host
claim`, which names no user) → `place host busy` (exit 3) → `pamtester place-test bob acct_mgmt` (denied: bob is not exempt, the host is held
and `enforce`), the same for `alice` (allowed), `admin1` (exempt group), `root` → `pamtester place-test bob open_session` (the notice text) →
`place release` → `place host uninstall` and a byte comparison with the original PAM file. Also: stop the server and wait past `stale_after`
(set `stale_after = "30s"`) to see `gate` fall back to allowing and `busy` say unknown.

**What is faked or left out:**
- the authenticating proxy (a script like `tryout-proxy.py`, or `--direct`/the socket as root for administrators);
- **TLS** (optional second step): the basic step reaches the server over `http://127.0.0.1`, which the rules allow for a loopback literal. To try the
  real TLS path put a TLS-ending proxy (`caddy`, `nginx`) with a certificate for a DNS name in front of the server in a second container, give the host
  that name (`host.server = "https://place.example.test"`, in `/etc/hosts` or the container network) and the proxy's root in `host.tls_root`
  (a PEM file; TLS 1.3 only, exactly that one root); a server certificate that does not chain to it, or a TLS 1.2-only proxy, must make `sync` fail
  with "the TLS handshake failed";
- the desktop notification (no desktop; `--desktop` falls back to printing), GDM, a real login from another machine;
- time (use short `stale_after` rather than a fake clock).

**Not needed:** Docker is only a convenience; a VM or a spare Linux host does the same.
