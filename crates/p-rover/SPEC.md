# p-rover - specification

A rover for realtime Linux hosts: one toolkit for diagnosing realtime
behaviour - threads, scheduling, IRQs, NICs, fieldbus cycles, clocks, boot
configuration - and, as its flagship, `analyze`, which explores one running
process and reports how its parts work together per cycle and what to
change. Binary `prover`. Part of procession: p-usher enforces where RT
threads may run, p-layer starts and tunes processes and shows p-rover's
findings, p-roc is the shared library.

License: MIT OR Apache-2.0. Distribution: crates.io (`cargo install p-rover`).
The crate is a library and a binary: p-layer calls `analyze` and the rule
engine in-process.

## Problem

Users of realtime hosts rarely know which of their threads is the cyclic
one, which NIC queue and IRQ thread their frames travel through, on which
CPU that IRQ runs, or that their loop spins on `-EAGAIN`. The kernel exposes
all of it (procfs, sysfs, tracepoints); the tools that read it are scattered
(ps, ethtool, tcpdump, bpftrace, cyclictest, chronyc, journalctl), each with
its own output and none that puts it together for one process.

## Scope

- **One binary, subcommands.** Every diagnostic is a subcommand with the
  same conventions (output, modes, exit codes). `analyze` is built from the
  same collectors the single subcommands use.
- **Standalone.** No dependency on any site tooling. Site specifics
  (expected IRQ masks, fieldbus interfaces, a loopback pair, probe limits)
  come from a config file, never from code. A site wrapper (e.g. an admin
  diag framework) calls p-rover with `--format json` and adds its own
  access control.
- **Two modes, never mixed:**
  - `observe`: reads only. The default and the only mode of every
    subcommand outside `probe`.
  - `probe`: actively loads the host or changes knobs. Only under
    `p-rover probe <name>`, only with `--arm`, every changed knob recorded
    in a ledger on disk before it is touched and restored on exit, on
    signal and on the wall-clock cap; the restore list printed in the
    result (see Guards and Ledger under Probe).
- Non-goals: no daemon, no continuous or automatic tuning, no enforcement
  (p-usher), no fixing application code (only naming the problem).
- **Later: `apply` / `revert`** executes the changes `analyze` proposes (see
  Findings); the data model carries them from the start.

## Subcommands

### Observe

| Subcommand | What it reports |
|---|---|
| `procs` | RT threads (FIFO/RR: priority, policy, current CPU, affinity) and every thread currently on an isolated CPU, kernel threads included |
| `sched [--cpus <set>] [--duration 5s]` | Two samples of every FIFO/RR/DEADLINE thread and every thread on or allowed onto the chosen CPUs (default: isolated set): run, wait and switch rates from `schedstat`/`sched`, per-CPU totals; a thread above 10 000 voluntary switches/s is a micro-sleep poller, busy threads flagged; a reused tid is dropped; a missing `sched` file (no `CONFIG_SCHED_DEBUG`) is reported as degraded |
| `irq [--duration 5s]` | IRQ affinity and effective affinity, `/proc/interrupts` delta. Flagged: effective affinity touches an isolated CPU **and** the count moved there (managed IRQs and per-queue NIC IRQs may sit outside a mask legitimately), or the affinity deviates from the expected masks of the config. `LOC`, `CAL`, `RES`, `TLB` rates per isolated CPU against `CONFIG_HZ` (a tick rate far above HZ is a thread sleeping and waking at that rate there, see `sched`); `workqueue/cpumask`; irqbalance state |
| `cmdline` | RT-relevant keys of the live `/proc/cmdline` (isolcpus, nohz_full, rcu_nocbs, rcu_nocb_poll, irqaffinity, kthread_cpus, threadirqs, skew_tick, tsc, nosmt, idle, `*.max_cstate`, `*_pstate`, mitigations, nmi_watchdog, hugepages, transparent_hugepage, console), diffed against the declared cmdline: `declared_cmdline` from the config, otherwise a replay of `/etc/default/grub` plus `/etc/default/grub.d/*.cfg` in grub-mkconfig order with `$GRUB_CMDLINE_LINUX*` substitution (`BOOT_IMAGE`, `root=`, `ro` ignored); kernel release and PREEMPT_RT (`uname -v`, `/sys/kernel/realtime`); sysctls as they stand: the watchdogs and `watchdog_cpumask`, `hung_task_timeout_secs`, `sched_rt_runtime_us`, `timer_migration`, `vm.stat_interval`, `perf_event_paranoid`, `net.core.busy_poll`/`busy_read` |
| `nic <if>` | Link, driver, error counters (`rx_missed`, `rx_fifo`, `rx_crc`, `rx_no_buffer`, …), rings, coalescing, offloads, EEE, queues, their IRQs and IRQ threads with affinity and priority |
| `nic <if> --delta 10s` | Only the counters that moved, errors and drops first: an overflow in progress |
| `cycle [<if>] [--duration 10s] [--period <us>] [--protocol auto\|ethercat\|none]` | Cyclic traffic on an interface from the frames on the wire, per flow (ethertype, addresses, UDP ports): send interval (late/early beyond ±20 % of the nominal period, `--period` or the median), frame sizes, bursts. With a matching decoder additionally tx/rx pairing: round trip, frames without answer, protocol annotations. EtherCAT (`0x88A4`): pairing by datagram index, working-counter changes, direction without knowing the master (the first slave sets the locally-administered bit of the source MAC on the way back). Without `<if>`: the one fieldbus interface that is up, otherwise refused. Header bytes only; no payload is stored or leaves the host |
| `wake <a> <b> [--duration 10s]` | Two threads (a tid, or a comm that exactly one FIFO/RR thread carries) over the sched tracepoints: period of each, phase of b after a, who wakes b (by comm and tid), wake-to-run latency and b's runtime per activation, as histograms |
| `clock` | Who disciplines `CLOCK_REALTIME`: chrony state and sources, ptp4l/phc2sys state, PTP hardware clocks; flags two disciplining services at once |
| `lastboot [--boot -1]` | Freeze post-mortem: the previous boot's kernel log filtered for rcu, watchdog, stall, hung, blocked, oom, lockup, panic, `BUG:`, Oops, NMI, Call Trace, thermal, throttling; its last lines and whether they end in an orderly shutdown; the boot list; which hang detectors the RT tuning has disabled (absence of a stall report is not evidence of a clean shutdown) |
| `hung [--all] [--duration 2s] [--stack-lines 14] [--max 50]` | Live hang triage, the running counterpart of `lastboot`: tasks in D state, sampled twice `--duration` apart so a passing D is not reported (both samples kept); per task pid, tid, comm, uid, ppid, wchan, kernel stack (root only, else marked unreadable), exe and cwd by readlink only (never stat, so no autofs or hung-NFS trigger), how long it has been in D when schedstat allows; grouped by wait class from wchan and stack: NFS/RPC server wait (`rpc_wait_bit_killable`, `nfs_wait_bit_killable`, `xprt`), local lock (`mutex_lock`, `*_lock`, `rwsem`), block I/O, other. `--all` adds tasks in S whose wchan is NFS/RPC. Also the hang detector state (`hung_task_timeout_secs`, `hung_task_warnings`) |
| `serial` | Serial ports: which ttyS is the console, IRQ, tx/rx counters, modem lines, PCI path, `console=` on the cmdline, getty units |
| `analyze --pid <pid>` | The flagship, below |

