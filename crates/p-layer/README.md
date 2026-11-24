# p-layer

A player for realtime hosts. Binary `player`. The contract, including what
is not built yet, is [`SPEC.md`](SPEC.md); this page says what the code does
today.

## What is built

The read-only daemon of phase 1, without the HTML pages:

- `player serve`: a daemon on a Unix socket (`socket`, default
  `/run/p-layer/p-layer.sock`, mode 0666). It reads who connects from the
  kernel (`SO_PEERCRED`). Nothing uses the identity yet: everyone may view
  everything, and there is nothing else to do.
- `GET /api/host`, `/api/threads`, `/api/irqs`, `/api/kernel`: JSON records
  with `schema_version`, read through p-roc.
- `GET /ws`: the WebSocket of the SPEC, with `subscribe`, `unsubscribe` and
  `ping` in, `snapshot`, `error` and `pong` out, the topics `host`,
  `threads`, `threads?<filter>` and `irqs`, and `format: "json"`.
- A request is refused unless it carries exactly one `Host` header and that
  header names `localhost`, `127.0.0.1` or `[::1]`, with or without a port,
  on every route and both listeners. A page whose own name was rebound to
  this machine is thereby served nothing.
- A request that carries an `Origin` is refused unless the origin names the
  host of its `Host` header. A request without `Origin` passes: it is not
  from a browser page.
- The optional TCP listener (`listen`, loopback addresses only). It serves
  the same read-only routes.
- `/etc/p-layer.toml` with the keys of the SPEC, every key optional, read
  under the rules of p-ermit (owner, mode, unknown and repeated keys
  refused).

## What is not built

- HTML pages, templates, htmx and assets; `format: "html"` on the WebSocket
  is answered with an `error` envelope that says so.
- Tuning, workspaces and units, logs, debug wrappers, the change journal,
  every `POST` route, the topics `units/...`, `unit/...`, `logs/...` and
  `events`, the `unit` filter of threads.
- Every CLI command but `serve`, and the TUI.
- Any privilege code, acting as a user, and the systemd unit. The keys
  `admin_group`, `max_user_priority` and `[[debug_wrapper]]` are read and
  checked and have no effect.
- p-usher's state and p-rover's findings in the host view (phase 5).

## Run

```sh
player serve                      # /etc/p-layer.toml, or the defaults if it is missing
player serve --config ./p-layer.toml
```

`player serve` exits 0 on SIGTERM or SIGINT and removes its socket; it
exits 3 when the configuration is refused or a listener cannot be bound.
Reading needs no privilege; what the running user cannot read is listed in
the `unreadable` member of a record.

From another machine, forward a local port to the socket and use that:

```sh
ssh -L 8080:/run/p-layer/p-layer.sock host
curl http://localhost:8080/api/host
```

Anyone who can open the forwarded port on the client machine reads what the
logged-in user may read.

The daemon answers only under a loopback name. In a browser, open the
forward as `http://localhost:<port>` (or `127.0.0.1`, `[::1]`), not under
another name of the client machine. curl on the socket needs a loopback
host in its URL: `curl --unix-socket /run/p-layer/p-layer.sock http://localhost/api/host`.

## Configuration

```toml
socket = "/run/p-layer/p-layer.sock"
# listen = "127.0.0.1:3100"          # read-only TCP, off by default
sample_interval = "1s"
```

`sample_interval` is the time between two snapshots of a subscribed topic.
A reading younger than half of it is given again instead of taking a new
one, so many clients cost one sample per interval.

## HTTP

Every answer is JSON. An error is
`{ "schema_version": 1, "error": { "check": "...", "message": "..." } }`
with the check that refused the request: `host` (403), `origin` (403), `path` (404),
`method` (405), `filter` (400), `websocket` (400), `read` (500).

| Route | Record |
|---|---|
| `/api/host` | `cpus` (per online CPU: `package`, `core`, `siblings`, `node`, `role`, `isolated_by`, `busy_percent`), `loadavg`, `isolation` (every source), `unreadable` |
| `/api/threads` | `threads` (per thread: `pid`, `tid`, `uid`, `comm`, `cmdline`, `kind`, `state`, `policy`, `priority`, `nice`, `last_cpu`, `allowed`, `cpu_percent`, `voluntary_per_s`, `involuntary_per_s`, `description`, `doc_url`), `unreadable` |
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

## WebSocket

One JSON object per text message:

```json
{ "v": 1, "type": "subscribe", "id": "a1", "data": { "topics": ["host", "threads?kind=irq"], "format": "json" } }
{ "v": 1, "type": "snapshot", "topic": "host", "data": { "schema_version": 1 } }
{ "v": 1, "type": "error", "id": "a1", "topic": "weather", "data": { "check": "topic", "message": "no such topic" } }
```

- `subscribe` and `unsubscribe` carry `data.topics`; `subscribe` also
  `data.format`. Neither is acknowledged. A topic that is refused gets one
  `error` with `topic`; the other topics of the message are subscribed.
- `ping` is answered with `pong` and the same `id`.
- Every sample interval, each subscribed topic gets a `snapshot` whose
  `data` is the record of the HTTP route. A view nobody subscribes to is
  not sampled.
- `error` carries `data.check`: `envelope`, `type`, `format`, `topic`,
  `filter`, `read`.
- At most 32 topics per connection and 64 KiB per message; an `id` of at
  most 128 characters and a topic of at most 256, neither with a control
  character or a bidirectional mark.

## Tests

`cargo test -p p-layer` runs the daemon on a real Unix socket against a
p-roc fixture tree. Where no Unix socket can be bound, a test prints
`SKIPPED`; with `PLAYER_TESTS_STRICT` set that is a failure.
