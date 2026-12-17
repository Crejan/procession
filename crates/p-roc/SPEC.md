# p-roc - specification

The shared library of procession: reads, and where asked writes, what the
kernel exposes about CPUs, threads, IRQs, sockets and devices. No daemon, no
CLI, no policy. The name reads as `/proc`.

License: MIT OR Apache-2.0. Distribution: crates.io, as a dependency of
`p-usher`, `p-rover`, `p-layer` and `p-lumber`.

## Problem

The three tools read the same files. Today they do it three times: p-usher's
`procfs` and `cpuset`, clockwork's `readers` and `writers`, the Python
`aidxdiag` helpers that p-rover ports, labcommander's process and scheduler
adapters. Each copy parses `stat`, cpulists and `/proc/interrupts` a little
differently, and each has its own idea of which CPUs are isolated.

## Scope

- Synchronous. No async runtime; a caller that has one wraps calls in
  `spawn_blocking`.
- Rooted: every reader works on a `Root { proc, sys, dev }`, default `/proc`,
  `/sys`, `/dev`, so tests run on fixture trees on any OS. Writers are Linux
  only and behind a trait, so callers can test against a fake.
- Partial results instead of failure: a scan returns what it read plus a
  list of `Unreadable { source, reason }` (permission, missing file,
  missing kernel option). A task that exits mid-scan (`ENOENT`, `ESRCH`) is
  skipped silently.
- Typed errors (`thiserror`) in the public API, no `anyhow`.
- Dependencies kept small: `libc`, `serde`, `thiserror`, `regex` (for
  `describe`). No `procfs` crate: the parsers are short, and owning them
  keeps the fixture tests honest.
- No policy: p-roc says which CPUs the kernel calls isolated; whether a
  thread may run there is decided by the tool.

## Modules

| Module | Contents | Source |
|---|---|---|
| `cpuset` | `CpuSet`: list format (`0-3,8`) and hex masks (`smp_affinity`, comma-separated 32-bit groups) in both directions, set algebra, ranges out, upper bound against `0-4294967295` | p-usher `cpuset`, aidxdiag `mask_to_cpus` |
| `cpus` | online, possible; `Isolation { sysfs_isolated, isolcpus, nohz_full, rcu_nocbs, irqaffinity }` from sysfs and the cmdline (flag tokens such as `managed_irq`, `domain` skipped); topology: packages, cores, SMT siblings, NUMA nodes | p-usher `procfs`, clockwork `topology`, aidxdiag `isolation_from` |
| `host` | load average and run queue (`/proc/loadavg`), CPU time per CPU (`/proc/stat`) and busy share from two readings, RT throttling (`sched_rt_runtime_us`, `sched_rt_period_us`) | written for p-layer |
| `cmdline` | tokens, key/value view, the RT-relevant key set | clockwork `cmdline`, aidx `rt cmdline` |
| `task` | the thread table: `stat`, `status`, `sched`, `schedstat`, `syscall`, `comm`, `cmdline`, `exe`; `Policy` (other, batch, idle, fifo, rr, deadline), RT priority, nice, last CPU, allowed set, voluntary and involuntary switches, minor and major faults, utime and stime, kthread flag, uid, gid, groups; `ThreadKind` (user, kernel, kworker, irq, softirq, ksoftirqd, rcu, migration); filtered scans (RT only reads `status` only for RT tasks, as p-usher does today); two snapshots → rates (CPU %, switches/s, migrations/s) | p-usher `procfs`, clockwork `threads`, `cpu_usage` |
| `fd` | fd table of a process: socket inodes, device paths (`/dev/vfio/*`, `/dev/uio*`, other char devices) | p-rover |
| `net` | `/proc/net/{packet,udp,udp6,tcp,tcp6,xdp}` by inode, ifindex map, interfaces with driver, PCI address, MSI IRQs | aidxdiag `packet_sockets`, `ifindex_map` |
| `irq` | `/proc/interrupts` (per-CPU counts, chip, name, devices, the named rows `LOC`, `CAL`, `RES`, `TLB`), `/proc/irq/<n>/{smp,effective}_affinity_list`, IRQ thread by comm `irq/<n>-<name>` | clockwork `irqs`, aidx `rt irq` |
| `pci` | network-class devices, bound driver, kernel bypass (`vfio-pci`, `uio_pci_generic`, `igb_uio`) | p-rover |
| `fieldbus` | interfaces matching configured globs; evidence that a fieldbus master runs (packet sockets by ethertype, sockets on fieldbus interfaces, `ec_master`/`ec_generic`, kernel-bypass binding) | aidxdiag `fieldbus_evidence` |
| `sys` | writers: thread affinity, scheduler policy and priority, nice, IRQ affinity, `mlockall`, `gettid`, and an interface's ring, rx coalescing and admin state; behind `trait Knobs` with a fake for tests |
| `ifctl` | the interface knobs through the ioctls `SIOCETHTOOL` (`ETHTOOL_GRINGPARAM`/`SRINGPARAM`, `GCOALESCE`/`SCOALESCE`), `SIOCGIFFLAGS`/`SIOCSIFFLAGS` (`IFF_UP`) and `SIOCGIFINDEX`, over `libc`; the two ethtool structs are defined by hand (`repr(C)`), the unsafe code of the crate for them lives in this one module, each block with its safety comment; no package beyond `libc`, no netlink | the nic-sweep probe of p-rover | p-usher `sys`, clockwork `writers` |
| `change` | `Change` (below), apply with a check of `from` against the live value, revert; `Ledger`: the on-disk record of entries, each a value (a `Change`, the value read back after it was applied, the start time of a thread it names) or a child (pid, start time), with a state per entry, fsynced before each change, and the id of the boot it was written in (a ledger of another boot is gone: nothing is written back); the lock file is mode 0600 and the ledger directory is checked before the lock is taken; restored children first, then values last to first, every entry also when a write of the ledger fails; a value never completed is written back only over the one it asked for | p-rover spec, aidxdiag `Probe` |
| `describe` | one-line explanations and documentation links for thread comms, IRQ names and kernel parameters, so a report and a web page say the same | clockwork `descriptions` |
| `stats` | percentiles, log2 histograms | p-rover, clockwork |
| `usher` | p-usher's allowed set A and mode: from p-usher's status file `/run/p-usher/state.json` when present and well-formed, also when a stopped daemon left it behind (no staleness test), else, when it is absent or faulty, as p-usher computes them from `/etc/p-usher.toml` (`allowed_cpus`, else `sysfs_isolated`; the keys read by the caller through `p_ermit::settings` into `usher::Keys`, other keys ignored), the online part of it; beside it the source | p-usher config, status file |