### Probe (`p-rover probe <name> --arm`)

| Probe | What it does | Restores |
|---|---|---|
| `jitter [--duration 60s]` | cyclictest on the isolated set at the configured priority and interval, one thread per isolated CPU, its main thread pinned to the housekeeping CPUs: min/avg/max per thread, count at or over threshold | cyclictest stopped |
| `nic-sweep <if> [--matrix quick\|full] [--cell 5s]` | Loopback harness on the configured cabled pair: `<if>` is the measured receiver, the peer the sender. Cyclic bursts of synthetic frames (EtherCAT's ethertype, a magic and a sequence number, no protocol payload) under a matrix of ring size × coalescing × IRQ core × RT hog; `quick` is the fault cell plus one knob flipped at a time, `full` all 16 cells. Needs two isolated CPUs (dirty: IRQ and hog; clean: IRQ and sink) and one housekeeping CPU (sender). A pre-flight of 50 frames proves the loop is closed before the sweep spends minutes on it. Per cell: `rx_missed`, `rx_fifo`, `rx_no_buffer`, application losses, with the knobs as actually applied | ring, coalescing, IRQ affinity, link admin state (IFF_UP, not operstate); the load runs as threads of the probe, which end with it |

**`nic-sweep`, as built.** `<if>` is the receiver and must be the second name of
`[probe.nic_sweep] pair = [sender, receiver]`. The axes and their fault values: the ring of the
receiver at `ring_small` (good value: the ring it had; its tx ring is not changed), rx-usecs at
`coalesce_us` (good: 0), the IRQs of the receiver on the dirty CPU (good: the clean one), an RT hog
at `hog_priority` on the dirty CPU (good: none). The dirty and the clean CPU are the first two
isolated CPUs, the sender runs on the first housekeeping CPU, the sink on the clean CPU. `quick` is
the fault cell, then the fault cell with one axis at its good value, four times; `full` all 16 cells.
It refuses, before any write, when: the pair or a value of `[probe.nic_sweep]` is not in its range;
`<if>` is not the receiver; a cell is under 1 s or over `cell_max_duration`; the whole sweep (cells
× (cell + 2 s) + 6 s of setup) is longer than `max_duration`; fewer than two isolated or no
housekeeping CPU; an interface of the pair or an IRQ of the receiver is not found; the ring, rx-usecs
or the admin state cannot be read; the ring is not above `ring_small` or rx-usecs is not 0 (the sweep
compares against 0); a guard matches (against the two target CPUs); `--arm` is missing; the packet
sockets cannot be opened (`CAP_NET_RAW`).

Under the ledger it first brings the pair up where it is down, then sends the pre-flight of 50
frames (1 kHz, one per burst) and refuses, restored, when none of them arrives. Per cell, in this
order: the ring, then the receiver's IRQs read again (a ring change may reset the device and give its
IRQs other numbers, so an affinity is never written against a number read before it), then their
affinity, then rx-usecs; one second of settle; the receiver's counters; the load for the cell's
duration; the counters again. Every write is a `Change` through the ledger, which holds it on disk
before the knob changes; a knob written twice keeps its first value. A cell's record carries the
knobs as read back, `rx_missed`, `rx_fifo`, `rx_no_buffer` (the driver's counters and the kernel's,
by their usual names, `null` where the driver has none), the frames sent and received, and
`application_lost`, the difference. The load is bursts of `burst` frames at `freq_hz` of `frame_bytes`
bytes with EtherCAT's ethertype from an `AF_PACKET` socket on the sender to one on the receiver, a
sink counting the frames with the probe's own magic and pid, and the hog; all of it threads of the
probe, so none outlives it (SIGKILL included) and the ledger holds no child. The restore runs on
normal end, on a failed load or knob write, on SIGINT, SIGTERM and SIGHUP (read between polls), on
the wall-clock cap (`max_duration` and the grace of the probe) and when the probe panics; a value
that cannot be put back (a large ring failing with `ENOMEM`) is the finding
`probe-restore-incomplete`, the ledger stays unrestored and `probe restore <id>` tries again.

