<!-- Machine-written by `docslint generate`. Edit what it is derived from, never this file. -->

# ADR index

One file per decision in each ADR home (`doc/adr/`, `crates/*/adr/`),
named by its slug, which no other ADR uses; a reference is
the bare slug. Oldest first. An ADR is a draft while
its status is `proposed`; once accepted it is immutable, and a change is
a new ADR that names the old one under `supersedes`.

| Home | ADR | Date | Title | Status | Supersedes | Superseded by |
|---|---|---|---|---|---|---|
| `doc/adr` | [`agent-bundle-on-standard-input`](../adr/agent-bundle-on-standard-input.md) | 2026-11-11 | The agent's bundle is one configuration line, the key block and the certificate line, on standard input | proposed | - | - |
| `doc/adr` | [`agent-learns-a-coarse-outcome`](../adr/agent-learns-a-coarse-outcome.md) | 2026-11-11 | An agent learns a coarse closed outcome and no progress of its request | proposed | - | - |
| `crates/p-robe/adr` | [`dispatcher-rerates-within-the-approved-rating`](../../crates/p-robe/adr/dispatcher-rerates-within-the-approved-rating.md) | 2026-11-11 | The dispatcher rates a call again and refuses above the approved rating | proposed | - | - |
| `crates/p-act/adr` | [`pact-signs-calls-in-process`](../../crates/p-act/adr/pact-signs-calls-in-process.md) | 2026-11-11 | pact signs calls in process, Ed25519 only, specified by equality with ssh-keygen | proposed | - | - |
| `crates/p-robe/adr` | [`rate-by-parameter-rules-in-the-verb-table`](../../crates/p-robe/adr/rate-by-parameter-rules-in-the-verb-table.md) | 2026-11-11 | A call is rated lower only by typed parameter rules in the verb table | proposed | - | - |
| `doc/adr` | [`signed-call-rides-in-the-mcp-tool-call`](../adr/signed-call-rides-in-the-mcp-tool-call.md) | 2026-11-11 | The signed call rides in the MCP tool call, and the service acts only on it | proposed | - | - |
| `doc/adr` | [`https-client-on-ureq`](../adr/https-client-on-ureq.md) | 2026-11-18 | The one https client is ureq 3, blocking, pinned to an exact version and disarmed | proposed | - | - |
| `doc/adr` | [`pact-passes-the-service-catalogue-through`](../adr/pact-passes-the-service-catalogue-through.md) | 2026-11-18 | pact passes a service's tool text and schema through, bounded, and adds only its own few parts | proposed | - | - |
| `doc/adr` | [`ssh-keygen-from-a-fixed-path`](../adr/ssh-keygen-from-a-fixed-path.md) | 2026-11-18 | ssh-keygen is started from one fixed path, with trusted ownership, a cleared environment and a minimum version | proposed | - | - |