Not in p-roc: the decision logic of p-usher, the analyses and rules of
p-rover, systemd and the web server of p-layer, the cyclictest parser (only
p-rover uses it).

### Change

```rust
enum Change {                  // each carries the value it replaces
    SetAffinity { tid, from: CpuSet, to: CpuSet },
    SetPolicy { tid, from: (Policy, u8), to: (Policy, u8) },
    SetNice { tid, from: i8, to: i8 },
    SetIrqAffinity { irq, from: CpuSet, to: CpuSet },
    SetIrqThreadPriority { irq, tid, from: u8, to: u8 },   // SCHED_FIFO; live and from read as `fifo 50`
    SetRing { ifname, ifindex, from: (u32, u32), to: (u32, u32) },   // rx and tx ring size
    SetCoalesce { ifname, ifindex, from: u32, to: u32 },             // rx-usecs
    SetLinkUp { ifname, ifindex, from: bool, to: bool },             // IFF_UP, not the carrier
}

enum Applied {
    Done { read_back: String },   // the value read after the write
    Skipped { live: String },     // not written: live != from
    Gone,                         // not written: no such thread or IRQ
    Refused { errno: i32 },       // not written: the kernel refused the write
    Failed { errno: i32 },        // a read failed, before or after a write
}

impl Change {
    fn apply(&self, k: &mut dyn Knobs) -> Applied;            // Skipped when live != from
    fn apply_unchecked(&self, k: &mut dyn Knobs) -> Applied;  // writes `to` whatever is live
    fn live(&self, k: &mut dyn Knobs) -> io::Result<String>;  // the live value as text
    fn from_text(&self) -> String;                            // `from` in the same text form
    fn revert(&self) -> Change;                               // from and to swapped
}
```

`apply` returns the value read back after the write, as text (a CPU list,
`fifo 50`, a nice value, a priority); where the system cuts the value down
it differs from `to`, and a later check compares against it.
`revert().apply(k)` therefore skips after such a write; undo compares
`live` against the read-back and then uses `revert().apply_unchecked(k)`.

A `SetPolicy` keeps the `SCHED_RESET_ON_FORK` flag the thread carries.

The three interface variants carry the interface's index as well as its name. Every read and write
first compares the live index of the name with the recorded one: an interface that was replaced
since (another index) or removed is `Gone`, never another device. Their text forms are `rx 512 tx 512`,
a number of microseconds, and `up` or `down`. A write is a read-modify-write of the whole ioctl
struct: the fields the change does not name keep the value the read returned, so a field another
writer changes between the read and the write is overwritten. The kernel's errno is kept as it came
(`EPERM` without `CAP_NET_ADMIN`, `EINVAL` beyond the driver's maximum, `ENOMEM` for a ring that
does not fit, `EOPNOTSUPP` for a driver without the setting); a missing interface is `Gone`. A
`SetRing` has the side effect that the device may have reset (the link went down and up, counters
restarted, IRQ vectors allocated again with another affinity or number), a `SetLinkUp` that the peer
saw the carrier go; a `SetCoalesce` has none beyond the value. A ring is not put back by writing the
old value: the device may refuse it (`ENOMEM`), which is a failed entry.