Not verified here: the guest has no `CAP_NET_ADMIN`, no `CAP_NET_RAW` and no cabled pair, so the
writes of ring, coalescing and `IFF_UP`, the packet sockets and the load have run only against the
fakes (`FakeKnobs`, a stand-in for the frames); the read ioctls ran for real. The real sweep is the
operator's check on a host with a cabled pair, at the release candidate.

Limits (maximum durations, priorities, matrix axes) come from the config;
a probe refuses arguments outside them. Probes need explicit limits: a
probe refuses unless every key of its section is set.

**Guards.** Every probe refuses, before it touches anything, when

- the live isolated set differs from the declared one (`declared_cmdline`
  or the bootloader config, see `cmdline`), or none is declared;
- a userspace FIFO/RR/DEADLINE thread with priority > 0 runs on a target
  CPU (kernel threads excluded);
- a fieldbus master seems to run: a packet socket with a known fieldbus
  ethertype (`0x88A4`, `0x8892`), a packet socket on an interface matching
  `fieldbus_interfaces`, a fieldbus NIC bound to `vfio-pci` /
  `uio_pci_generic` / `igb_uio`, or the module `ec_master` / `ec_generic`
  loaded (`nic-sweep` ignores sockets on its own pair and refuses when one
  is bound there);
- a process matches `guard_processes` or a path in `guard_paths` exists
  (site hooks, e.g. a seat reservation file);
- another probe holds the lock.

The lock is an exclusive `flock` on `<ledger_dir>/lock`. The file is mode 0600 (an
existing one of another mode is set to 0600 when the lock is taken), because a
`flock` also works on a read-only descriptor: an account that could open the file
could hold it and keep root from every probe, apply, revert and restore. An account
other than root therefore cannot open it, and the guard reads that refused open as
"cannot tell" and refuses (the unreadable list names it), not as a fault of the host.
`<ledger_dir>` itself must be a directory owned by root or the running user that
nobody else can write; the lock is not taken in any other.

A thread runs on a target CPU when its allowed set intersects the target
CPUs. A DEADLINE thread counts at any priority. Any network device bound to
a bypass driver refuses. Packet sockets are read from `/proc/net/packet`;
only the caller's network namespace is seen. A guard that cannot read its
source refuses. `guard_processes` are unanchored regexes on the comm.

The result lists what each guard checked, also when nothing matched.

**Ledger.** A probe records everything it changes or starts as an entry in
`<ledger_dir>/<id>/plan.json`. `<id>` is the UTC start time and the pid,
for example `20261124T101500Z-4711`; its directory is created exclusively.
An entry is a value (a p-roc `Change` with `from` and `to`, and the value
read back after the write) or a child (pid, start time, comm), each with a
state. A value entry is written and fsynced before the knob is changed and
completed after it; a child entry is written right after the spawn, and a
child is started so that it ends with the probe and after its own
duration. Restore stops the children, then puts the values back last to
first; it runs on normal exit, on SIGINT/SIGTERM/SIGHUP and on the
wall-clock cap, is idempotent (a `restored` marker), re-reads every knob
afterwards and prints the diff against the recorded values, with the side effects a value does
not undo (a device that restarted, counters that moved). A value is
written back only while the live value is the one the probe left (for an entry that was
recorded and never completed, where the write may not have happened: the one it asked
for, `to`); otherwise it is left alone and reported, and `probe restore --force`
writes it regardless. A restore handles every entry also when a write of the ledger
fails (`/run` full or read-only): the first error is returned after the last entry, the
ledger is then not marked restored, and the next restore finds the values as they stand.

- A value counts as restored when it reads back as recorded; a side effect
  it does not undo is named by a fixed text per `Change` variant.
- The ledger directory and its files are owned by root, mode 0755 and
  0644 (the lock 0600), and are read with p-ermit's owner and mode check.
- A ledger records the boot it was written in (`boot_id` of
  `/proc/sys/kernel/random/boot_id`). A ledger of another boot, which a
  `ledger_dir` on disk can hold, is treated as gone: its pids, start times and
  IRQ values mean nothing now, so no knob is written and no process is signalled,
  also with `--force`; its open entries are marked gone, the output says so
  (`ledger_of_another_boot`), and the ledger is marked restored. A ledger without
  a boot id (an earlier build) is not judged by it.
- An entry of an unknown kind leaves the ledger unrestored; it is never
  skipped.

