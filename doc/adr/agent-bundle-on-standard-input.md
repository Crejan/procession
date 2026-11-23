---
id: agent-bundle-on-standard-input
title: The agent's bundle is one configuration line, the key block and the certificate line, on standard input
date: 2026-11-11
status: proposed
---

# The agent's bundle is one configuration line, the key block and the certificate line, on standard input

## Context

pledge makes the agent's key and certificate and hands them over once; `pact`
in the sandbox needs them together with its configuration (the services it may
talk to, the deadline setting, the TLS root). `doc/approvals.md` section 10
decides that key and certificate reach a sandbox on another host over the SSH
connection the person starts it through, on standard input. Two shapes were
presented: a single JSON document holding everything (option A), or a
configuration line followed by the key and the certificate as the files
`ssh-keygen` writes (option B). The p-ledge review preferred B: the
configuration line can be logged and checked without the key, and a person can
build a bundle with `cat`.

## Decision

Option B. The bundle is exactly, in this order and with `\n` line ends only:

1. one line: the configuration as one JSON object with `v`;
2. the agent's key as an unmodified, unencrypted OpenSSH private key block;
3. the certificate as one `-cert.pub` line, ending in exactly one `\n`, with
   nothing after it.

The whole is bounded (`p_act::limits::MAX_BUNDLE_BYTES`); unknown members are
refused. The floor on a call's wait is not a member: it is a command-line option
of `pact`, for tests. The parser and the writer are one implementation
(`p_act::pact::bundle`): pledge writes with `Bundle::write`, which reads back
what it wrote, and a service URL is checked by the one function
`p_act::url_rule::check_url` on both sides.

## Consequences

- pledge never hands out a bundle `pact` would refuse, and the format cannot
  drift between the two crates.
- The bundle is under no signature (`doc/approval-formats.md`, section 5): whoever
  can alter it holds the key beside it.
- A partial write can leak the key without a usable bundle, so the bundle is
  composed whole in one buffer before any of it is written.
- A production bundle cannot shorten the wait floor by accident.
