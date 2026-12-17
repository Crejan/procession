# pact, the agent's signer

*Explanation.*

`pact` is the one program in an agent's sandbox that holds the agent's key and
certificate, turns each of the model's tool calls into a signed call, and talks
to services (`doc/approvals.md`, section 10). It is a binary of `p-act`, built
only with the cargo feature `pact` (`[[bin]] required-features`), so the library
that p-age, p-ledge and p-robe use gains nothing from it. The model sees tools,
arguments and answers; never the key, the call's identifier, the deadline or the
`_meta`. The code is `p_act::pact`.

What a sandbox must give `pact` so that the model cannot read its key is in
[pact in a sandbox](pact-in-a-sandbox.md).

## Processes

```mermaid
flowchart LR
  ssh["person's SSH connection"] -- "bundle on stdin" --> serve["pact serve"]
  client["model's MCP client"] -- "stdio" --> stdio["pact stdio"]
  stdio -- "Unix socket" --> serve
  serve -- "MCP over HTTP" --> svc["services of the bundle"]
```

- `pact serve` is started by the person's SSH connection that starts the
  sandbox. It reads one bundle from standard input, closes it, and stays: an MCP
  server on a Unix socket toward the model, HTTP toward the services. It holds
  the key in memory.
- `pact stdio` is what the model's MCP client starts as its server. It copies
  bytes between its standard streams and the socket, reads no file and holds
  nothing.
- `pact call` and `pact tools` read the bundle from standard input, do one call
  or one listing on the same code path as `tools/call` and `tools/list`, and
  print the normalised result as one JSON object. `pact call` takes the host in
  its arguments, as a tool call does. They are for a person trying a service by
  hand and for tests; the exit status is 0 whenever `pact` itself worked, the
  outcome is in the JSON.

Two processes, because the model's client starts its server itself and may
start it many times, and the key must not be on a command line, in the
environment, or in a file the client's configuration names. A socket and not a
loopback port, because anything in the sandbox's network namespace could reach a
port, and a socket has a mode and a peer that can be checked.

The options are in `p_act::pact::cli` (`USAGE`): `--socket-mode`,
`--client-uid`, `--refuse-own-user`, and `--min-wait`, the floor of a call's
wait, which exists for tests and is never a bundle member.

## The bundle

Its shape is [agent-bundle-on-standard-input](../../../doc/adr/agent-bundle-on-standard-input.md);
the parser and the writer are `p_act::pact::bundle` (`Bundle::parse`,
`Bundle::write`). What makes it strict:

- Line ends are `\n` only. The key block follows the configuration line
  directly; `pact` reads any base64 width but no empty line. The certificate
  line ends in exactly one `\n` and nothing follows.
- The size bound counts everything read, all three parts; `pact` reads one byte
  past it, so it never reads without end.
- The configuration has `v`, `services`, `deadline_seconds`, `tls_root`
  (required if any service is `https`) and `tls_crl`; members in any order,
  unknown members refused. `services` are the only services `pact` talks to; their `host` and
  `name` go into each call's `service`, their `url` is where it is sent. Nothing
  in the bundle comes from the model.
- `tls_crl` is optional: the site CA's revocation list, exactly one PEM block
  `X509 CRL` of at most 16 KiB of DER, version 2, with a `CRLNumber` that fits
  64 bits (`p_act::tls_crl`; the record is
  [a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle](../../../doc/adr/a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle.md)).
  It needs `tls_root`: its issuer must be that certificate's subject and its
  signature must verify under that certificate's key, and a bundle whose list
  does not is refused whole. An older `pact` refuses a bundle with this member
  as one with an unknown member.
- A service URL obeys `p_act::url_rule::check_url`: `https` to a DNS name, or
  plain `http` to a loopback literal only. A bundle with one bad URL is refused
  whole, and the URL is never echoed.
- The key is Ed25519 and unencrypted; the certificate is its own (fingerprint
  compared), a user certificate, valid now, and keeps to
  `doc/approval-formats.md` section 3.1.
- Each part fails with its own `BundleError`, and no error holds key material.
  `pact serve` refuses to start on any of them, with one line on standard error.

## Signing

In process, by [pact-signs-calls-and-plans-in-process](../adr/pact-signs-calls-and-plans-in-process.md)
(`p_act::pact::sshsig::CallSigner`). It signs calls; the plan's signature that
the ADR also decides is not built. The process is made not dumpable and
without core files (`p_act::pact::rt::harden`); the buffers that held the bundle
are wiped on a best-effort basis.

