---
id: the-gdbserver-preset-opens-no-port-other-accounts-reach
title: The gdbserver preset opens no port that other accounts of the host reach
date: 2026-12-17
status: proposed
---
# The gdbserver preset opens no port that other accounts of the host reach

## Context

The debug presets come from labcommander (SPEC, Debug wrappers). The preset
`gdbserver` puts `/usr/bin/gdbserver 127.0.0.1:2345` in front of a unit's
command. gdbserver then waits, the program stopped at its entry, for the
first connection on that port, and serves it without authentication. A
connected gdb writes the process's memory and registers, so it runs code as
the person, and it reads files as the person by the remote protocol's file
transfer.

p-layer is one daemon for a host of many users. Every account of the host,
and every process in its network namespace, reaches a loopback port: there
is no peer uid on TCP. The SPEC already draws that boundary for the daemon:
a forwarded port is open to every account, so it shows and changes nothing.
The gdbserver preset hands the person's account to whoever connects first.

Debian 13's gdbserver (16.3) listens on a TCP port, a tty or its standard
streams; it cannot listen on a Unix socket (measured: `unix::PATH` is refused
as a host name, a bare path is opened as a tty). gdb itself connects to a
Unix socket since 8.3.

Options weighed:

- **Out of the presets, a site adds it back.** A site whose hosts have one
  trusted account adds a `[[debug_wrapper]]` with the id `gdbserver`.
  Protects every shared host at once and leaves the judgement of who trusts
  whom to the site. Costs one line of code and the SPEC and README lines; on
  a shared host the person debugs by hand over ssh with no listener
  (`target remote | ssh host gdbserver - <program>`, outside the unit), or
  attaches where `kernel.yama.ptrace_scope` allows it.
- **A relay of p-layer's own.** A preset `player gdb-relay {out} --`
  listens on a Unix socket in `$XDG_RUNTIME_DIR/p-layer` (below the
  person's 0700 directory), accepts one connection and runs
  `gdbserver - <command>` on it. Only the person's uid reaches it. From
  another machine the person forwards that socket instead of the port
  (`ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:2345:<socket> host`), the
  same step as today. Costs a subcommand and its test; under gdbserver's
  stdio mode the program's standard streams are redirected, so its output
  does not reach the journal the usual way.
- **The port kept, the risk named before the act.** Costs nothing; protects
  nothing on a shared host, and asks the person a question about other
  accounts that they often cannot answer.
- `--once` alone, or a random port: close the reconnect, or slow a scan by
  seconds; the race before the person connects stays.

## Decision

The built-in presets open no listener that an account other than the
person's reaches. `gdbserver` leaves the presets; a site adds it as a
`[[debug_wrapper]]` entry where its accounts trust each other, with
`--once` in the example of the configuration. The relay is built when a
person needs start under gdb on a shared host, as its own work.

## Consequences

- On a shared host `player debug <unit> gdbserver` is refused
  `wrapper_unknown` unless the site configured it.
- A drop-in written by an earlier version names `gdbserver`; `--clear`
  still removes it, as it removes any drop-in `player` wrote.
- The SPEC lines on the presets and the loopback bind, the README's list of
  presets and the `--help` text of `player debug` change with the code.
- The person's own forwarded port on their machine stays open to every
  account there, as it is for pages; no option here changes that.
- heaptrack's own launcher makes its FIFO at a predictable name in the
  shared `/tmp`; that is not decided here.
- Not verified: the connect from a second account of a host (reasoned from
  TCP on loopback and gdbserver's help); later gdbserver releases than 16.3;
  Debian 13's default `ptrace_scope`.
