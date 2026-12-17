# p-rover

A rover for realtime Linux hosts. The binary `prover` answers one question
about the host per subcommand: which threads are realtime and where they
run, how IRQs and NIC queues are placed, what the kernel command line
says against what was declared, who disciplines the clock, why the
previous boot froze. The contract, including the parts that come later,
is [`SPEC.md`](SPEC.md).

```
cargo build -p p-rover --release     # the binary is target/release/prover
```

## Subcommands

Observe (reads only):

| Subcommand | What it reports |
|---|---|
| `procs` | RT threads and every thread on an isolated CPU |
| `sched [--cpus <set>] [--duration 5s]` | run, wait and switch rates of RT threads and those on the chosen CPUs |
| `irq [--duration 5s]` | IRQ affinity, `/proc/interrupts` delta, timer ticks on isolated CPUs |
| `cmdline` | the live kernel command line against the declared one, kernel flavour, sysctls |
| `nic <if> [--delta 10s]` | link, driver, counters, rings, coalescing, queues and their IRQs |
| `serial` | serial ports, the console, getty |
| `clock` | chrony, ptp4l, phc2sys, PTP clocks |
| `lastboot [--boot -1]` | the previous boot's kernel log, filtered for freeze signatures |
| `hung [--all] [--duration 2s]` | tasks in D state across two samples, with wait class |
| `analyze --pid <pid> [--static]` | one process: placement, memory, endpoints, interfaces, kernel bypass, host settings |

Probe (loads the host):

| Subcommand | What it does |
|---|---|
| `probe jitter [--duration 60s] [--arm]` | evaluates the limits and every guard, lists what each guard checked and the cyclictest call; with `--arm` and every guard clear it runs cyclictest as a child under a ledger and reports min/avg/max and the count at or over the threshold per thread |
| `probe status` | every ledger under `[probe] ledger_dir` and where it stands: `restored`, `running`, `stale` (a probe died), `kept` (the revert file of an `apply`) |
| `probe restore [--force] <id> \| --all` | puts back what a probe left; `--all` takes the stale ledgers, a kept one only by its id |
| `probe nic-sweep <if> [--matrix quick\|full] [--cell 5s] [--arm]` | the loopback harness on the configured cabled pair (`[probe.nic_sweep] pair = [sender, receiver]`, `<if>` the receiver): frames from the sender to the receiver under a matrix of ring size, rx coalescing, IRQ core and an RT hog, with the receiver's drop counters and the frames lost per cell. Refuses outside its limits, with a guard that matches, without a pair, two isolated CPUs and a housekeeping one, a ring above `ring_small`, a raw packet socket (`CAP_NET_RAW`) or `--arm`; with `--arm` it changes the ring, rx-usecs, the IRQ affinity and the admin state of the pair through the ledger and puts each back on every way out. Its writes need `CAP_NET_ADMIN`; they and the frames have run only against fakes, a sweep on a cabled pair is the operator's check |
| `apply <report.json> [--only <id>...] [--dry-run]` | writes the changes the findings of a report recommend, each checked against the live value, through a ledger that is the revert file |
| `revert <revert-file> [--force]` | puts back what `apply` changed |

`probe jitter --arm`, `probe nic-sweep --arm`, `probe restore`, `apply` (not `--dry-run`) and `revert`
change the live host and refuse `--proc-root`, `--sys-root`, `--dev-root`, `--etc-root` and `--boot-root`.

## Conventions

- `--format text|json`, `--output <file>`; JSON members as the SPEC lists
  them (`mode` is `observe` or `probe`).
- Exit codes: 0 nothing above info, 1 warnings, 2 critical findings, 3 the
  diagnostic failed, 4 refused (a usage error, a limit, a guard, a missing
  `--arm`).
- Every subcommand reports `stale-probe` while a directory under
  `[probe] ledger_dir` holds a `plan.json` without a `restored` marker, an
  `apply` ledger (a revert file kept on purpose) excepted; that one is the Info
  finding `applied-changes` until it is reverted.
- A probe that ran and did not complete (a signal, the wall-clock cap, a
  failed child) exits 3; a restore that left an entry open reports
  `probe-restore-incomplete` and exits 1.

## Probe guards

A probe evaluates every guard before it touches anything and lists each one
as a `guard` record (`checked`, `matched`, `unreadable`, `refuses`), also
when nothing matched; the `refusal` record gives every reason. A guard
refuses when it matched something or could not read a source it needs.