## Toward the model

`pact serve` implements `initialize`, `ping`, `tools/list`, `tools/call` and
`notifications/cancelled` (`p_act::pact::mcp`); anything else is `method not
found`. Its `instructions` (`INSTRUCTIONS`) tell the model that the host is a
parameter and one call is for one host, and what each outcome means, above all
that `failed` and `unknown` may have changed something on a host, so an action
is not repeated before a query finds out.

### The tools

The catalogue (`p_act::pact::catalogue`) is the services' listings, checked by
the rules of [pact-offers-a-plan-tool-of-its-own](../../../doc/adr/pact-offers-a-plan-tool-of-its-own.md),
one tool per service type. Of that ADR the tool `plan` is not built, and `pact`
reads no `procession/rating`.
`pact` asks every service of the bundle for `tools/list` at start and again
every `REFRESH` (`p_act::pact::cli`). A service that is not reached at a refresh
(`TransportError::NotReached`: the connection is refused, has no route or is not
made in time) keeps its last list, in memory only, and that list counts like a
fresh one. Anything else drops the list until the service lists its tools again:
a TLS refusal, an answer that is refused, malformed or empty, a lost answer,
and a name that does not resolve. A service never reached offers no tools. Every
service without a list and every dropped or left-out tool is a line on standard
error. `listChanged` is `false`.

- One tool per service type (the bundle's `name`) and tool name: the bare
  tool name `<noun>_<verb>` when the bundle has one type, `<name>__<noun>_<verb>`
  when it has several. Neither part can hold `__`, so names cannot collide. The
  service always receives its own tool name.
- `host` is `pact`'s own required member: a string whose `enum` lists the
  tool's hosts as the bundle writes them, also when there is one. A service
  schema that lists `host` is faulty, and the tool is dropped.
- The definitions of one tool must agree across its hosts, as checked: title,
  description, schema, bounds, hints and the `host_text` mark. The definition
  most hosts give is offered, a tie going by the bundle's order; a host whose
  definition differs in anything is left out of that tool's hosts, one log line
  each.
- `wait_seconds` is offered by `pact` from the floor to the bundle's deadline
  setting, validated, used for the deadline and stripped before the call is
  composed.
- Parameters described by position (`prefixItems`) are passed on as data; their
  names reach the client as each position's `title`. Fewer items than
  `minItems` is the service's to refuse.

### A tool call becomes a call

`p_act::pact::compose`, in this order:

1. An unknown name, a member of `arguments` other than `host`, `params`,
   `claim` and `wait_seconds`, a `host` that is missing, not a string or not
   one of the tool's hosts byte for byte, a wrong type or a bound broken: an MCP
   error result, said plainly, and nothing signed. It is the model's mistake,
   not an outcome.
2. `host` selects the bundle's entry of the tool's type on that host. `service`
   is that entry's `host` and `name`, and the request goes to that entry's
   `url`; the model's string is copied into neither. `action` comes from the
   catalogue; `params` and `claim` are the model's as given; `Call::compose`
   applies the formats' limits and the string rule, and its refusal is the same
   kind of MCP error.
3. `id` is a fresh version 4 UUID per tool call. A call is never sent twice: a
   transport failure is not answered by resending, and a repeated call would be
   the service's `invalid`, since the identifier is spent.
4. `deadline` is now plus `max(floor, min(wait_seconds, setting))`, or plus the
   setting without `wait_seconds`. The floor exists because a service applies
   no tolerance toward a deadline already past (`doc/approvals.md`, R7), and a
   sandbox clock behind the service's would otherwise put a short wait there.
5. Sign, then send `tools/call` with `name` (the action, spaces as `_`),
   `arguments` exactly as signed (`params` always present, `claim` absent when
   the call has none, `host` and `wait_seconds` never), and `_meta` with
   `procession/call` and
   `procession/call_sig` (base64 of the call's and the armoured signature's
   bytes) and a fresh `progressToken`; no third `procession/` key. Both come
   from one `CallContent`, so `arguments` cannot differ from the signed call.

### Waiting and progress

At most `MAX_WAITING` calls are in flight at once: as many as pledge and the
broker let one agent have by default. One more is held until a place is
free, before it is composed and signed, so no deadline runs while it is held;
the held calls get their places in the order they came. At most `MAX_HELD` are
held, each with its thread and its message; one more is told
`refused`/`try-later` and nothing is signed for it. A held call that is
cancelled leaves its turn and is never signed. While a call is held or waits,
`pact` sends the model's client a `notifications/progress` every
`PROGRESS_INTERVAL` with `PROGRESS_TEXT` and the client's own token, if it sent
one. Nothing a service sends is relayed. On
`notifications/cancelled` the connection to the service is closed, which is the
service's cancel.

## Toward a service

`p_act::pact::http::HttpTransport`, on the client of
[https-client-on-ureq](../../../doc/adr/https-client-on-ureq.md): one request
per connection, a thread per waiting call, no async runtime. Only the
configured URL; a redirect is `unavailable`, not followed. `pact` does not call
`initialize`: a service takes `tools/list` and `tools/call` without it. For
`https`, the name verified is the URL's host, under the bundle's one root, TLS
1.3 only (`doc/approvals.md`, section 10); every TLS refusal is `unavailable`,
nothing sent. With the bundle's `tls_crl`, a service whose certificate is on the
list is such a refusal, for the service's certificate only (the site has one
issuer, so a certificate without an entry for its issuer is allowed). **A list
past its `nextUpdate` is used, and never stops anything by being old**: `pact`
says once, on standard error at start, that the list is past its time, and goes
on. Nothing here is fail-closed (`doc/approvals.md`, "decided in principle").