A probe that dies without restoring (SIGKILL, abort) leaves its ledger:

- `p-rover probe status` lists ledgers and whether they are restored;
- `p-rover probe restore [--force] [<id> | --all]` applies them;
- every subcommand, observe included, emits the finding `stale-probe`
  while an unrestored ledger exists;
- the next probe restores stale ledgers before it writes its own.

A ledger that holds the marker `restored` is skipped without being read. One that
cannot be read (damaged, or of another schema version) or restored does not keep the
others from being handled: the next probe and `probe restore --all` handle every other
ledger first and refuse at the end, naming each one that failed.

No dead-man timer in p-rover: a wrapper that wants one runs
`systemd-run --on-active=<cap+grace> p-rover probe restore --all` next to
the call, which is all the Python original's timer did.

## Conventions for every subcommand

- `--format text|json`, `--output <file>`. JSON: `{schema_version,
  subcommand, host, started_at, mode, cost, unreadable: [...],
  records: [...], restored: [...], findings: [...]}`. `schema_version` is 2: the
  `subject` of a thread finding carries the thread's `start_time` (`stat` field
  22) and that of an IRQ finding the `thread` (`tid`, `start_time`) where a
  change names it; `apply` reads them, and a report of schema 1 is refused with
  the reason.
  Records are flat, typed, one per observed object, so a wrapper can map
  them onto its own record format. `unreadable` names every source the run
  could not read (a path, a netlink query, a tracepoint) with the reason,
  so a wrapper tells a partial result from a clean one without parsing
  findings.
- Exit code: 0 nothing above info, 1 warnings, 2 critical findings,
  3 the diagnostic itself failed, 4 refused (guard, limit, missing `--arm`).
- Cost class per subcommand (`light` or `heavy`, i.e. tracing or long
  windows) shown in `--help` and in the JSON header.
- Every finding of any subcommand uses the `Finding` type below, so
  `analyze` and the single subcommands report alike.

**What a wrapper may rely on** (p-robe calls `prover <subcommand> --format json`
by absolute path with a cleared environment): the object's top-level members
(`schema_version`, `subcommand`, `host`, `started_at`, `mode`, `cost`,
`unreadable`, `records`, `restored`, `findings`), the `type` member of every
record, the `id`, `severity`, `subject`, `evidence`, `recommendation` and
`changes` of a finding, and the exit codes above (0, 1, 2 are results; 3 the
diagnostic failed, 4 refused or a usage error). Records keep their field
order. `procs` and `irq` bound their own answer: at most `--max` thread
records and 100 findings (`procs`); at most `--top` unflagged IRQ records,
100 flagged ones and 100 IRQ findings (`irq`); the summary record says
`truncated`.

**Strings from outside.** Every string `prover` writes, in text and in JSON,
passes through `p_ermit::text` (the workspace rule): a control character or
bidirectional mark becomes visible literal text (`\u{202e}`), a backslash
is doubled, a byte that is not UTF-8 becomes `\x{ff}` (names, command lines and
link targets are read as bytes, so one bad byte no longer makes a thread
unreadable). The escape is in the string's content, so a JSON parser does not
turn it back into the character. A record or finding with an escaped string has
`"escaped": true`; one with a cut field has `"clipped": {"<field>": <full length
in bytes>}`; both members are absent otherwise. The top level counts them:
`escaped_records` (records, findings and `unreadable` entries) and
`clipped_records`. The finding `odd-characters` (info) names an escaped thread,
IRQ or interface name. Bounds count **characters of the escaped text**: comm 64;
interface, IRQ, driver, tty and wait-channel names 128; paths and a process's
command line 4096; a kernel stack frame, a sysctl, `chronyc` or ethtool value 256;
a journal line 1024; the kernel and bootloader command lines 8192; the host name
255; error text in `unreadable` 512; any other field 4096. The text form quotes a
value with a space or quote in double quotes and prints nothing raw.

## Configuration

`/etc/p-rover.toml`, every key optional; without it every subcommand runs
with defaults and probes refuse (they need explicit limits).

```toml
fieldbus_interfaces = ["lab*"]          # globs; used by analyze and as default for nic/cycle
# declared_cmdline = "isolcpus=…"        # what cmdline should say; otherwise read from the bootloader config

[irq]
# expected = { "lan0-TxRx-*" = "4-7" }   # IRQ name glob → expected affinity

[probe]
guard_processes = []                     # comm regexes that make every probe refuse
guard_paths = []                         # paths whose existence makes every probe refuse (e.g. a seat reservation)
ledger_dir = "/run/p-rover/probe"

[probe.jitter]
max_duration = "5m"                      # at most 24h (the same for the nic_sweep durations)
priority = 80                            # above threaded IRQ handlers (50), below the kernel's own (99)
interval_us = 1000
threshold_us = 100

[probe.nic_sweep]
pair = []                                # [sender, receiver]; empty: probe refuses
max_duration = "10m"                     # whole sweep: cells × (cell + overhead)
cell_duration = "5s"
cell_max_duration = "30s"
matrix = "quick"
hog_priority = 90
ring_small = 256
coalesce_us = 50
freq_hz = 2000
burst = 16
frame_bytes = 128
```

## Requirements

