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
| `probe jitter [--duration 60s] [--arm]` | evaluates the limits and every guard, lists what each guard checked and the cyclictest call; refuses, with or without `--arm` (guard `lock`) |
| `probe nic-sweep` | refuses |

## Conventions

- `--format text|json`, `--output <file>`; JSON members as the SPEC lists
  them (`mode` is `observe` or `probe`).
- Exit codes: 0 nothing above info, 1 warnings, 2 critical findings, 3 the
  diagnostic failed, 4 refused (a usage error, a limit, a guard, a missing
  `--arm`).
- Every subcommand reports `stale-probe` while a directory under
  `[probe] ledger_dir` holds a `plan.json` without a `restored` marker.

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
| `lock` | always: there is no probe ledger to take a lock in |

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
max_duration = "5m"        # --duration above this refuses
priority = 80              # SCHED_FIFO priority, 1 to 99
interval_us = 1000
threshold_us = 100         # cyclictest's histogram width; its overflows are the count at or over it
```

The cyclictest call is rt-tests 2.x: `--quiet --mlockall --policy=fifo
--priority=<p> --interval=<i> --distance=0 --threads=<isolated CPUs>
--affinity=<isolated> --mainaffinity=<housekeeping> --duration=<s>s
--histogram=<threshold>`; its summary lines (`# Total:`, `# Min/Avg/Max
Latencies:`, `# Histogram Overflows:`) are read per thread.
