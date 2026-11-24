# p-lumber

A plumber for zero-copy IPC. The binary `plumber` lists the iceoryx2
services of a host, decodes their samples by a pattern and measures rate,
jitter and loss. The contract, including what is not built, is
[`SPEC.md`](SPEC.md).

```
cargo build -p p-lumber --release     # the binary is target/release/plumber
```

## What is built

- **Patterns** (`pattern`): byte order `< > =` (none: native), the letters
  `b B h H i I q Q f d`, `Ns` bytes, `Nx` padding, field names
  (`seq:Q ts_ns:Q 6d`). No alignment is inserted. A field named `seq` drives
  loss detection, one named `ts_ns` publisher-side latency; both must be a
  single integer. A name needs a field of its own: `p:3d` and a named
  padding are refused, and so are `@`, `l`, `L`, `c` and a count of 0. A
  payload whose size differs from the pattern's is refused with both sizes.
  Without a pattern, a hex dump.
- **Arrival statistics** (`stat`), on receive times: rate over the span from
  the first to the last sample; interval min, avg, max, stddev; jitter as the
  absolute deviation of each interval from the nominal period (`--period`,
  else the median interval) with p50, p90, p99, max and a log2 histogram;
  payload sizes; with a `seq` field the samples lost, the longest gap and the
  steps back (sequence numbers wrap in the field's width); with a `ts_ns`
  field the latency, counting timestamps that lie after their receive time
  apart. Percentiles and histograms come from `p_roc::stats`.
- **Settings** (`config`): `/etc/p-lumber.toml` with `[stat]` (`duration`,
  `cpu`, `priority`) and `[[type]]` (`service` glob, `pattern`), and
  `~/.config/p-lumber/types.toml` with `[[type]]` only. A service takes the
  first matching rule, the person's file first; `*` does not cross `/`.
  Both are read by `p_ermit::settings`. `--config` and `--types` name other
  files.
- **The seam** (`transport`): the `Transport` and `Subscription` traits and
  the types the views need (service, static configuration, node, sample,
  how samples are noticed). No implementation.
- **The realtime options** (`rt`): off Linux `--cpu` and `--priority` (and
  the same keys in `[stat]`) are refused. On Linux an RT priority is refused
  for a thread whose affinity reaches outside p-usher's allowed set, in
  either mode; the refusal names the set, its source and the mode. The set
  comes from p-roc's reader (`p_roc::usher`): p-usher's
  `/run/p-usher/state.json` when it is there and well-formed (the
  configuration the daemon last used, also after it stopped), else what
  p-usher computes from `/etc/p-usher.toml` (`allowed_cpus`) or, without the
  key or the file, `/sys/devices/system/cpu/isolated`; a refusal then says
  that a faulty status file was skipped. An empty set refuses nothing, since
  p-usher then evaluates no thread. An unreadable `/etc/p-usher.toml` fails
  (exit 3).
- **The CLI frame**: `list [<glob>]`, `nodes`, `inspect <service>`,
  `echo <service> [--pattern] [--count]`, `stat <service> [--pattern]
  [--duration] [--period] [--cpu] [--priority]`, with `--format text|json`.

## What is not built, and why

- **The iceoryx2 transport**, and with it `list`, `nodes`, `inspect`,
  `echo`, `stat` end to end and the untyped subscription: iceoryx2 is not in
  the offline registry this was built against. Each of these subcommands
  checks its arguments and settings, then refuses with exit code 4 and
  `this build has no iceoryx2 transport`. The JSON output records are not
  defined yet for the same reason.
- **`bench`** (phase 2) and **`tui`** (phase 3): refused, `not built in this
  version`. The benchmark payload is not fixed far enough by the SPEC (field
  widths and order, whether `--size` includes them, how the service records
  its type).

## Conventions

- Exit codes: 0 ok, 3 failed (a settings file refused), 4 refused (a usage
  error, an option this host or build does not allow).
- Errors name the file, the entry and a byte position in a pattern, never a
  value from the file. Decoded bytes are shown as a quoted string only when
  every byte is printable ASCII, else as hex; the hex dump shows `.` for
  anything else.