| Guard | Refuses when |
|---|---|
| `isolation` | the live isolated set (`isolated` ∪ `nohz_full`) differs from the declared one, or none is declared |
| `rt-threads` | a userspace FIFO or RR thread with priority > 0, or a DEADLINE thread, is allowed onto a target CPU |
| `fieldbus-master` | a packet socket on ethertype `0x88a4` or `0x8892`, a packet socket on an interface matching `fieldbus_interfaces` (an unbound one counts when any glob is set), a network device bound to `vfio-pci`, `uio_pci_generic` or `igb_uio`, or `/sys/module/ec_master` or `ec_generic` |
| `site` | a process comm matches a `guard_processes` regex (unanchored) or a `guard_paths` path exists |
| `lock` | another probe holds the `flock` on `<ledger_dir>/lock` (read only: a shared lock is tried and let go, nothing is created), or an account other than root cannot open the lock file (mode 0600) and so cannot tell |

`/proc/net/packet` is readable without privilege and lists the packet
sockets of the caller's network namespace.

## Configuration

`/etc/p-rover.toml` (or `--config`), read only if owned by root or the
running user and not writable by group or others; unknown keys are refused.
`probe jitter` refuses unless every key of `[probe.jitter]` is set:

```toml
[probe]
guard_processes = []       # comm regexes
guard_paths = []           # paths whose existence refuses
ledger_dir = "/run/p-rover/probe"

[probe.jitter]
max_duration = "5m"        # --duration above this refuses; at most 24h
priority = 80              # SCHED_FIFO priority, 1 to 99
interval_us = 1000
threshold_us = 100         # cyclictest's histogram width; its overflows are the count at or over it
```

The cyclictest call is rt-tests 2.x: `--quiet --mlockall --policy=fifo
--priority=<p> --interval=<i> --distance=0 --threads=<isolated CPUs>
--affinity=<isolated> --mainaffinity=<housekeeping> --duration=<s>s
--histogram=<threshold>`; its summary lines (`# Total:`, `# Min/Avg/Max
Latencies:`, `# Histogram Overflows:`) are read per thread.

## Ledger, restore and apply

An armed probe takes the exclusive `flock` on `<ledger_dir>/lock` (mode 0600, so no other
account can hold it; `<ledger_dir>` must be trusted: root's or the user's, writable by nobody
else), restores
every stale ledger first (one that cannot be restored cleanly refuses the
probe), then writes its own ledger `<ledger_dir>/<UTC time>-<pid>/plan.json`
before it starts anything: cyclictest is recorded right after its spawn and
ends with the probe (`PR_SET_PDEATHSIG`). The restore runs when the child
exits, fails, on SIGINT, SIGTERM and SIGHUP, and at the wall-clock cap
(`--duration` plus 10 s); it is idempotent. Each handled entry is a
`restored` record with what the knob reads now against what was recorded.
A restore handles every entry also when a write of the ledger fails, and a value that
was recorded but never completed is written back only over the value it asked for. A
ledger of another boot (the ledger records `boot_id`) is not restored: no knob is
written, its entries are marked gone and the output says so
(`ledger_of_another_boot`). A ledger that is damaged or of another schema version
does not stop the others: they are handled and the refusal names it at the end.

`apply` refuses a report of another host, of another schema or started before
this boot, whole. It skips a change whose `from` is not the live value (it moved
since the report), whose thread is not the one the report saw (another start
time), that is not about the subject of its finding, whose `from` cannot be
written back (a policy `revert` cannot set, a priority or nice value outside its
range), and a change that would leave a thread in what p-usher counts as a
violation (a FIFO or RR thread whose affinity meets housekeeping, judged after
the change: a SCHED_OTHER thread may be moved onto housekeeping; with an empty
allowed set the rule is off); it warns when a change of an IRQ's affinity will be undone at
boot (`irqaffinity=` on the command line, an `[irq] expected` entry). Its
ledger has the tool name `apply`: it is kept until `revert` or
`probe restore <id>`, and neither `stale-probe` nor the next probe touches it;
every subcommand reports it as the Info finding `applied-changes` until it is
reverted (a reboot ends the changes and the ledger together).
The re-measurement the SPEC describes is not built: a report does not carry
the arguments of the run that wrote it.
