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
| `crates/p-ledge/adr` | [`control-sock-client-holds-no-decision`](../../crates/p-ledge/adr/control-sock-client-holds-no-decision.md) | 2026-11-11 | On control.sock the client holds no decision and no key of its own; what widens needs more than the socket | proposed | - | - |
| `crates/p-robe/adr` | [`dispatcher-rerates-within-the-approved-rating`](../../crates/p-robe/adr/dispatcher-rerates-within-the-approved-rating.md) | 2026-11-11 | The dispatcher rates a call again and refuses above the approved rating | proposed | - | - |
| `crates/p-act/adr` | [`pact-signs-calls-in-process`](../../crates/p-act/adr/pact-signs-calls-in-process.md) | 2026-11-11 | pact signs calls in process, Ed25519 only, specified by equality with ssh-keygen | proposed | - | - |
| `crates/p-robe/adr` | [`rate-by-parameter-rules-in-the-verb-table`](../../crates/p-robe/adr/rate-by-parameter-rules-in-the-verb-table.md) | 2026-11-11 | A call is rated lower only by typed parameter rules in the verb table | proposed | - | - |
| `crates/p-ledge/adr` | [`record-is-a-chain-of-raw-lines`](../../crates/p-ledge/adr/record-is-a-chain-of-raw-lines.md) | 2026-11-11 | The record is one JSON-lines file, each entry hashing the raw bytes of the line before it, written before what it describes is sent | proposed | - | - |
| `doc/adr` | [`signed-call-rides-in-the-mcp-tool-call`](../adr/signed-call-rides-in-the-mcp-tool-call.md) | 2026-11-11 | The signed call rides in the MCP tool call, and the service acts only on it | proposed | - | - |
| `crates/p-age/adr` | [`admin-verbs-speak-to-the-running-broker`](../../crates/p-age/adr/admin-verbs-speak-to-the-running-broker.md) | 2026-11-18 | The administrator's verbs speak to the running broker over admin.sock, one command per connection | proposed | - | - |
| `crates/p-ledge/adr` | [`admit-generally-only-identified-code`](../../crates/p-ledge/adr/admit-generally-only-identified-code.md) | 2026-11-18 | On a Mac only Developer ID code with the hardened runtime, or an ad-hoc build by its hash, can be admitted generally | proposed | - | - |
| `doc/adr` | [`atticus-code-under-procession-licence`](../adr/atticus-code-under-procession-licence.md) | 2026-11-18 | Code taken from Atticus into procession is under MIT OR Apache-2.0 | proposed | - | - |
| `crates/p-ledge/adr` | [`broker-link-on-a-thread`](../../crates/p-ledge/adr/broker-link-on-a-thread.md) | 2026-11-18 | pledge serve keeps its broker connection on one thread with blocking rustls, without an async runtime | proposed | - | - |
| `crates/p-ledge/adr` | [`confirmed-approval-in-one-step`](../../crates/p-ledge/adr/confirmed-approval-in-one-step.md) | 2026-11-18 | A confirmed approval is one step; the dialog and the presence prompt come together, and the touch is the yes | proposed | - | - |
| `doc/adr` | [`https-client-on-ureq`](../adr/https-client-on-ureq.md) | 2026-11-18 | The one https client is ureq 3, blocking, pinned to an exact version and disarmed | proposed | - | - |
| `doc/adr` | [`mac-apps-from-atticus-behind-the-sockets`](../adr/mac-apps-from-atticus-behind-the-sockets.md) | 2026-11-18 | Two Mac apps from one Swift code base built on Atticus's front end, only behind socket protocols that carry everything a front end needs | proposed | - | - |
| `crates/p-ledge/adr` | [`mac-process-split`](../../crates/p-ledge/adr/mac-process-split.md) | 2026-11-18 | On a Mac pledge runs a reader, two key holders and a dialog process of its own | proposed | - | - |
| `doc/adr` | [`pact-passes-the-service-catalogue-through`](../adr/pact-passes-the-service-catalogue-through.md) | 2026-11-18 | pact passes a service's tool text and schema through, bounded, and adds only its own few parts | proposed | - | - |
| `crates/p-ledge/adr` | [`presence-for-acts-without-a-signature`](../../crates/p-ledge/adr/presence-for-acts-without-a-signature.md) | 2026-11-18 | A presence check for an act that ends in no signature is asked by the key holder and is software; retiring an asking key needs its own signature | proposed | - | - |
| `doc/adr` | [`presence-prompt-words-never-cut`](../adr/presence-prompt-words-never-cut.md) | 2026-11-18 | The presence prompt names service, host and action after pledge's fixed words, and a call whose words do not fit is refused, never cut | proposed | - | - |
| `crates/p-reserve/adr` | [`preserve-jobs-outlive-their-connection`](../../crates/p-reserve/adr/preserve-jobs-outlive-their-connection.md) | 2026-11-18 | Long operations are the daemon's jobs; closing a connection cancels only what was bound to it | proposed | - | - |
| `crates/p-reserve/adr` | [`preserve-serves-only-its-own-uid`](../../crates/p-reserve/adr/preserve-serves-only-its-own-uid.md) | 2026-11-18 | The preserve daemon serves only peers of its own uid | proposed | - | - |
| `doc/adr` | [`ssh-keygen-from-a-fixed-path`](../adr/ssh-keygen-from-a-fixed-path.md) | 2026-11-18 | ssh-keygen is started from one fixed path, with trusted ownership, a cleared environment and a minimum version | proposed | - | - |
| `crates/p-lace/adr` | [`a-group-lookup-that-fails-refuses-the-request`](../../crates/p-lace/adr/a-group-lookup-that-fails-refuses-the-request.md) | 2026-11-19 | A group lookup that fails refuses the request, and a group the register cannot carry is left out | proposed | - | - |
| `doc/adr` | [`a-service-rates-with-the-caller-and-again-before-perform`](../adr/a-service-rates-with-the-caller-and-again-before-perform.md) | 2026-11-19 | A service's rules see the caller, refuse by class, and are applied again before perform | proposed | - | - |
| `crates/p-lace/adr` | [`agent-entrance-only-from-stage-3`](../../crates/p-lace/adr/agent-entrance-only-from-stage-3.md) | 2026-11-19 | place's agent entrance is built on the broker form, opens only from stage 3, and takes identity only from the signed call | proposed | - | - |
| `crates/p-lace/adr` | [`agent-tools-carry-flat-positional-parameters`](../../crates/p-lace/adr/agent-tools-carry-flat-positional-parameters.md) | 2026-11-19 | Agent tools carry flat positional parameters, and an adapter action is offered only when it fits that form | proposed | - | - |
| `crates/p-lace/adr` | [`tokens-never-administer-and-cached-groups-expire`](../../crates/p-lace/adr/tokens-never-administer-and-cached-groups-expire.md) | 2026-11-19 | A host or person token never administers, and cached groups count only within an age bound | proposed | - | - |
| `crates/p-lace/adr` | [`changes-need-a-json-content-type`](../../crates/p-lace/adr/changes-need-a-json-content-type.md) | 2026-11-20 | Every request that changes something carries a JSON content type | proposed | - | - |
| `crates/p-ledge/adr` | [`mac-key-handles-in-the-keychain`](../../crates/p-ledge/adr/mac-key-handles-in-the-keychain.md) | 2026-11-20 | On a Mac, key handles live in the keychain, readable only by pledge signed with the owner's developer identity; the asking keys use user presence | proposed | - | - |
| `crates/p-ledge/adr` | [`mac-keys-after-first-unlock`](../../crates/p-ledge/adr/mac-keys-after-first-unlock.md) | 2026-11-20 | Every key on a Mac is usable after first unlock, on this device only; a locked screen does not stop the keys that do not ask | proposed | - | - |
| `crates/p-ledge/adr` | [`mac-presence-check-per-signature`](../../crates/p-ledge/adr/mac-presence-check-per-signature.md) | 2026-11-20 | One fresh presence context per signature, ended by pledge at its own deadline, with every ending read from one table | proposed | - | - |
| `crates/p-lace/adr` | [`one-kind-of-transaction-for-reads-and-writes`](../../crates/p-lace/adr/one-kind-of-transaction-for-reads-and-writes.md) | 2026-11-20 | Reads take the same write transaction as changes | proposed | - | - |
| `crates/p-lace/adr` | [`pages-on-htmx-with-an-own-json-extension`](../../crates/p-lace/adr/pages-on-htmx-with-an-own-json-extension.md) | 2026-11-20 | The pages use htmx and its SSE extension, with a small extension of place's own that sends typed JSON | proposed | - | - |
| `crates/p-lace/adr` | [`a-login-is-a-posix-like-name`](../../crates/p-lace/adr/a-login-is-a-posix-like-name.md) | 2026-11-23 | A login is a POSIX-like name, checked at every entrance | proposed | - | - |
| `doc/adr` | [`a-persons-name-is-the-unix-login`](../adr/a-persons-name-is-the-unix-login.md) | 2026-11-24 | A person's name is the login of their Unix account, in one syntax for every crate | proposed | - | - |