- Most observe subcommands run unprivileged with partial results; full
  results need CAP_SYS_PTRACE (other users' fds and schedstat),
  CAP_NET_ADMIN (ethtool queries, `AF_PACKET`), CAP_BPF and CAP_PERFMON
  (tracing), or root. The JSON header's `unreadable` names what was not
  readable; a wrapper can grant the capabilities instead of root.
- Tracing: eBPF with kernel BTF (CO-RE). Fallback without BTF: tracefs,
  covering the scheduler analyses.
- External tools only where they are the reference implementation:
  cyclictest (`probe jitter`), chronyc (`clock`), the systemd journal
  (`lastboot`, via `sd-journal` or `journalctl`), `ethtool` (`nic`, `analyze`:
  the reference implementation for driver settings and counters; `--json`
  first, text where that is refused; an ioctl or netlink transport may replace
  it behind the same trait; `probe nic-sweep` writes ring, coalescing and the
  admin state through p-roc's ioctls, and needs no `ethtool` for a write). Everything else native:
  procfs, sysfs, ethtool over netlink, BPF, `AF_PACKET`.

## analyze

```
p-rover analyze --pid <pid> [--tid <tid>]... [--duration 30s]
                [--static] [--protocol auto|ethercat|none]
                [--stacks] [--format text|json] [--output <file>]
```

- `--pid`: the process; all its threads are analysed.
- `--tid`: marks threads the user declares critical: they always get a
  class, a cycle chain and a per-thread section, whatever the ranking;
  without it p-rover ranks threads itself (cyclic RT threads first).
- `--static`: procfs/sysfs/ethtool only, no tracing; instant, no
  perturbation, fewer findings.
- `--stacks`: additionally samples userspace call stacks of busy threads
  (`perf_event_open`); useful only with symbols (no help for JIT runtimes).

### Data model

```
Host      cpus{online, isolated, nohz_full, rcu_nocbs, housekeeping},
          settings{sched_rt_runtime_us, irqbalance, cmdline, governor, cstates}
Process   pid, comm, exe, uid, mem{VmRSS, VmLck}, threads[]
Thread    tid, comm, policy, rt_priority, affinity, last_cpu,
          ctx_switches{voluntary, involuntary}, class, metrics
Endpoint  fd, kind{packet, udp, tcp, xdp, vfio, uio, device, other}, ifindex?, proto?, pci?
Interface name, ifindex?, pci, driver, attached{kernel, vfio-pci, uio, igb_uio, none},
          link, queues[], coalesce, channels, eee, offloads
Queue     index, irq, irq_affinity, irq_effective_affinity, irq_thread{tid, policy, prio}
```

### Collectors

Shared with the observe subcommands (`procs`, `sched`, `irq`, `nic`, `cycle`,
`wake` are views onto the same collectors).

**Static** (always):
- `/proc/<pid>/task/*/{stat,status,sched,schedstat,syscall}`
- `/proc/<pid>/fd` → socket inodes → `/proc/net/{packet,udp,udp6,tcp,tcp6,xdp}`;
  device fds such as `/dev/EtherCAT<n>` (IgH master)
- `/sys/class/net/<if>/…`, `…/device/msi_irqs`, `/proc/irq/<n>/{smp,effective}_affinity_list`,
  IRQ threads by comm `irq/<n>-<name>`
- `/sys/bus/pci/devices/<addr>` of class `0x02` (network): the bound driver.
  A device bound to `vfio-pci`, `uio_pci_generic` or `igb_uio` is a
  kernel-bypass interface, tied to the process through its `/dev/vfio/<group>`
  or `/dev/uio<n>` fds and to its IRQs through `/proc/interrupts`
  (`vfio-msi`, `uio`)
- ethtool (netlink): coalesce, channels, EEE, link, features, statistics
- `/proc/cmdline`, `/sys/devices/system/cpu/{isolated,nohz_full}`, sysctl,
  presence of irqbalance

**Traced** (default, filtered in kernel by tgid / ifindex / ethertype):
- `sched:sched_switch`, `sched:sched_waking`/`sched_wakeup` with the waker
- `raw_syscalls:sys_enter`/`sys_exit`: per-thread counts, error returns,
  arguments of sleep calls
- `timer:hrtimer_expire_entry` (attributing timer wakeups)
- `irq:irq_handler_entry`/`exit`, `irq:softirq_entry` (NET_RX) with CPU
- `net:net_dev_xmit`, `net:netif_receive_skb`: ifindex, length, ethertype,
  the first bytes for protocol decoders
- `exceptions:page_fault_user`: minor/major faults per thread

Lost events are counted and reported; a window with losses is flagged.

Filter keys: `sched:*` by the CPU set the process's threads may run on, not
by tgid (co-runners and foreign RT threads on the same CPU are the point of
A7); `net:*` by ifindex and ethertype; everything else by tgid. Syscall
counts, error returns and sleep arguments are aggregated in BPF maps per
thread, never streamed per event: a hollow-spin thread issues millions of
syscalls per second, and streaming them would be the perturbation.

### Analyses

**A1 Thread class.** Per thread over the window:
`cyclic-timer` (fixed period, hrtimer waker), `event-driven` (woken by IRQ,
softirq or another thread, named), `busy-poll` (≈100 % runtime, voluntary
switches flat), `hollow-spin` (busy-poll plus a high rate of failing
syscalls, e.g. `read(fd 135) = -EAGAIN` 2.1 M/s, with what fd 135 is),
`idle`. Metrics: period, jitter p50/p99/max, runtime per activation, slack
(period − runtime), migrations, preemptions and by whom.

**A2 Sleep API.** `clock_nanosleep` absolute vs relative (relative drifts),
clock id, `nanosleep`, `timerfd`, poll/epoll timeouts.

**A3 Memory.** `VmLck` vs `VmRSS` (missing `mlockall`), faults in the
window, faults inside a cyclic activation.

**A4 Endpoints → interfaces.** Socket and device fds to interfaces; for
unbound packet sockets (ifindex 0) the interface comes from traced tx of
the process's threads. Per interface: tx/rx rate, period, jitter.

**A5 Protocol decoders.** A trait; without a matching decoder a flow still
gets period, jitter and sizes (A4), only pairing needs one. v1 ships
EtherCAT (ethertype `0x88A4`): tx/rx pairing by datagram index → round-trip
time, frames without answer, working-counter changes. PROFINET RT
(`0x8892`, frame id and cycle counter) is the next decoder: the site's
traffic is not EtherCAT alone. The same decoders serve `cycle`.

```rust
trait ProtocolDecoder {
    fn matches(&self, ethertype: u16, head: &[u8]) -> bool;
    fn key(&self, head: &[u8]) -> Option<u64>;   // pairs tx with rx
    fn annotate(&self, head: &[u8]) -> Vec<(String, String)>;
}
```

**A6 Cycle chain.** For each cyclic thread, per activation: wakeup → tx →
rx IRQ (CPU) → NET_RX → thread wakeup; median and p99 per segment, the CPU
of each hop.

**A7 Placement.** Thread CPU and affinity vs isolated set; IRQ CPU vs the
CPU of the thread it feeds; priority order IRQ thread vs application
thread; other RT threads and co-runners (their runtime) on the same CPU.

**A8 Host settings.** RT throttling, irqbalance, coalescing, EEE, queue
count, GRO, governor and C-states.

**Kernel-bypass masters.** A master that drives the NIC from userspace
through VFIO or UIO (optimised link layers of commercial stacks, DPDK) or
through its own kernel driver (IgH native `ec_*`) takes the interface out
of the network stack: no netdev, no `net:*` tracepoints, no `AF_PACKET`.
p-rover detects this from the PCI binding and the process's fds, says so
in the report, and still delivers what remains: thread classes and cycle
(A1–A3), the device's IRQ from `/proc/interrupts` and its affinity against
the thread's CPU (A7), host settings (A8). A4–A6 and `cycle` need a netdev;
a master on a raw socket over a netdev is fully visible. The site's master
is proprietary; which link layer it uses is to be read off a host
(`/proc/<pid>/fd`, `/sys/bus/pci/devices/*/driver`) and decides how much
of phase 3 applies there.

## Findings

```rust
struct Finding {
    id: &'static str,          // stable, e.g. "irq-off-core"
    severity: Severity,        // Info | Warn | Crit
    subject: Subject,          // thread, irq, interface, host
    evidence: Vec<Metric>,     // the numbers it rests on
    recommendation: String,
    changes: Vec<Change>,      // empty when only the code can fix it
}

```

`Change` is p-roc's type (`crates/p-roc/SPEC.md`): each variant carries the
value it replaces, so `apply` can check it and revert it. p-layer applies
the same `Change`s from its UI.

Initial rules (`analyze` unless noted):

| id | when | change |
|---|---|---|
| `hollow-spin` | A1 class hollow-spin | none; names syscall, fd, rate |
| `rt-on-housekeeping` | RT thread may run on a housekeeping CPU (also `procs`) | SetAffinity |
| `irq-off-core` | rx IRQ of the thread's interface runs on another CPU | SetIrqAffinity |
| `irq-below-app` | IRQ thread priority below the application thread it feeds | SetIrqThreadPriority |
| `irq-on-isolated` | an unrelated IRQ's effective affinity touches an isolated CPU (also `irq`) | SetIrqAffinity |
| `irq-mask-drift` | IRQ affinity differs from the configured expectation (`irq`) | SetIrqAffinity |
| `shared-rt-core` | two cyclic RT threads share a CPU | SetAffinity |
| `helper-on-rt-core` | non-cyclic thread of the process on the RT core | SetPolicy / SetAffinity |
| `relative-sleep` | cyclic loop sleeps relative | none |
| `no-mlock` | VmLck < VmRSS, or faults in activations | none |
| `coalescing-on` | rx-usecs > 0 on a cyclic interface (also `nic`) | SetCoalesce (not yet emitted) |
| `multi-queue` | cyclic interface has several queues | none; a channels change is not built |
| `eee-on` | EEE enabled on a cyclic interface (also `nic`) | none; an EEE change is not built |
| `nic-drops` | error or drop counters move (`nic --delta`) | none |
| `irqbalance` | irqbalance running | none |
| `deadline-miss` | runtime + jitter exceeds the period | none |
| `cmdline-drift` | live cmdline differs from the declared one (`cmdline`) | none |
| `two-clock-masters` | two services discipline the clock (`clock`) | none |
| `freeze-signature` | stall, hung-task or watchdog lines in the previous boot (`lastboot`) | none |
| `unclean-shutdown` | the previous boot's log does not end in an orderly shutdown (`lastboot`) | none |
| `hung-tasks` | tasks stay in D across both samples (`hung`); severity by count and wait class, NFS/RPC waits named with their mount | none |
| `isolation-drift` | live isolated set differs from the declared one (`cmdline`; refuses every probe) | none |
| `tick-on-isolated` | LOC rate on an isolated CPU far above `CONFIG_HZ` (`irq`) | none; points at `sched` |
| `stale-probe` | an unrestored probe ledger exists (every subcommand) | none; names `probe restore` |
| `applied-changes` | a kept ledger of `apply` is not reverted (every subcommand; Info, one per ledger: its id, its number of entries, `ledger_dir`) | none; names `prover revert <ledger directory>` |

## Report

- Text: summary, per-thread table, the cycle chain of each cyclic thread,
  findings by severity with evidence and recommendation.
- JSON: the full data model plus findings, with `schema_version`; the input
  `apply` will read.

## Perturbation

Kernel-side filtering, per-CPU ring buffers, default window 30 s. The
report states the event count, lost events and the backend, so a reader
can judge how much the measurement disturbed what it measured.

## apply / revert

- `p-rover apply <report.json> [--only <finding-id>...] [--dry-run]`:
  checks each `Change`'s `from` against the live value and skips (and
  reports) one that has moved since the report, executes the rest,
  re-measures for the same window, prints before / after per finding,
  saves a revert file. The revert file is a probe ledger, so `probe status`
  and `probe restore` see it too.
- `p-rover revert <revert-file>`: the lock is the configured `ledger_dir`'s; a
  path whose parent is another directory is refused.
- Respects p-usher's allowed set: it never leaves a thread in a state p-usher
  counts as a violation (a FIFO or RR thread whose affinity meets housekeeping,
  the online CPUs minus the allowed set), judged on the thread's state after
  the change; every FIFO or RR thread counts as a candidate, p-usher's
  exemptions are not read. IRQ changes are outside the rule. With an empty
  allowed set p-usher has no target and evaluates no thread, so the rule is off
  and skips nothing; the report's `source` record says so (`housekeeping_rule`
  false). It warns when a change will be undone at boot by static IRQ pinning.