**A running verb is not a lost answer.** A deadline bounds the start of an
action, not its run (R7). So every call carries a `progressToken`, the service
answers with an SSE stream that it keeps alive with comment lines, and `pact`
ends a call only after `IDLE_TIMEOUT` without a byte, not at a time counted from
the deadline or the start. This needs the service to send the SSE head when it
accepts the call, not at its first notification: before the head `pact` has
only the idle timeout to go by, and an approval can take up to the whole
deadline.

The final message may be up to `MAX_ANSWER_MESSAGE`: a verb's answer is capped
by the service and grows when wrapped in JSON-RPC. Comments and notifications
together are bounded by `MAX_STREAM_EXTRAS`. Anything over a limit is
`unknown`, since the verb may have run.

## What the model gets back

`p_act::pact::outcome`. The model is told only words of the closed list of
`doc/approvals.md` section 10; nothing received is copied.

- A service's outcome is read from `structuredContent`
  (`{outcome, id, rc, records}`) when present, and then only from there: a
  broken one is `unknown`, never read as text. Without it, the older text shape
  is read (first text the outcome line, then the answer's texts).
- An outcome for another identifier, a word outside the list, `done` without
  `rc`, or an answer over the limits is `unknown`. A `refused` with a reason
  outside `not-allowed`, `invalid`, `try-later` becomes `refused`/`not-allowed`,
  the safe reading.
- `failed` comes only from a service; whatever it adds is not passed on, and
  the text after the outcome line is `FAILED_TEXT`.
- `pact` makes its own outcomes: `unavailable` when nothing was sent or the
  connection, TLS, a redirect, a `5xx` without `Retry-After` or a JSON-RPC error
  stopped it; `refused`/`try-later` for a `503` with `Retry-After` or too many
  held calls; `unknown` when the call was sent and no answer came, followed by
  `UNKNOWN_TEXT`.
- The result is built from validated fields. In the structured shape every
  string at any depth, keys included, goes through `p_ermit::text::escape`;
  the `records` stay in `structuredContent`, and the one text block is the
  outcome line with the number of records, never a record. `pact` puts the
  records, escaped, only into `structuredContent`. A client may show
  `structuredContent` to the model as text, and Claude Code did so on
  2026-11-27; the escaping still holds on that route. In the text shape each
  text is escaped as a whole. When `pact` had to escape something, it logs the
  count once for the call: the service is at fault.

What a model is told rests on the connection to the service, not on a
signature: a service's outcome is unsigned (`doc/approval-formats.md`,
section 5). No HTTP status, header, error body, TLS message or system error text
reaches the model. Detail goes to standard error with the call's identifier and
hash, never its parameters or key material.

## What pact never does

- Show the key: not in output, errors, logs, arguments or the environment.
- Sign anything but a call it composed itself from a tool call. No tool, method
  or socket message takes bytes to sign, and the namespace is fixed in code.
- Talk to anything but the configured services: no URL from the model, no
  redirect, no proxy chosen by the environment.
- Send a call twice, lengthen a deadline, or reuse an identifier.
- Write to disk other than the socket's entry, or read a file after start.
- Act on an answer: it is the model's input, bounded and escaped.
