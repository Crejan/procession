---
id: pact-signs-calls-and-plans-in-process
title: pact signs calls and plans in process, Ed25519 only, each in its own namespace, specified by equality with ssh-keygen
date: 2026-12-02
status: proposed
supersedes: pact-signs-calls-in-process
---

# pact signs calls and plans in process, Ed25519 only, each in its own namespace, specified by equality with ssh-keygen

## Context

`pact` holds the agent's key in the sandbox and signs every call
(`doc/approvals.md`, section 10). Everything else in `p-act` writes and checks
SSHSIG through `ssh-keygen`. For `pact` that would mean a key file on disk or
an SSH agent socket in the sandbox, both of which put the key where the model
may reach it. The alternatives were `ssh-keygen -Y sign` over a key file, and
signing through a private SSH agent socket (untested).

A plan ([`a-plan-is-exact-calls-approved-once`](../../../doc/adr/a-plan-is-exact-calls-approved-once.md);
not built) is signed by the agent's key too, in the namespace
`plan-v1@procession`, and pact is the one that signs it, from a tool of its own.
The accepted ADR says the signer writes only `call-v1@procession` and takes a
`Call`; that sentence is false once pact signs a plan.

## Decision

`pact` signs in process with `ring`, under three limits:

- The agent's key is Ed25519, always. `pact` refuses any other type, and the
  library's call verifiers refuse an agent certificate that certifies another
  type (`SignError::AgentKeyNotEd25519`).
- `pact`'s signer (`p_act::pact::sshsig::CallSigner`, behind the cargo feature
  `pact`) writes two namespaces and no other: `call-v1@procession` and
  `plan-v1@procession`. It has one public function for each, and the first
  takes a `Call`, the second a `Plan`; neither takes bytes. The form of an
  SSHSIG is written in one place, `p_act::sshsig`, which a key holder that signs
  bytes uses too; signing with a key file stays with `ssh-keygen`.
- Its specification is a test: for the same key, certificate and message, in
  either namespace, its armoured output is byte for byte what
  `ssh-keygen -Y sign` writes (Ed25519 is deterministic), and
  `ssh-keygen -Y verify` accepts it.

For a plan, pact signs only what it composed from its own tool: every step is
checked as a tool call is checked, no bound lies above `internal`,
`recoverable`, `brief`, and the plan's limits hold, before anything is signed.
A plan that breaks a rule is an MCP error and nothing is signed.

## Consequences

- The key lives in `pact`'s memory only; no key file and no agent socket in the
  sandbox.
- SSHSIG is written by `ssh-keygen` and by `p_act::sshsig`. The equality test is
  what keeps the second one honest; a change to it that breaks equality is a
  fault in the change.
- An agent key of another type (P-256) is refused everywhere, also by the
  verifiers that p-age, p-ledge and p-robe use.
- `pact` cannot be asked to sign an approval, a clearance or a plan's approval:
  the namespaces are fixed in code, and a plan is signed only from `pact`'s own
  tool, never from bytes the model supplies.
- pact keeps nothing of a plan it signed: the approved plan lives in pledge.