`SetIrqThreadPriority` is compared as policy and priority, not as the priority alone: a thread that is
not `SCHED_FIFO` is not the one it changes, and `from` is a FIFO priority (1 to 99), the only value the
revert can write. `Knobs::comm` (default `Unsupported`) reads a thread's name for the caller that
checks it is the thread of its IRQ; `host::boot_time` reads `btime` of `/proc/stat`.

Built: these three variants, `Knobs` methods for them (default `Unsupported`, so a `Knobs` of
another crate still builds), `SystemKnobs` over `ifctl`, `FakeKnobs` with `FakeIface`. Not built:
channels (`ETHTOOL_SCHANNELS`) and EEE (`ETHTOOL_SEEE`), which the `multi-queue` and `eee-on` rules
name; the same transport serves them when they get variants. The write ioctls are checked only
against the fake: the guest has no `CAP_NET_ADMIN`; the read ioctls ran for real on the guest's
interfaces (index and admin state of `lo`, `EOPNOTSUPP` for the ring of `lo` and of the guest's
veth). A write on a host with a driver is the operator's check at the release candidate.

### Isolation

p-roc reports every source; it does not merge them silently. Each tool's
spec says which it uses:

- p-usher: `sysfs_isolated` (unchanged), configurable.
- p-rover: `sysfs_isolated` ∪ `nohz_full`, and the difference between live
  and declared (`isolation-drift`).
- p-layer: shows all sources; tuning checks against p-usher's allowed set.

## Users

| Module | p-usher | p-rover | p-layer |
|---|---|---|---|
| `cpuset`, `cpus`, `task`, `sys`, `change` | ✓ | ✓ | ✓ |
| `cmdline`, `irq`, `describe`, `stats` | watchdog | ✓ | ✓ |
| `fd`, `net`, `pci`, `fieldbus` | | ✓ | ✓ |

p-lumber uses `cpuset`, `sys`, `stats` and `usher` (the reader for
p-usher's allowed set); it builds on macOS, so these modules must compile there (writers
return `Unsupported`).

## Host strings: bytes, not text

The kernel gives bytes (`comm`, command lines, link targets, file names), so
every reader here reads files and names with `p_roc::text` (`read_to_string`,
`from_os`, `entry_name`, `from_bytes`), which never fails on bytes that are not
UTF-8 and never confuses two different byte strings. The **internal form**:
UTF-8 text is itself; an invalid byte is U+10FFFF followed by U+10F700 plus
the byte; a genuine U+10FFFF is doubled. `p_roc::text::to_bytes` reverses it
exactly. A string in this form is for logic and for carrying only: **it must
never be written anywhere (log, terminal, JSON, mail, metrics file) except
through `p_ermit::text`**, as `escape_bytes` or `escape_bytes_clipped` applied
to `to_bytes(s)`. `prover` does this in `sanitize`, p-usher in `p_usher::text::clean`.

## Extraction from p-usher

1. Move `cpuset`, `procfs` (as `task` and `cpus`), `model::{Policy,
   ThreadInfo}` and `sys` into p-roc; p-usher keeps `decide`, `engine`,
   `config`, `notify`, `throttle`, `accounts`, `log`.
2. p-usher's fixture tests for parsing move with the code. p-usher's own
   tests must pass with only their imports changed.
3. Merge clockwork's readers into the same types (its `ThreadInfo`,
   `SchedPolicy`, `ThreadType`, `CpuTopology`, `IrqInfo`); clockwork's
   `parse_cpu_list` and p-usher's `CpuSet::parse_list` become one.
4. Add the modules p-rover needs as p-rover's phases reach them.

## Versioning

0.x until all three binaries use it; semver after. The binaries depend on an
exact minor version and are released from the same workspace.

## Tests

- Every reader against fixture trees, including kernels without
  `CONFIG_SCHED_DEBUG` (no `sched` file) and without BTF.
- `CpuSet`: list and mask round trips, malformed input, bounds.
- The ethtool structs against the kernel's header (size and member offsets, command numbers), and the read ioctls on the loopback interface.
- `Change::apply` against the fake `Knobs`: done, skipped on a moved value,
  gone, failed; revert restores; the ledger survives a simulated crash
  between record and change.
- `describe`: every pattern compiles; known comms and IRQ names resolve.
