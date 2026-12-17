---
id: nic-sweep-writes-its-knobs-through-the-ethtool-ioctl
title: probe nic-sweep writes ring, coalescing and link admin state through the ethtool ioctl, as Change variants of p-roc
date: 2026-12-17
status: accepted
---
# probe nic-sweep writes ring, coalescing and link admin state through the ethtool ioctl, as Change variants of p-roc

Accepted on 2026-12-17 by the operator, answer c: "nic-sweep writes ring size, rx
coalescing and the link state through the ioctls SIOCETHTOOL and SIOCSIFFLAGS
over libc 0.2.191 (already in Cargo.lock), with the three new variants in p-roc
(SetRing, SetCoalesce, SetLinkUp); no fetch."

## Context

`probe nic-sweep` (`crates/p-rover/SPEC.md`, Probe) changes, per cell of its
matrix, the ring size and the rx coalescing of the receiver, the affinity of
its IRQ, and brings the pair up when it is down; its Restores column names
ring, coalescing, IRQ affinity, link admin state (`IFF_UP`) and the children.
Every change goes through the probe ledger: a value entry is a p-roc `Change`
with `from` and `to`, written and fsynced before the knob changes, restored
last to first, written back only while the live value is the one the probe
left, and a value counts as restored when it reads back as recorded.

Of these knobs only IRQ affinity has a `Change` variant and a `Knobs` method.
p-roc's SPEC had an `Ethtool { ifname, setting, from, to }` variant behind a
feature `ethtool`, "because it needs netlink"; it was removed on 2026-11-26
(commit 416862f, "no Ethtool"), and no netlink crate is in `Cargo.lock`.
p-rover reads ring and coalescing through the `ethtool` binary, from fixed
directories (`crates/p-rover/src/runner.rs`), and its SPEC already says "an
ioctl or netlink transport may replace it behind the same trait" and
"everything else native: procfs, sysfs, ethtool over netlink, BPF,
`AF_PACKET`" (Requirements).

The same knobs are the changes three rules of p-rover name: `coalescing-on`,
`multi-queue` (channels) and `eee-on` still say `Ethtool` in the rule table,
a variant p-roc no longer has.

### Options

#### A. The `ethtool` binary (and `ip` for the admin state)

Writes `ethtool -G <if> rx N tx N`, `ethtool -C <if> rx-usecs N`, reads back
with `ethtool --json -g/-c`; the admin state needs `ip link set` or an ioctl
anyway, for `ethtool` does not set it.

- Fetch: none on the host beyond `ethtool` and iproute2.
- Protects: one reference implementation for reads and writes.
- Costs: a write's errno is lost in an exit code and a message, so `Applied`
  cannot tell `Refused` from `Failed` honestly; the read-back is parsed text
  whose layout is not yet checked against a real host (`ethtool_cli.rs` says
  so), so a value put back correctly can fail to read as restored and keep
  the ledger stale; each write is a process start with a timeout, also on the
  restore path after a signal; a second program for the admin state.

#### B. ethtool netlink through a crate

`ETHTOOL_MSG_RINGS_SET`, `ETHTOOL_MSG_COALESCE_SET`, and `RTM_NEWLINK` for
`IFF_UP`, through a netlink crate.

- Fetch: a netlink crate and its dependencies, the operator's. Not named here
  by version: the guest holds no copy of any netlink crate (searched the cargo
  registry), so which version builds with rustc 1.97 and supports the set
  messages was not checked. Writing the generic netlink messages by hand on
  `libc` sockets is the variant without a fetch, at a few hundred lines.
- Protects: one attribute per write (only `rx-usecs`), the kernel's extended
  error text.
- Costs: a fetch and its review, or the hand-written netlink code; nothing
  the sweep varies needs a netlink-only field.

#### C. The ethtool ioctl and `SIOCSIFFLAGS` through `libc` (recommended)

`SIOCETHTOOL` with `ETHTOOL_GRINGPARAM`/`ETHTOOL_SRINGPARAM` and
`ETHTOOL_GCOALESCE`/`ETHTOOL_SCOALESCE` (read, change the fields the sweep
varies, write the struct back, read again), `SIOCGIFFLAGS`/`SIOCSIFFLAGS` for
`IFF_UP`. `libc` 0.2.191, already in `Cargo.lock`, has `SIOCETHTOOL`,
`SIOCGIFFLAGS` and `SIOCSIFFLAGS`; the two `ethtool_*` structs are defined in
p-roc by hand (`repr(C)`, fixed kernel UAPI).

- Fetch: none.
- Protects: an exact errno for `Applied::Refused` and `Failed`, a read-back
  that is a number, no process on the restore path, no new dependency; the
  same transport serves channels and EEE (`ETHTOOL_SCHANNELS`,
  `ETHTOOL_SEEE`) when the three rules get their changes.
- Costs: a write is read-modify-write of the whole struct, so a field another
  writer changes between the read and the write is overwritten (the probe
  holds its lock and its guards; another tool on the pair is the remaining
  case); about a hundred lines of unsafe ioctl code in p-roc's Linux writers.
  Not verified here: that the kernel's ioctl path keeps the netlink-only ring
  fields (`rx_buf_len`, `cqe_size`, `tcp-data-split`) by reading them before
  the write, as recent kernels do.

#### What every option can leave behind on a failed restore

The transport does not change what the driver does:

- A ring change makes many drivers reset the device: the link goes down and
  up, counters may restart, and IRQ vectors may be freed and allocated again,
  so an IRQ affinity recorded before can be back at its default or under
  another number. Putting a large ring back can fail with `ENOMEM` when the
  DMA memory is fragmented: the receiver then stays at the small ring, the
  ledger stays unrestored, `stale-probe` shows it and `probe restore` tries
  again.
- A link left down cuts the pair until it is restored; the pair is the
  configured test pair, not a fieldbus interface (the guards refuse one).
- Coalescing has no side effect beyond the value.

## Decision

Option C.

- p-roc's `Change` gets three variants, without a feature (only `libc`):
  `SetRing { ifname, ifindex, from: (u32, u32), to: (u32, u32) }` (rx, tx
  pending), `SetCoalesce { ifname, ifindex, from: u32, to: u32 }` (rx-usecs),
  `SetLinkUp { ifname, ifindex, from: bool, to: bool }`, with `Knobs` methods
  for each and the fake. The ifindex is recorded so that a restore finds the
  interface renamed or replaced as `Gone`, not as another device.
- The fixed side-effect text per variant: for `SetRing` the device may have
  reset (link down and up, counters restarted, IRQ vectors reallocated); for
  `SetLinkUp` the peer saw the carrier go.
- Inside a cell the sweep sets the ring first, then reads the receiver's IRQs
  again, then sets IRQ affinity and coalescing; a ring change is never
  followed by an affinity change recorded against an IRQ number read before
  it.
- An older p-rover that reads a ledger with these kinds keeps it unrestored
  (the existing rule for an unknown kind), which is the safe side.
- The reads stay on the binary; nothing requires the binary for a write.

## Consequences

- No fetch. The probe still needs `CAP_NET_ADMIN` for the writes, a raw
  packet socket (`CAP_NET_RAW`) for its frames, and a cabled pair; the agent
  guest has none of them, so the sweep runs for real only in the operator's
  hand check on such a host.
- The rule table's `Ethtool` for `coalescing-on`, `multi-queue` and `eee-on`
  is to be corrected: `coalescing-on` names `SetCoalesce`; channels and EEE
  are named "not built" until variants of their own follow on this transport.
- This puts knob variants back into p-roc's `Change`, which the operator took
  out on 2026-11-26 for the netlink they needed; option C needs no netlink.
