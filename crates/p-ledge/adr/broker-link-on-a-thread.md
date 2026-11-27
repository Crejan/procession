---
id: broker-link-on-a-thread
title: pledge serve keeps its broker connection on one thread with blocking rustls, without an async runtime
date: 2026-11-18
status: accepted
---

# pledge serve keeps its broker connection on one thread with blocking rustls, without an async runtime

## Context

In stage 2 `pledge serve` holds one TLS 1.3 connection to the broker
(`SPEC.md` section 4, "The broker"; `doc/approval-connections.md` section 5).
The reader process that runs it holds no key of the person, but it does hold an
agent's private key for a moment while issuing a delegation. Every dependency
in that process is code near that key. The broker side (p-age) uses tokio; the
alternative for pledge was the same runtime.

## Decision

- One link thread owns the TLS stream (`rustls`, `ring`, TLS 1.3 only, over a
  blocking stream with a read timeout) and the line buffer. On a short tick it
  writes what an outgoing channel holds, reads with the tick as timeout, and
  handles every complete line. No other thread touches the stream: request
  threads and control commands put messages on the channel.
- A supervisor around it makes the connection again with a growing, jittered
  delay; every connection signs in anew.
- The session (sign-in, standing, registration, withdrawal, requests, ping) is
  a state machine over p-act's messages, independent of the transport, so that
  it is tested without sockets and again over real TLS.
- The sign-in has no TLS client key: the connection key in the key holder signs
  the connection document, and the reader armours the signature itself.
- pledge uses the blocking rustls client of `p_act::broker_tls`, which the
  services in the broker form use too; p-age's code lives beside tokio.

## Consequences

- No runtime and its dependencies in the process that briefly holds an agent's
  key; the cost is that an answer waits at most one tick before it is written.
- Should a runtime be wanted later, only the link thread changes; the session
  logic does not.
- pledge and the services share one TLS client configuration
  (`p_act::broker_tls::client_config`); the one in p-age
  (`tls::client_config`) serves tests.
- The link is generic over the stream, so the tests run it over Unix sockets;
  the TCP connect, name resolution and a real network's timeouts are not
  exercised by them.