**Built.** `apply` reads the report as a settings file (a regular file owned
by root or the running user, not writable by group or others; JSON without a
repeated key). A report of another host than the running one, or started
before this boot (`btime` of `/proc/stat`), or of another schema, is refused
whole, with the reason, and nothing is written. A change is skipped, with the
reason in its record, when it is not about the subject of its finding (a thread
change needs a thread subject of that tid, an IRQ change an IRQ subject, an
interface change that interface); when its thread is not the one the report saw
(the start time read now is another, or none was recorded, or the thread is
gone); when its `from` could not be written back (a deadline or unknown policy;
a FIFO or RR priority outside 1 to 99; a non-zero priority for other, batch or
idle; a nice value outside -20 to 19; an empty set of CPUs; a ring with a
size of 0; what the driver takes beyond that is not read); when it is an IRQ
thread priority and the thread is not named `irq/<irq>-` or is not `SCHED_FIFO`
(the live value and `from` are compared as policy and priority, `fifo 50`);
when the live value is not its `from`, or
when its result would be a violation by that rule: a `SetAffinity` of a FIFO or
RR thread onto housekeeping, or a `SetPolicy` to FIFO or RR of a thread whose
affinity meets housekeeping (the allowed set is p-usher's status file, else
`/etc/p-usher.toml`). A `SetAffinity` of a SCHED_OTHER thread onto housekeeping
is allowed. With an empty allowed set (no isolated CPU, no configuration) the
rule is off: no change is skipped for it. A dry run judges each change on the live state, not on the state
the earlier changes of the same run would leave. The warning at boot is given for a
`SetIrqAffinity` while the command line holds `irqaffinity=` other than the
new mask, or an `[irq] expected` entry matching the IRQ's name says another.
The writes go through the ledger (fsynced before each knob changes); `--dry-run`
reads only and takes no lock. When the ledger cannot be written in the middle of a run,
`apply` stops, returns the report with the record of the revert file and the Crit finding
`apply-ledger-error` (exit code 3) instead of refusing: the changes before it are written
and the one it stopped at may be (its record says `unsure`), and `revert` puts back what the
ledger holds. A thread whose affinity cannot be read counts as a candidate of the
housekeeping rule for a `SetPolicy` too. The ledger's tool is `apply`: it is a revert
file kept until `revert <ledger directory or its plan.json> [--force]` or
`probe restore <id>` asks for it, so `stale-probe` and the next probe leave it
alone and `probe restore --all` does not take it. While it is not reverted,
every subcommand emits the Info finding `applied-changes`, the counterpart of
`stale-probe`: the changes are runtime state and end with a reboot as the
ledger, which lives under `/run`, does; nothing persists beyond that. A change is written back
only while the knob holds what `apply` left; a nice value cannot be lowered
again by an account without `CAP_SYS_NICE`, which the restore reports as
failed.

**Not built.** The re-measurement for the same window and the before / after
per finding as measurements: a report does not carry the arguments of the run
that wrote it (the window, the interface), and `apply` records only the value
of each changed knob before and after.

## Phases

1. `p-roc` extracted from p-usher (see Shared base); p-usher depends on it.
2. Static observe subcommands: `procs`, `sched`, `irq`, `cmdline`, `nic`
   (+ `--delta`), `serial`, `clock`, `lastboot`, `hung`; the JSON conventions;
   `analyze --static`, including the kernel-bypass detection.
3. Tracing and packets: `wake`, `cycle`, traced `analyze` (A1-A8).
4. Probes: `probe jitter` (built, with the ledger: lock, restore of stale ledgers, signals and the cap, `probe status`, `probe restore`); `probe nic-sweep` (built, with its writes checked against fakes only: see the SPEC of the probe).
5. `apply` / `revert` (built, without the re-measurement).

## Porting source

The observe and probe subcommands replace the `rt` verbs of an existing
site diagnostics framework (TUM AIDX lab, `tum-provisioning`,
`roles/diag_tools/files/verbs/rt/*`, Python). They are the reference for
behaviour and heuristics (micro-sleep poller detection in `sched`, the
filter and disabled-detector report in `lastboot`, the guards of `jitter`,
the matrix and restore logic of `nic-sweep`, the frame decoding of `ecat`,
the probes of `wake`, the ledger and guards in `lib/aidxdiag.py`; `hung`
from `verbs/nfs-client/hung`, widened from NFS to every D-state wait). Port the
behaviour, not the framework: no policy file of that framework, no
allow-lists, no host gating, no arming file, no dispatcher; site values
become config keys above. Not ported: the expected IRQ mask read from
`rt-irq-affinity.sh` (now `[irq] expected`), the DCV seat owner check (now
`guard_paths`), the dead-man timer (see Ledger). The notes that carry site
anecdotes become neutral recommendations.

## Shared base: p-roc

Procfs and sysfs readers, `CpuSet`, isolation sources, the thread table,
fd and socket tables, IRQs, PCI binding, fieldbus evidence, the writers,
`Change` and the probe ledger live in p-roc (`crates/p-roc/SPEC.md`).
p-roc is extracted from p-usher first; p-rover adds what it needs there as
its phases reach it. Specific to p-rover and kept here: the collectors and
analyses, the BPF programs, the protocol decoders, the rule engine, the
cmdline replay of the bootloader config, the cyclictest parser. Isolation
for p-rover is `sysfs_isolated` ∪ `nohz_full`. `apply` reads p-usher's
allowed set through p-roc, from p-usher's status file when present and
well-formed, else from `/etc/p-usher.toml`.

## Tests

- Static collectors against fixture `/proc` and `/sys` trees, per subcommand.
- A1/A6 on synthetic event streams (cyclic, jittery, busy, hollow-spin,
  event-driven).
- Decoders on captured frames (pcap fixtures); flow statistics on a
  synthetic cyclic UDP stream without a decoder; kernel-bypass detection on
  a fixture `/sys/bus/pci` tree.
- Rule engine: table tests from data model to findings and changes.
- JSON output: snapshot tests of the schema of every subcommand.
- Probes: guard and limit refusals, including a `nic-sweep` pre-flight
  that sees no frame (a sweep's change is on disk before it is written and put back on every way
  out: end, failed load, signal, panic; a ring that cannot be put back is a finding and `probe
  restore` retries it; IRQs are read again after a ring change); restore on normal exit, error, SIGINT/SIGTERM and the
  cap against a fake knob backend; a stale ledger restored by the next
  probe, listed by `probe status`, applied by `probe restore`; the
  post-restore diff.
- Integration test (root and BPF gated): a FIFO thread with a 1 ms
  `clock_nanosleep` loop and a packet socket on a veth pair.

## Open decisions

- **Link layer of the site's master.** Proprietary; whether it sits on a
  raw socket or bypasses the kernel (see Kernel-bypass masters) is to be
  checked on a host. It decides whether A4–A6 and `cycle` apply there or
  the report stops at A1–A3 and A7–A8.

## Resolved

- **Knobs of `probe nic-sweep`** (decided 2026-12-17, the operator's answer c): ring size, rx
  coalescing and the admin state are written through the ioctls `SIOCETHTOOL` and
  `SIOCSIFFLAGS` over `libc`, as the `Change` variants `SetRing`, `SetCoalesce` and
  `SetLinkUp` of p-roc; no fetch. `doc/adr/nic-sweep-writes-its-knobs-through-the-ethtool-ioctl.md`.

- **BPF toolchain** (decided 2026-11-11): aya in userspace (pure Rust, does
  the CO-RE relocations itself); the BPF objects built by the maintainer
  with `bpf-linker` in a `cargo xtask` step, committed and shipped in the
  crate, CI checking that object and source agree; tracing behind a Cargo
  feature so a build without it still has every static subcommand. So
  `cargo install` needs neither clang nor `bpf-linker`.

- **BTF on the target kernel** (Ubuntu realtime, checked 2026-10-29): present
  and usable. A bpftrace probe dereferencing `struct sk_buff` via BTF on
  `net:net_dev_xmit`, plus `netif_receive_skb` and `sched_switch` with maps,
  loads and runs under PREEMPT_RT and sees the EtherCAT frames (`0x88A4`).
  So eBPF with CO-RE is the primary backend; the tracefs fallback only needs
  to cover the scheduler analyses (A1, A2) for kernels without BTF.
