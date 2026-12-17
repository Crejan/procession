# Approvals - connections

*Explanation.*

Who sends what to whom, over which connection, in the approval system
([`approvals.md`](approvals.md), whose terms this document uses; the signed
documents are in [`approval-formats.md`](approval-formats.md)). Three hops in
the design carry a request or its answer, and they are **one exchange** on
three transports:

| Stage | Hop | Sends `submit` | Sends `answer` | Who connects | Specified in |
|---|---|---|---|---|---|
| 1 | service to pledge, `service.sock` | the service | pledge | the service | section 2 for its parameters; who may connect: `crates/p-ledge/SPEC.md` section 7. Stage 1 is frozen (`approval-formats.md`, section 1) |
| 2 | service to broker | the service | the broker | the service | section 4 |
| 2 | broker to pledge | the broker | pledge | pledge | section 5 |

This document is the home of the exchange itself (section 3) and specifies the
two broker transports (sections 4 and 5), with everything the pledge
connection carries besides requests: sign-in, delegations, withdrawals,
blocks, certificates, group names, a signed document the broker only carries.
Not here: agent to service (MCP over HTTP; `approval-formats.md` section 9) and
the Unix-socket transport of stage 1.

Numbers in this document are proposals, like those of `approvals.md`
section 7.

## 1. Principles

- **The same as the formats.** What is signed is bytes: a message that carries
  a signed document carries its bytes and the signature beside it, and nobody
  re-creates them. A document or a signature carried inside a message is always
  the base64 (standard alphabet, padded) of its exact bytes; for a signature, of
  its armoured bytes (`approval-formats.md` section 2). A receiver decodes
  first and refuses what is not base64. Strings, times, hashes and "unknown
  members make a message invalid" are the rules of `approval-formats.md`
  section 2.
- **Two kinds of object, marked differently.** A *signed document* (a clearance,
  the connection document, the standing) has `v` and is versioned with its
  namespace. An *unsigned message* (everything that travels on a line) has
  `schema_version` (a number, `1`) and `type`. A message may carry a signed
  document; the message's `schema_version` and the document's `v` are
  independent.
- **A "no" carries no signature** (`approval-formats.md` section 5). What the
  broker says in its own name and that matters is signed with the broker's key.
- **TLS on both broker transports, TLS 1.3 only.** Nothing that matters relies
  on it: TLS keeps strangers from standing in the broker's place on the network
  and from reading requests. What the signatures do is in section 6.
- **No HTTP.** A TCP connection, TLS, and lines.
- **At-least-once, and the receiver is idempotent.** A message may arrive twice
  (after a reconnect). Messages that matter name their request by its hash.

## 2. What is a transport's, and what is not

A transport decides: how the connection is made and who may make it, framing
beyond "one object per line", **how many requests may be open at once on one
connection**, and what happens to open requests when the connection ends.
Everything in section 3 is the same on every transport. Differences that are
the transport's are listed where they occur:

| Transport parameter | `service.sock` | service to broker | broker to pledge |
|---|---|---|---|
| open requests per connection | 16 | 1 | not limited by the connection (the broker's per-agent setting limits; there is no per-person limit, section 4) |
| a connection that ends | cancels its open requests | does **not** cancel: the request stays to its deadline so that the service can submit it again and attach (section 4); only `cancel` cancels | does not cancel: the broker keeps the requests and delivers them again (section 5) |

## 3. The shared exchange

**This whole section is the exchange**, the same on every transport. Nothing
in it names a socket. Its codec is in the crate `p-act`.

### 3.1 Framing

- One JSON object per line, UTF-8, no byte order mark, `\n` at the end and none
  inside. **A line is at most 96 KiB, on every transport** (a request is at most
  32 KiB, 44 KiB as base64). A line that is longer, or not finished within 10 s
  of its first byte, ends the connection.
- Every object has `schema_version` and `type`. A reader refuses a
  `schema_version` or a `type` it does not know, with an `error` (3.5).
- Unknown members make a message invalid.
- Strings: the rules of the formats (no control characters, no bidirectional
  marks), for every string member of every message, signed or not, the
  broker's messages of sections 4 and 5 included.
- Codes (`result`, `by`, reasons, errors) are lower-case words with hyphens,
  `[a-z][a-z-]*`, from **closed lists**. **A reader maps a code it does not know
  to `unknown`**, and never passes the received text on. A program puts nothing
  it received into what it sends: no free text exists in this exchange.

### 3.2 `submit`

From whoever hands over a request: a service to pledge (stage 1) or to the
broker, the broker to a pledge.

```json
{"schema_version":1,"type":"submit","request":"eyJ2IjoxLCJ0eXBl...","request_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K..."}
```

| Member | Meaning |
|---|---|
| `request` | the request's bytes, base64, exactly as the service signed them |
| `request_sig` | the service's SSHSIG over them, namespace `request-v1@procession`, base64 of its armoured bytes |

The broker's `submit` to a pledge is the service's, byte for byte, with nothing
of the broker's added. **The request is identified by the hash of its bytes**
(`sha256:...`), computed by whoever needs it; it is not a member, so there is
nothing that could disagree with the bytes. `submit` for a request the receiver
already holds is a repeat: it changes nothing (and may bring back the answer
again, 3.7).

### 3.3 `answer`

From whoever received the `submit` and has an outcome: pledge, and the broker
toward a service. **Once** per request.

```json
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"approved","approval":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K..."}
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"approved","approval":"LS0t...","clearance":"eyJ2IjoxLCJ0eXBlIjoiY2xlYXJhbmNlIi...","clearance_sig":"LS0t..."}
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"declined"}
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"refused","by":"broker","reason":"not-entitled"}
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"refused","by":"pledge","reason":"ceiling"}
{"schema_version":1,"type":"answer","request":"sha256:9c2f...e1","result":"expired","by":"broker"}
```

| `result` | Other members | Meaning |
|---|---|---|
| `approved` | `approval`: the SSHSIG over the request's bytes, namespace `approval-v1@procession`, base64 of its armoured bytes. From the broker to a service also `clearance`: the clearance's bytes, base64, and `clearance_sig`: its signature, base64 of its armoured bytes | pledge signed. **Information only**: see 3.6. The answer does not say whether the approval is confirmed or automatic; the certificate in it does |
| `declined` | none | the person said no in a dialog. Nothing else is said |
| `refused` | `by` (`pledge` or `broker`), `reason` | a program said no without asking the person |
| `expired` | `by` (`pledge` or `broker`) | the deadline passed with no approval |

A member that does not belong to the `result` makes the answer invalid.

**The clearance members are configuration, never "if present".** A receiver is
set up for one of two cases and refuses the other:

- *clearance required* (a service in stage 2, `result` `approved` only): an
  `approved` without both members is invalid;
- *clearance refused* (a service in stage 1; pledge's answers on every
  transport; the broker reading pledge's answers): an `answer` with either
  member is invalid.

pledge's `answer` is the same bytes toward a service on `service.sock` and
toward the broker. The broker never forwards pledge's answer: it **builds** its
own from the parsed values, so that nothing it received is passed on unparsed
(an unknown reason of pledge's becomes `unknown`), and adds the clearance to an
`approved`. A `declined`, and a `refused` with `by` `pledge`, are built the same way: from
the parsed `result`, `by` and `reason`, with an unknown `reason` as `unknown`.

### 3.4 `cancel`

```json
{"schema_version":1,"type":"cancel","request":"sha256:9c2f...e1"}
```

From whoever submitted, for a request still open: the sender no longer wants an
answer, and no `answer` follows. pledge closes its dialog and records the
request as cancelled. Toward the broker, `cancel`
removes the request from the broker's holdings and is **passed on** to the
pledge it was put to (or removed from its queue if it was not delivered).
A cancelled request is over: the same bytes submitted again are a new request
(and pledge's store of answers, 3.7, holds nothing for it). Whether the end of
a connection also cancels is the transport's (section 2).

### 3.5 `error`

```json
{"schema_version":1,"type":"error","error":"malformed-line"}
```

The sender closes the connection. Nothing is said about the bytes received.
Shared codes: `malformed-line` (not JSON, a member or string that breaks the
rules), `line-too-long`, `unsupported-version`, `unknown-type`,
`too-many-open` (more open requests than the transport allows). The broker's
own, on its transports: `signin`, `blocked`, `superseded`, `busy`, `timeout`
(sections 4 and 5; `timeout` is the answer to silence on either transport).
What a service does on each code from the broker is in section 4.

### 3.6 Rules for every receiver

- **Correlation is by the request's hash.** An `answer` or a `cancel` for a
  hash the receiver does not hold is **ignored and logged** (the hash and the
  time, nothing else).
- **A service never acts on `result`.** It acts only by verifying, itself,
  approval and clearance as `approval-formats.md` section 7 and `approvals.md`
  section 5 say. The clearance names the approval it cleared (`approval`: the
  hash of the armoured approval signature, `approval-formats.md` section 6),
  and the service checks that this is the approval it holds. An `approved`
  whose approval or clearance does not verify is not an approval: the
  service acts on nothing and tells its agent `unavailable` (section 4).
  `declined`, `refused` and `expired` it passes on to the agent as
  those and acts on none. A service that never gets an answer answers its agent
  "expired" at the call's deadline by itself (R7).
- **The deadline is the call's.** Whoever holds a request (service, broker,
  pledge) watches it itself and forgets the request at it. The tolerated clock
  difference (60 s) never extends a deadline: a call whose deadline has passed
  is past. It is applied only where a bound is set on how far ahead a deadline
  may be. The broker sends `expired` (`by` `broker`) to the service at the
  deadline if it has nothing else to say. An approval that reaches the broker later is dropped, and the
  answer is `expired`.
- **A `submit` whose request does not parse** is answered `refused` with
  pledge's reason `malformed` (or the broker's `bad-request`) for the hash of
  the bytes received. Between a service and the broker the connection is then
  closed, as after every answer there (section 4: one request per connection).
  A `submit` whose
  `request` is not base64 has no hash and is an `error`.
- **An `answer` whose `result` the receiver does not know** is no answer: a
  service acts on nothing, sends no `ack` for it and goes on waiting until
  the deadline.
- **A request is answered once** by each party that answers. The broker forgets
  a request after its answer (apart from the wait for an `ack`, section 4) or
  its `cancel`; pledge keeps its answer under the rule of 3.7.

### 3.7 Reasons

Every reason is a code of a closed list; a reader maps an unknown one to
`unknown`.

**pledge's reasons** are the list in pledge's specification (one code for each
of its checks). They are not repeated here, except for what matters to the
exchange (below). `blocked` (the person or a key is
blocked at the broker, learned from the standing) joins that list, as a
passing condition. So does `presence-failed`: the presence check that a key
enforces on the person's machine could not be completed (not recognised
twice, or an ending the key holder reports as failed, a pair of error domain
and code its table does not know included;
[`../crates/p-ledge/adr/mac-presence-check-per-signature-also-for-a-plan.md`](../crates/p-ledge/adr/mac-presence-check-per-signature-also-for-a-plan.md)).
It is not the person's no and counts toward no muting; nothing was signed, and
the same request may be submitted again. With keys in files nothing produces
it.

**A service gets the exact code**, of pledge or of the broker. What a service
tells its agent is coarser; that is p-robe's document, not this one. The
exchange has no notice that a request was shown to the person.

**The broker's reasons** (`by` is `broker`; the first failing check of
`SPEC.md` is the answer). The order is check 0, 1, 2, then **2a**: the
broker is not ready (`not-ready` or `directory-stale`, below), then 3 and
4. A request that fails check 0, 1 or 2 is answered with that check's code
whatever the broker's state.

| `reason` | Check |
|---|---|
| `bad-request` | the request does not parse, or is not signed by a service key that a host of the site certified, or host and service are not the ones the call names (check 1) |
| `deadline` | check 0 of `SPEC.md`: the call's deadline is past, or more than 10 minutes ahead (the tolerated difference applies to the second only). A limit that bounds what the broker holds, not a trust |
| `delegation` | the call is not signed under a delegation that is registered and not ended or withdrawn (check 2). One code for the three: the agent is not told which |
| `person` | the person is not enabled for the broker (in the site file and active, section 5), or is blocked (check 3). One code |
| `not-entitled` | R10 (check 4): a group the delegation names (the extension of its certificate and nowhere else) is not a group the person is in at that moment (by `directory.json`'s `members`; a group the site file does not name counts as not a member), or none of them is a group the service's binding names for this host. Every named group must hold, not one: a delegation can only narrow, and the broker enforces it, so that a service may believe the certificate's groups under a verified clearance. The every-group part is made; the binding part is stage 3 (no binding is read yet, and a delegation with no group passes) |
| `too-many-waiting` | the agent already has as many requests waiting as the site allows |
| `busy` | the broker's own limits (section 4): too many open, try again soon. It has this one meaning |
| `not-ready` | check 2a: the broker is up and cannot vouch for anything, because it has no valid certificate of its own (`crates/p-age/SPEC.md`). Also said when both this and `directory-stale` hold. One rule toward a service, the same for both codes: (i) a new `submit` passes checks 0, 1 and 2 and is then refused with the code; it is not held. (ii) A request already held when the state begins stays held to its deadline. (iii) An approval that comes back during the state is refused with that same code, there is no clearance, and the broker logs `approval-lost:<code>`. A service that hears the code does not send the same request again in a loop; it tells the agent `unavailable` and logs the exact code |
| `directory-stale` | check 2a: the broker has no valid directory data: who is active and who is in which group is not known to it (no valid `directory.json` beside the site file, or the one the broker holds is older than its setting `directory_max_age_seconds` allows). Nobody is cleared; blocks and withdrawals still work. Toward a service the rule is that of `not-ready`, (i) to (iii), with this code. A pledge is not refused for it: it is let in and told `not-ready` with the reason `directory` (section 5) |

**pledge's answer is final until the call's deadline.** pledge keeps its answers
on disk, and the same bytes submitted again get **the same answer again** from
that store, not a new decision:

| Stored, and answered again | Not stored; the same bytes may be submitted again |
|---|---|
| `approved` (the same approval bytes: a signature made in hardware cannot be made again), `declined`, and `refused` for a **verdict**: `unknown-delegation`, `delegation-ended`, `delegation-withdrawn`, `service-not-delegated`, `parameter-not-delegated`, `service-mismatch`, `not-showable`, `ceiling`, `malformed`, `deadline-too-far` | `refused` for a **passing condition**: `limit`, `muted`, `unavailable`, `blocked`, `presence-failed` (the presence check could not be completed; only where a key enforces it). It says nothing about the request, only about now |

- Two more kinds complete the lists. **Recomputed**, not stored, and the
  same again without a store: `deadline-past` (the clock gives it) and
  `call-used` (the used identifier gives it). **Never answered again**:
  `expired` and `cancelled`.
- Which reason is which: `malformed` is a call that is not a valid call
  (what does not parse, a certificate that breaks `approval-formats.md`
  section 3.1, a signature that does not verify). `unknown-delegation` is a
  well-formed call that is not under a delegation this pledge will answer
  for (a fingerprint it did not issue, a delegation not yet delivered, a
  certificate naming another person, an issuing key pledge no longer has).
  `service-not-delegated` is a call under a delegation this pledge does
  answer for, naming a service that delegation was not issued for
  (`approvals.md`, R8).
  `parameter-not-delegated` is a call under a delegation that narrows a
  parameter, with a value outside the narrowing, or at a service whose entry
  no longer marks a narrowed name
  (`crates/p-ledge/SPEC.md` section 4, "Narrowings").
  `unavailable` also covers pledge's own stored data being unusable; that is
  pledge's fault, not the caller's, and it writes an event to the record.
- The store lives to the call's deadline, not past it, and at most 11
  minutes: the 10 of the longest deadline plus the tolerated clock
  difference (a request that does not parse has no deadline to go by).
- A **cancelled** request is over; the same bytes again are a new request.
- The call's identifier is **used** once pledge approved or the person
  declined. A *different* request under it is refused `call-used`. A declined
  call is **not put to the person again**: the same bytes get `declined` again.
- The broker holds no such store (its only memory of an answer is the wait
  for an `ack`, section 4): a repeated `submit` reaches pledge again whenever the
  broker delivers it again, and pledge answers it from the store.

## 4. Service to broker

The transport of the exchange between a service and the broker.

**Connection.** The service opens a TLS connection to the broker and checks the
broker's TLS certificate against the site's TLS root (section 8). There is no
client certificate and no sign-in: the request's signature is what identifies
the service. The broker treats the connection as nobody's until the request on
it verifies. TLS is version 1.3 and nothing older. A service set up for the
broker has no `person` setting: it verifies an approval under the approvals CA for
the person the call's certificate names, whoever that is.

**One address, and the first message says which exchange this is.** The broker
listens for services and for pledges on the same address. A connection whose
first message is `submit` is a service's; one whose first message is `service`
brings a service's entry (below, "A service's entry"); one whose first message
is `hello` (section 5) is a pledge's. A well-formed `hello`, `submit` or
`service` with a `schema_version` the broker does not know is answered `error`
`unsupported-version` and the connection is closed: that tells a peer only
which version the broker speaks, and makes a later change of version
diagnosable. Any other first message is an `error` `malformed-line`, which says nothing more than that, and the connection is
closed. The broker never speaks first: a connection that sends nothing
within 10 s is closed without a word. Where a connection arrived
means nothing: what authenticates it is the signature inside, the signed
request or entry here and the sign-in there. A site may let the broker listen on
several addresses; all behave the same. Limits per address are per peer
address.

**One request per connection**, in this order:

1. The service sends `submit` within 10 s of connecting. A second `submit` on the
   connection is answered with `error` `too-many-open`, and the connection is
   closed.
2. The broker checks (`SPEC.md`, "For a request from a service") and either
   answers `refused` at once, or holds the request (section 5) and later sends
   its `answer`, once.
3. The connection stays open until the answer or the deadline (about 10 minutes at
   most). After the answer the service sends `{"schema_version":1,"type":"ack","request":"..."}`
   so that the broker may drop the answer it held; the broker closes.
   The `ack` follows any answer the service knows (`approved`, `declined`,
   `refused`, `expired`) for its request, before the service verifies
   anything, and is best effort: an `ack` that cannot be sent changes
   nothing. A service that wants to give up sends `cancel` and closes, if a
   connection is up. If none is, it sends nothing and the deadline ends the
   request at the broker: no connection is opened to cancel.

**Keeping the connection.** While it waits, the service sends
`{"schema_version":1,"type":"ping"}` every 30 s, and the broker answers each
with `{"schema_version":1,"type":"pong"}`. A service that has received
nothing for 90 s (the silence) closes the connection and submits the same
bytes again, as below. The broker closes a connection on which it has
received nothing for 90 s with `error` `timeout`; the request stays held. So
a service that pings is never cut, and one that has died frees its
connection.

**A broken connection does not cancel.** The request's bytes are the service's to
keep until the deadline. If the connection breaks, or the broker restarts, the
service submits **the same bytes** again:

- a request the broker still holds is not checked again for the limit and not
  put to the pledge again; the new connection takes the old one's place (the
  old one is closed with `superseded`) and gets the answer;
- one it no longer holds (it restarted) is a new request, checked as one.

The broker keeps requests in memory only (section 5, "Reconnect"). A restart
loses what waited, and the services' resubmissions put it back; nothing of it
is on disk.

**A new attempt is never immediate.** The service pauses 1 s before every
new attempt. While nothing has been accepted yet (the connect, the
handshake or the first `submit` fails), it tries again with that pause for
10 s from its first attempt and then tells the agent `unavailable`: that
rides out a restart of the broker and still says soon that nobody was
asked. Once a `submit` has gone out whole on any connection, it tries again
until the deadline, since the person may be answering; at the deadline with
no answer the call is `expired` (R7).

**What a service does when the broker says `error`** (3.5), on its
connection:

| Code | The service |
|---|---|
| `timeout` | closes, pauses, submits the same bytes again |
| `busy` | on the first attempt, with nothing accepted before: tells the agent `refused`, try later, at once. On a resubmission: pauses and tries again until the deadline |
| `superseded` | does not submit again and tells the agent `unavailable`. A call has one thread and closes its old connection before it opens the next, so on a live connection this code means that someone else submitted the same bytes, or a bug; two submitters would take the place from each other in turn. The service logs it as a line for an operator |
| any other, known or not | tells the agent `unavailable` and does not try again. A code it does not know is logged as unknown, never repeated |

**What a service does with a line it cannot use.** A line that does not
parse: it sends `error` `malformed-line`, closes and tells the agent
`unavailable`, without trying again, because a resubmission would fetch the
same held line. An `approved` that lacks either clearance member (3.3), or
whose approval or clearance does not verify: `unavailable`, without trying
again. An `answer` with a `result` it does not know is no answer (3.6): no
`ack`, and it goes on waiting.

**Whoever submits the same bytes gets the held answer**, approval and clearance
included; nothing binds it to the connection that first asked. That is safe
because of three rules, which this rests on. An approval authorises only the
service whose signature is on the request. That service acts only on a call it
received from an agent itself, and on an identifier once (R5). And a service
drops an approval or clearance that arrives for a request it is not itself
waiting on. So whoever submits again learns only that, and how, the person
answered; and to do so they must hold the request and the service's signature,
which only the service, the broker and the person's pledge ever see (TLS on
both connections).

**An answer that was not delivered.** An approval that came back while the
service's connection was gone has nowhere to go. The broker keeps the answer **in
memory** until the service's `ack` or the deadline, whichever is first, so that
the resubmission receives it; then it forgets it. This is the one place where
the broker holds an approval; the designer accepted it and `SPEC.md` says so
("What it keeps"). It is memory only, never on disk, never past the deadline.
An approval is not a secret and is of use only to the service whose request it
signs. Without it a lost connection costs the person a second dialog.

**A held approval is cleared anew when it is delivered.** The silence that
shows a dead connection is 90 s; a clearance is good for 60 s
(`approval-formats.md`, section 6). So when the broker delivers a held
`approved` to a resubmission, it runs its checks for that request again at
that moment and issues a new clearance with `at` set to then, whatever the
age of the first one. The approval's bytes are pledge's and are not touched.
If a check no longer passes (the person was blocked meanwhile, the broker
is not ready), the answer is `refused` with that check's reason, there is
no clearance, and the broker logs `approval-lost:<code>`, as under 3.7 for
`not-ready`. The first delivery, on the connection that was waiting, is
cleared once, as the approval comes back.

**A clearance that cannot be signed.** When the broker's signature of a
clearance fails, the approval stays held and the service is told nothing.
The broker tries the signature again on its 1 s sweep, for at most 10 s from
the first failure; a success is delivered as a normal `approved`. If it
still fails after 10 s, the answer is `refused` with the reason `not-ready`
(the broker is up and cannot vouch for anything; `busy` keeps its one
meaning), held and delivered like any other answer, the approval is dropped
with it, and the broker logs `approval-lost:sign`. Each failed attempt is a
log line with `ssh-keygen`'s exit status, never its output.

### A service's entry

A service enters itself in the broker's list of services
([`approval-formats.md`](approval-formats.md), section 13). It opens a
connection as above and sends one message, its first and only one:

```json
{"schema_version":1,"type":"service","doc":"eyJ2IjoxLCJ0eXBlIjoic2VydmljZSIs...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K...","host_cert":"ssh-ed25519-cert-v01@openssh.com AAAA..."}
```

`doc`, `doc_sig` and `host_cert` are the entry's. The broker answers once, with
the hash of the document's bytes, and closes; it reads nothing more:

```json
{"schema_version":1,"type":"kept","entry":"sha256:5b1f..."}
{"schema_version":1,"type":"not-kept","entry":"sha256:5b1f...","reason":"not-later"}
```

`kept` says that the entry is in the list and stored. After `not-kept` the list
is as it was. The reasons are a closed list, and a reader maps one it does not
know to `unknown`:

| `reason` | Meaning |
|---|---|
| `bad-entry` | the entry does not read, its host is not in the site file, the host's certificate does not certify the key the file has, or it does not verify. One code for all of it, as a request's `bad-request`: until a signature by a host of the site verified, the peer is a stranger and is told nothing of the site. The broker's log has the code |
| `at-ahead` | its `at` is more than 60 s ahead of the broker's clock |
| `not-later` | the list has an entry of this host and name whose `at` is not earlier |
| `too-soon` | the list took an entry of this host and name less than 60 s ago |
| `list-full` | it is a new service, and the list or its host's part of it is full (the limits below) |
| `busy` | the broker's own limits: too much signature work, try again soon |
| `unavailable` | the broker could not verify or store it now |

A `service` that breaks the message's form is answered `error`
`malformed-line`, like every other first message the broker does not take.

**The service's side.** It sends its entry when it starts, once agents can
reach it, and again when its certificate or the host's has changed; it looks at
both files every 60 s. It sends only an entry it has verified itself, with the
key `host_cert` certifies. An attempt that did not reach the broker, and one
answered `busy`, `too-soon` or `unavailable`, is made again after 60 s; one
refused otherwise after 600 s, or at once when a file has changed. Each attempt
is a new entry with a new `at`. Entering never stops or delays serving.

### Limits

The port is open to anyone who can reach it. The signature is checked after
the cheap checks (size, parse, deadline, host and service known), so that a
stranger's line costs little. The numbers, for both transports of the broker:

| What | Value | Setting |
|---|---|---|
| connections in total | 512 | `max_connections` |
| connections per source address | 64 | `max_connections_per_address`. An address is not a machine: an office behind one NAT address has every person's pledge on it, and a host's services hold one connection per waiting request |
| TLS handshake | 10 s | no |
| back-off after a failed accept | 100 ms | no |
| a begun line is finished | within 10 s | no |
| the first line (a service's `submit` or `service`, a pledge's `hello`) | within 10 s of connecting | no |
| the sign-in is answered | within 10 s of the challenge (apart from the nonce, which is good for 30 s, section 5) | no |
| silence, after which a connection is closed (`error` `timeout`) | 90 s | no |
| the sweep of deadlines and of the broker's own readiness | every 1 s | no |
| the broker's certificate and the certificates directory are read again | every 60 s | no |
| the register is tried again while it cannot be stored | every 60 s | no |
| `admin.sock` | one command per connection, sent within 10 s, at most 4096 bytes | no |
| `ssh-keygen` runs at once | 8; above it the answer is `refused` `busy`, to an entry `not-kept` `busy` | no: a property of the program, not of a site |
| entries of one host in the list of services | 8: a host has at most one service of a type, and the catalogue has fewer types; a host certifies service names of its own choosing, so it must not be able to fill the list | no |
| entries in the list | 512: 64 hosts with 8 each. Every pledge is sent the whole list at sign-in, about 1 MiB in practice, at most 8 MiB | no |
| entries of one service | one per 60 s: each one kept is stored and sent to every pledge, which verifies it | no |
| requests waiting per agent | 5; above it `too-many-waiting` | `waiting_per_agent` |
| a deadline | at most 600 s ahead, plus 60 s of tolerated clock difference | no (`p-act`) |
| a delegation | at most 24 h | no (`p-act`) |
| sizes | a line 96 KiB, a request 32 KiB, a call 16 KiB, a connection document 1 KiB, a standing 64 KiB, an entry 16 KiB | no (`p-act`) |

**No limit per person and none in total on held requests.** A request is
held only after checks 0 to 2, so only under a registered delegation. A
delegation exists only by the person's own issuing, with a presence check,
and each holds at most five. What a person can have waiting is bounded by
what that person started, and a stranger adds nothing to the held set. If a
site ever shows this to be wrong, a per-person setting is one check and no
message.

## 5. Pledge to broker

### Connection and sign-in

pledge opens a TLS connection to the broker whenever the machine is awake and
checks the broker's TLS certificate as a service does. It signs in with the
person's connection key, with an SSHSIG over a document, so that the key is
used as every other key in the system is and the broker needs no second
mechanism (a client certificate would need a second form of key and a second
CA).

pledge speaks first, within 10 s of connecting, so that the broker can tell
this connection from a service's (section 4):

```json
{"schema_version":1,"type":"hello"}
```

The broker answers with a challenge:

```json
{"schema_version":1,"type":"challenge","nonce":"q3V0w9h1..."}
```

The nonce is 32 random bytes, base64. pledge answers with a message that
carries a **connection document**, a signed document of the system:

```json
{"schema_version":1,"type":"signin","doc":"eyJ2IjoxLCJ0eXBlIjoiY29ubmVjdGlvbiIs...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K..."}
```

where `doc` is the bytes of

```json
{"v":1,"type":"connection","person":"kim","nonce":"q3V0w9h1...","tls":"Zk0r..."}
```

| Member | Meaning |
|---|---|
| `person` | who signs in: a name as the site project has it |
| `nonce` | the one the broker sent on this connection: exactly 32 bytes, base64; anything else is refused |
| `tls` | 32 bytes exported from this TLS connection (RFC 5705, label `EXPORTER-procession-connection-v1`, no context), base64. It ties the signature to this connection, so that it cannot be carried to another |

A writer writes the members in the order shown. No reader depends on the
order: it verifies the bytes as received. `tls` is exactly 32 bytes as well.
The document is at most 1 KiB.

Namespace `connection-v1@procession`; the key is the person's connection key, a
plain key, not certified (`approvals.md` section 5 certifies the two approval
keys only). Key types are Ed25519 and ECDSA P-256, as for every key
(`approval-formats.md` section 3.1); the broker refuses a sign-in with another.
The broker verifies against the connection key the site project has for
`person` and checks nonce and `tls`. There is no time in the document:
freshness is the nonce, which the broker made for this connection and accepts
once, for 30 s by its own timer. On success:

```json
{"schema_version":1,"type":"ready"}
```

then, in this order: the **standing** (below), every carried document it holds
(the services' entries), then every request that waited (below). On failure:
`error` with `signin`, and close. After the signature verified, a sign-in is refused with `error`
`blocked`, and closed, for a blocked person and for a blocked connection
key. A blocked approval key does not stop a sign-in: it appears in
`blocked_keys` of the standing.

**A block on a live connection.** A person who becomes blocked gets the
standing with `blocked: true` and stays connected, so that the block arrives
signed; the next sign-in is refused. A connection whose own key becomes
blocked is closed with `error` `blocked` at once.

**A person who stops being active.** `directory.json` can change while the
broker runs. A connection whose person it no longer has in `active` is closed
with `error` `signin`, and the next sign-in is refused with it.

**A broker that cannot vouch still lets a pledge in.** While the broker has no
valid certificate of its own, or no usable directory data (who is active and
who is in which group: `directory-stale`, section 3.7), it sends, in place of
the standing,

```json
{"schema_version":1,"type":"not-ready","reason":"certificate"}
```

and the connection stays open. `reason` is required and is `certificate` or
`directory`; if both hold the broker says `certificate`, since without its
certificate it could not sign a standing anyway. A sender writes only these
two. A reader takes any other word as `not-ready` with the reason unknown,
keeping nothing of the word: a later reason must not break an older pledge.
The two are one state for a pledge, with the reason kept for its record and
for what the person is told. On it only what restricts is served: `withdraw`
is taken and answered as always, and nothing that permits (a registration is
answered `not-registered` with `unavailable`). When the certificate becomes
valid, or the directory data usable again, the broker sends the standing
without a new sign-in, followed by the carried documents and every waiting
request, as at sign-in. The standing's `n` does not start again: it continues from the last standing of
this connection, and pledge keeps the last `n` while it has no standing. A
pledge that is connected when the certificate ends
or the directory data becomes unusable is told `not-ready` once on its connection,
and the same holds from then. pledge treats `not-ready` as connected without a
verified standing: it issues nothing, keeps the restrictions it has on disk,
tells the person once that the broker cannot currently vouch, and does not
connect again in a loop. On entering the state it closes the dialogs it has
open for requests that came through the broker, answers none of them and
stores no answer; they are delivered again with the standing if their
deadline allows. It cannot verify what such a broker says beyond TLS,
and need not: everything it accepts in this state is a restriction or nothing.

**Between `hello` and a completed sign-in a peer hears one answer whatever it
sends**: `error` with `signin`, and the close. That holds for a message of a
type the broker does not know, for one that is not expected here, and for a
line that is not JSON; `malformed-line` is not said in this phase, so that
nobody who has not signed in can sound out what the broker understands. (A
line that is too long is still `line-too-long`, and silence is still
`timeout`.)

A person has one live connection per connection key. A second sign-in with the
same key closes the first with `superseded`.

**What the sign-in is for**: it decides who is sent the requests of a person (so a
stranger cannot read them) and whose withdrawals the broker takes from
this connection. It is not proof that an approval is the person's: that is the
approval's own certificate, checked by the service. A thief with the connection
key (no presence check) can read requests and withdraw delegations; it cannot
approve, and cannot make a delegation: a certificate that registers must have
been signed by the person's delegation key (below).

### What goes from the broker to pledge

**Requests** are `submit` (3.2), as the service submitted them. pledge checks
everything of its own (`p-ledge/SPEC.md` section 4): call, delegation, deadline,
request signature under `<service>@<host>`, and the person (`unknown-delegation`
for a call whose person is not this pledge's). That the broker checked as well is
not a reason to skip any of it. pledge answers with `answer` (3.3).

**The standing**, in the broker's own name. One message that says, completely
and every time, what the broker holds for this person: no increments, so a missed
message cannot leave pledge with a half view, and a reconnect needs nothing but
sending it again.

```json
{"schema_version":1,"type":"notice","doc":"eyJ2IjoxLCJ0eXBlIjoic3RhbmRpbmciLCJ0byI6ImphbiIs...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K..."}
```

with `doc` the bytes of

```json
{"v":1,"type":"standing","to":"kim","nonce":"q3V0w9h1...","n":0,"at":"2026-11-18T10:15:00Z","blocked":false,"blocked_keys":[],"withdrawn":["SHA256:Qm3..."],"certificates":["ssh-ed25519-cert-v01@openssh.com AAAAIHNzaC1lZDI1NTE5LWNlcnQtdjAxQG9wZW5zc2guY29t... kim:confirmed"],"groups":["ops","rt"]}
```

| Member | Meaning |
|---|---|
| `to` | the person |
| `nonce` | the nonce of the sign-in this connection began with: the standing is for this connection and no other |
| `n` | a counter: `0` in the first standing after the sign-in, rising by one with each later one on the same connection. It never starts again on a connection: the first standing after a `not-ready` continues from the last one before it. pledge accepts a standing only on the connection it was made for (its `nonce` is that connection's) and only if `n` is greater than the last one it accepted, so a repeated or older one changes nothing |
| `at` | the time the broker made this standing, UTC to the second. It is the broker's clock and is shown, never used to decide anything: no standing is refused or preferred because of `at` (which one is current is decided by the connection, its nonce and `n`), and it does not make a standing valid for any length of time. It lets pledge say "as of" for the restrictions it keeps on disk and for the groups it shows from disk |
| `blocked` | an administrator blocked the person |
| `blocked_keys` | fingerprints of this person's keys an administrator blocked, `SHA256:...` as `ssh-keygen -l` prints them |
| `withdrawn` | identifiers of delegations an administrator withdrew and that have not ended. The broker forgets an ended one |
| `certificates` | the person's current certificates for the approval keys, as the issuer (whoever holds the approvals CA's key) made them and the site's data gave them to the broker (required, may be empty) |
| `groups` | the names of the person's groups, from `directory.json` (required, may be empty) |
| `client_release` | the release of pledge the site has pinned, `{"tag": ..., "sha256": ...}` in the site bundle's forms (`approval-formats.md`, section 10), from the broker's settings. Left out when they name none. It decides nothing: pledge tells its person |

Every member but `client_release` is required; a standing that lacks one is
refused, as one with an unknown member is. The lists are sets: a writer writes
each entry once, sorted; a reader does not depend on the order and refuses a list with a duplicate, which
can only be a writer's fault. A standing is at most 64 KiB. The receiver
verifies the signature first and reads the document only then.

Namespace `broker-v1@procession`, signed with the broker's key. It is a new
namespace on purpose: the broker's key also signs clearances, and a signature of
the one must never verify as the other. pledge accepts a standing only if it
verifies as `broker`, `to` is its own person, `nonce` is this connection's and
`n` is higher; otherwise it ignores it and records that. **No clock is
involved.** A standing carried off a connection and shown on another carries
the wrong nonce.

How pledge uses it:

- `blocked`, `blocked_keys`, `withdrawn` (delegations are known by their
  identifier, the SHA-256 fingerprint of the agent's public key as
  `ssh-keygen -l` prints it, `SHA256:...`, here, in the register and in
  `withdraw`): it stops asking and signing for the
  person, for that key, for those delegations, at once, and refuses what is
  waiting (`blocked`, `delegation-withdrawn`). These only restrict. The absence of
  one, in a *newer* standing, lifts it.
- `certificates`: pledge accepts a certificate **only** after verifying it
  against the approvals CA's key itself, for its own key and the right name
  (`<person>:confirmed` or `<person>:automatic`). The broker's signature on the
  standing is not what makes a certificate good; the CA's is. The broker does not
  renew or issue anything: it carries what it was given.
- `groups`: only to offer them to the person when they start an agent. They
  decide nothing: R3 is enforced by the broker's R10 at every request. The
  broker's data for them is `directory.json`, beside the site file: its
  writer differs by the kind of site, and the broker reads the one form. If it names no group for the
  person, `groups` is empty and nothing else changes.

The broker sends a new standing whenever any of these changes (an
administrator's block, a withdrawal, new data, including a refresh of the group
memberships), and always at sign-in. **Nothing in it depends on how often the
site's data is converged, and nothing scheduled does**: what an administrator does
at the broker reaches a connected pledge at once, and a pledge that was away gets
it before its first request.

**Signed documents the broker did not sign.** The connection carries documents
that someone else signed and the broker cannot alter. `carried` has one, with
the namespace it was signed in. One kind exists; pledge ignores a `carried` in
any other namespace. (A second one, the list of hosts' keys, is dropped:
`approval-formats.md`, section 6.1.)

**A service's entry** (`approval-formats.md`, section 13), signed by the
service. Its `carried` has a third part, `host_cert`, which is there exactly
when the namespace is `service-v1@procession`:

```json
{"schema_version":1,"type":"carried","namespace":"service-v1@procession","doc":"eyJ2IjoxLCJ0eXBlIjoic2VydmljZSIs...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K...","host_cert":"ssh-ed25519-cert-v01@openssh.com AAAA..."}
```

The broker sends every entry of its list to every pledge that has its standing:
all of them after the standing, at every sign-in and whenever it can vouch
again, one message each; and one at once when it has kept a new one. No message
says that an entry has left the list. pledge verifies each on a thread of its
own, so that neither the connection nor a dialog waits, and judges a request
after the entries that came before it on the connection; what it keeps of them,
and for what it uses them, is `crates/p-ledge/SPEC.md`, section 4. A pledge
without the site's SSH CA in its configuration ignores every `carried`. That
pledge has the hosts' keys from entries is decided in
[host-keys-reach-pledge-as-ssh-host-certificates](adr/host-keys-reach-pledge-as-ssh-host-certificates.md).
**Tempting:** a pledge that uses an entry, its URL or the key its certificate
certifies because the broker kept it. The broker verified it against its site
file; for pledge an entry is good only once pledge has verified it against the
site's SSH CA, which the broker does not have.

**The site CA's revocation list** (`approval-formats.md`, section 15), when the broker's setting `tls_crl` names a file that holds
one. A message of its own, not a member of the standing and not a `carried`: the list is signed in X.509, not in an SSH signature,
and the broker's signature adds no trust to it.

```json
{"schema_version":1,"type":"tls-crl","crl":"-----BEGIN X509 CRL-----\nMIIB...\n-----END X509 CRL-----\n"}
```

`crl` is one string with line feeds, the PEM block as the file has it (at most 16 KiB of DER). The broker sends it to every pledge
it vouches for, after the standing and every service's entry, at every sign-in and whenever it can vouch again, and once to each
when its file changed (it reads the file again at most once a minute, when it is another file than it read). It judges only the
form (section 15, points 1 to 4), and sends no list that failed it: a file that fails the form is not taken, the list it held
stays, and one line goes to its standard error. pledge verifies the list itself under the TLS root and **keeps the one of the
highest `CRLNumber`**: a list of another key, a list that is not well formed, and a list of an equal or lower number are not kept,
the held one stays, and the record says why (`tls-crl-refused`, `tls-crl-ignored`). The message says nothing of whether a
certificate is revoked; it carries a document. An older pledge answers it with `error` `unknown-type`.

### What goes from pledge to the broker

pledge's `answer` (3.3) for each request, and `cancel` (3.4) for one it no
longer wants (the broker sends `cancel` to pledge, never the reverse). The other messages
are bound to the connection, and none is signed except what is a signature by
nature (the approval inside an `answer`).

- **`answer`.** For `approved` the broker builds the service's `answer` with its
  clearance:
  `{"v":1,"type":"clearance","request":"<hash>","approval":"<hash>","at":"<now>"}`
  (formats section 6), signed with the broker's key in `clearance-v1@procession`.
  `at` is when the approval came back. The clearance is over the request's hash
  and names the approval it cleared: `approval` is the hash of the armoured
  approval signature as pledge made it. The service checks that it is the
  approval it holds. For the other results it builds the corresponding
  `answer` with `by` `pledge`.
- The request must be one the broker put to **this connection's person** and
  still holds; others are ignored and logged (3.6). After the answer the broker
  forgets the request and, apart from the wait for an `ack` (section 4), the
  approval.
- **What the broker checks of an approval**: that `approval` decodes to an
  armoured SSHSIG (`p-act`: `looks_armoured`) and that the key that signed is
  not one of the person's blocked keys, read from the certificate inside the
  signature. Both are plain reading, not verification: an approval with a forged
  certificate would be refused by the service. It does **not** verify the
  approval and never writes "approved" for it in its log (it writes "approval
  returned"): that word is the service's to say, and a log or an answer that said
  it would invite a service to rely on it. The log holds hash, times, person,
  host, service and result code; no parameters, no claim.

**Delegations.**

```json
{"schema_version":1,"type":"delegation","cert":"ssh-ed25519-cert-v01@openssh.com AAAA... kim"}
```

`cert` is the agent's certificate, the text of the public certificate. What
authorises a delegation is the certificate itself: it is signed by the person's
delegation key, with a presence check at the issuing. The broker reads and checks
it with `p-act`, against the **person's delegation key from the site project**:
the issuer is that key and no other, the rules are those of
`approval-formats.md` section 3.1 (the person as the only principal, the groups
only in `groups@procession`, no extension but that and `grant@procession`, whose
value the broker does not read, no critical option, Ed25519 or
ECDSA P-256), and the validity is at most 24 hours. It registers the delegation
under its identifier, the SHA-256 fingerprint of the agent's public key, with the
person, the end and the groups read from the certificate (`crates/p-age/src/register.rs`).
What pledge says about groups is never used; there is no such member.
Registering a certificate that is known **changes nothing**: a withdrawn
delegation stays withdrawn, an ended one stays ended.

The registration is authenticated by the sign-in and by nothing else; there is no
second signature. The answer is
`{"schema_version":1,"type":"registered","delegation":"SHA256:..."}` or
`{"schema_version":1,"type":"not-registered","delegation":"SHA256:...","reason":"..."}`
(reasons, a closed list: `bad-certificate`, `too-long`, `not-yours`, `blocked`,
`unavailable`). `unavailable` says that the broker could not take the
registration now and nothing about why; the connection stays open, the
delegation is not registered, and pledge does not try again by itself.

A certificate that breaks `approval-formats.md` section 3.1 in its form has no
fingerprint to answer under, so the answer to it is `error` `malformed-line`.
`not-registered` is the answer to a well-formed certificate that the broker
does not take into the register.

**Withdrawals.**

```json
{"schema_version":1,"type":"withdraw","delegation":"SHA256:Qm3..."}
```

The broker ends the delegation if it is this person's. It stops passing on
requests under it, and the requests of it that are waiting are answered `refused`,
`delegation`. A withdrawal only restricts, which is why the sign-in is enough to
take it. The broker answers

```json
{"schema_version":1,"type":"withdrawn","delegation":"SHA256:Qm3...","stored":true}
```

`stored` is `false` when the withdrawal is in force in the broker's memory but
could not be written to its register (`crates/p-age/SPEC.md`). pledge writes
that into its record with the withdrawal, and sends the withdrawal again at
every sign-in, and at most once a minute on a standing connection, until the
answer says `true`. A withdrawal changes nothing the second time, so repeating
it is safe. A `withdraw` for a delegation the broker does not know, and one for
a delegation that is another person's, get the same answer, `withdrawn` with
`stored` `true`, alike byte for byte, and change nothing at the broker: silence
could be told apart from an answer and would leave an honest pledge repeating.
The broker logs the second case for the administrator, since an honest pledge
never sends one. The person is asked nothing: pledge itself refuses every request
under a withdrawn delegation, whatever the broker remembers.

**Keeping the connection.** pledge sends `{"schema_version":1,"type":"ping"}`
every 30 s while it sends nothing else. The broker answers every `ping` with
`{"schema_version":1,"type":"pong"}`. The broker closes a connection on which
it has received nothing for 90 s (the silence; `error` `timeout`). pledge
closes and reconnects when it has received nothing for 90 s: a path that
died without a word is noticed from either side.

### Reconnect, and requests that waited

- The broker holds, per person, the requests that passed its checks and have
  not been answered, **in memory**, each until its deadline. It puts one to the
  pledge when the pledge is connected, and keeps it as waiting until the answer
  comes, a `cancel` arrives or the deadline passes, whether or not it wrote it to
  a connection: a write into a connection whose machine fell asleep is not a
  delivery.
- **On every sign-in** the broker sends the standing, the carried documents,
  and then **all** waiting requests as `submit`, in the order they arrived,
  **again**, including those it had written to the old connection. A request
  whose deadline has passed is not sent and not kept.
- **pledge's side is idempotent** (3.7): a request it already knows by hash is
  not shown again; if it holds a stored answer, it sends that answer again; if it
  is asking the person, it does nothing. A request it refused for a passing
  condition is decided anew. The refusal `call-used` is for a *different* request
  under a call's identifier that was approved or declined.
- pledge reconnects with a delay of 1 s, doubled up to 60 s, with jitter, and at
  once when the network or the sleep state changes. Nothing carries over: every
  connection signs in anew.
- Three endings are not an ordinary loss, and pledge does not start again at
  1 s after them. Told `superseded` on its current connection, it knows that
  another program signed in with its key: it records that, tells the person
  once, and reconnects only at the 60 s ceiling, so that two pledges with one
  key do not throw each other out for ever. `error` `signin` or `blocked` at
  sign-in likewise: recorded once per entering, the person told once, tried
  again at the 60 s ceiling. `blocked` heard this way is kept as a
  restriction, like one from a standing; `signin` changes nothing kept.
- The per-agent limit counts requests that are waiting (not answered, not
  expired), whether or not delivered. A `submit` of one the broker already holds
  does not count twice.

## 6. Who signs, who verifies

In the manner of `approval-formats.md` section 7. `<person>`, `<service>`,
`<host>` are filled in from what is being verified.

| Message | Signed by | Namespace | Verified by | Under the name | Against |
|---|---|---|---|---|---|
| `submit` (`request`, `request_sig`), on all three hops | the service's key, certified by its host's key | `request-v1@procession` | the broker **and** pledge (on `service.sock`: pledge) | `<service>@<host>`, from the call inside (`<service>` is the catalogue type's name; one of a type per host) | the host's public key |
| `signin` (`doc`, `doc_sig`: the connection document) | the person's connection key | `connection-v1@procession` | the broker | `<person>` | the person's connection key, site project |
| `answer`'s `approval` | the person's confirmed or automatic approval key, certified by the approvals CA | `approval-v1@procession` | **the service** (the broker only reads it) | `<person>:confirmed` or `<person>:automatic` | the approvals CA's key |
| `answer`'s `clearance`, `clearance_sig` | the broker's key, certified by the approvals CA | `clearance-v1@procession` | the service | `broker` | the approvals CA's key |
| `service`, and the `carried` that has it on (`doc`, `doc_sig`: the entry) | the service's key, certified by its host's key | `service-v1@procession` | the broker **and** pledge | `<name>@<host>`, from the entry | the key `host_cert` certifies |
| an entry's `host_cert` | the site's SSH CA | (a certificate) | the broker and pledge | `<host>`, one of its principals | the broker: the host's key in the site file, which it must certify; pledge: the site's SSH CA, from the site bundle |
| `notice` (`doc`, `doc_sig`: the standing) | the broker's key, certified by the approvals CA | `broker-v1@procession` | pledge | `broker` | the approvals CA's key |
| a certificate in the standing | the approvals CA | (a certificate) | pledge | its own key and `<person>:confirmed` / `:automatic` | the approvals CA's key |
| `delegation`'s `cert` (a certificate, not a signature) | the person's delegation key | (a certificate) | the broker, with `p-act` | the person, as its only principal | the person's delegation key, site project |
| the messages themselves, and `answer` without approval (`declined`, `refused`, `expired`), `cancel`, `withdraw`, `ping`, `pong`, `ack`, `kept`, `not-kept`, `registered`, `not-registered`, `withdrawn`, `not-ready`, `hello`, `challenge`, `ready`, `error` | nobody | none | nobody | none | TLS and, on pledge's connection, the sign-in |

Allowed-signers lines (`namespaces` are what keeps one document from
verifying as another):

```
# the broker, for a connection
<person> namespaces="connection-v1@procession" <the person's connection public key>
# services, for approvals and clearances (approval-formats.md section 7: two lines)
*:confirmed,*:automatic cert-authority,namespaces="approval-v1@procession" <the approvals CA's public key>
broker cert-authority,namespaces="clearance-v1@procession" <the approvals CA's public key>
# pledge, for what the broker says in its own name
broker cert-authority,namespaces="broker-v1@procession" <the approvals CA's public key>
# the broker, for a call (as pledge does)
<person> cert-authority,namespaces="call-v1@procession" <the person's delegation public key>
# the broker and pledge, for a service's entry
<name>@<host> cert-authority,namespaces="service-v1@procession" <the key host_cert certifies>
```
```
# each signature is base64-decoded to its armoured bytes first
ssh-keygen -Y verify -f allowed -I <person> -n connection-v1@procession -s signin.sig < connection
ssh-keygen -Y verify -f allowed -I broker -n broker-v1@procession -s notice.sig < standing
ssh-keygen -Y verify -f allowed -I <name>@<host> -n service-v1@procession -s doc.sig < doc
```

The services' lines for the approvals CA (formats section 7) list
`approval-v1@procession` and `clearance-v1@procession` each under its own
names and **not** `broker-v1@procession`; pledge's line for the approvals CA lists
`broker-v1@procession` and neither of those two. A verifier writes only the
namespace it is verifying. So a standing never verifies as a clearance, and the broker's key
cannot be made to say anything to a service that it did not say as a
clearance.

`broker-v1@procession`, `connection-v1@procession` and `service-v1@procession`
are on no service's line.

## 7. Checked against the specification

Each message was read for two questions: what must the receiver not believe
because it came from the broker, and could the message tempt an
implementation to believe it.

**"What it must not be able to do" (SPEC)**

- *Release an action.* A service acts only on an approval that verifies with
  the approvals CA's key under `<person>:...`. No message gives the broker a way
  to produce one: it holds no such key, and `answer`'s `result` is
  information only (3.6). **Tempting:** a service that reads
  `"result":"approved"` and acts; a service that accepts a clearance without
  an approval, or with another approval than the one the clearance names
  (`approval`, the hash of the armoured signature). Each is a defect.
- *Say who a person is.* The sign-in names the person for routing only. The
  person's certificates in the standing are verified by pledge against the CA;
  the broker's signature does not make them good. The broker verifies no
  approval, so nothing at the broker can later be read as "the broker found
  this to be the person's". **Tempting:** pledge accepting a certificate or a
  person's name because it came in a signed standing; the broker logging
  "approved". Neither is allowed.
- *Put a foreign request in front of a person.* The `submit` toward pledge
  carries nothing of the broker's, and pledge repeats every check (R6, R8), including
  `unknown-delegation` for a request that is for another person. **Tempting:** pledge
  skipping the call's check because "the broker checked check 2". The broker's
  checks are a filter in front of pledge's, never a substitute.

**"What it is trusted for"**

- *Blocks and withdrawals* travel in the standing and only restrict; a taken
  over broker can lift them by sending a newer standing. That is in the
  threat model ("blocks are gone") and not new. pledge's own register of
  delegations stays what decides which calls it accepts: `withdrawn`
  can only add.
- *Limits and queue:* memory only, to each deadline. A taken over broker can
  hold requests back (refuse everything: in the model) but cannot alter one:
  the service's signature covers it.

**"Who checks what"**

| Check of the table | Where it is in this proposal |
|---|---|
| delegation registered, not ended, not withdrawn (broker, pledge) | broker: refusal `delegation`; pledge: `unknown-delegation`, `delegation-ended`, `delegation-withdrawn`; withdrawals by `withdraw` and `standing.withdrawn`, which add to pledge's own record |
| call names this service, deadline (service, pledge) | not the broker's. The broker's check 0 only bounds what it holds |
| identifier not used (pledge) | pledge only; its stored answers (3.7) make a re-delivery harmless |
| request signed by a certified service, names agree (broker, pledge) | `bad-request`; both verify the same bytes under the same name |
| person enabled, not blocked, R10 (broker) | `person`, `not-entitled`; no other message gives pledge a way to decide these |
| limits on asking (pledge) | pledge's; the broker's per-agent count is the site's setting |
| mode from rating and ceilings (pledge) | not here: the request carries the rating, pledge decides |
| approval over this request, by the person (service) | the broker does not check it (section 5); it is in `answer` as bytes, which the broker only decodes |
| approval key fits the rating (service) | the service's; the broker cannot know |
| at the moment of acting: deadline, single use (service) | the service's |
| clearance fresh and by `broker` (service) | the clearance is a separate signed document; `at` is when the approval came back; `approval` names the approval it cleared, and the service checks that it is the one it holds |
| what is the broker's word is signed by its key (pledge) | the standing, in its own namespace |

## 8. Dependencies


Chosen conservatively. A line-based protocol over TLS needs a TLS
implementation and a JSON parser; the broker, with two kinds of connection
and many waiting requests, also an async runtime. The table is the broker's
(`crates/p-age/Cargo.toml`). pledge's side has no runtime: one thread with
blocking `rustls` (0.23, `ring`, TLS 1.3 only) and `rustls-pki-types`
(`crates/p-ledge/Cargo.toml`; `tokio` and `tokio-rustls` are there for its
tests against the broker's own code). The service's side is not built.

| Crate | Choice | Why |
|---|---|---|
| `tokio` 1 | features `rt-multi-thread`, `net`, `io-util`, `time`, `sync`, `macros`, `signal` | what the workspace already uses elsewhere; two kinds of connection and many waiting requests are what an async runtime is for. No `tokio-util`: a line reader with a limit is a few lines on `AsyncBufReadExt` |
| `rustls` 0.23 | `default-features = false`, features `ring`, `std`; **TLS 1.3 only** (no `tls12`) | memory-safe, no system library, both ends are ours so there is nothing to be compatible with. Also gives `export_keying_material` for the sign-in's binding |
| `tokio-rustls` 0.26 | `default-features = false`, feature `ring` | the glue, with nothing else |
| `ring` (through rustls) as provider, **not** `aws-lc-rs` | | `aws-lc-sys` needs a C and CMake toolchain; `ring` has the shorter build and the smaller tree. Both are in the registry here |
| `rustls-pki-types` | feature `std` | reading PEM certificate and key files (its PEM support replaces `rustls-pemfile`, which is no longer maintained) |
| `serde`, `serde_json`, `base64` | | as `p-act` has them; the messages are parsed with `serde_json` and the signed bytes handled as in `p-act` |
| dev: `rcgen` 0.14 (`ring`, `pem`) | | a test root and server certificate |

Not chosen: `axum`, `hyper`, `tower`, `h2` (HTTP: no use for it here, and
`atticus-server` uses axum for its old protocol, which is HTTP); `sqlx` and
any database (the broker's storage is the register, blocks and a log, and the
queue is memory); `native-tls` and `openssl` (a system library, and different
behaviour per machine); `tokio-tungstenite` (WebSocket: a framing this
protocol does not need). The register and the blocks go to a file the broker
rewrites atomically; that is not a dependency either.

**Mutual TLS is not used** for pledge: the connection key is an SSH key, the
sign-in is the system's own mechanism, and a person's key in key hardware
would otherwise need an X.509 form of it too.

**Two anchors, each for one purpose** (`approvals.md` section 5). The approvals CA's
key says **who signed what**: persons and the broker (which key is a host's is
said by a third anchor, the site's SSH CA). The TLS root is only for **reaching** the broker and the services: it keeps a
stranger from standing in their place on the network, and decides nothing that
is signed. Every site has a certificate authority for its hosts, and there is
one TLS root per site (`approvals.md` section 10); a pinned certificate is not
used. An SSH CA key cannot verify an X.509 server certificate, so they are two
small files that the provisioning writes.

## 8a. What the broker never says

Where a service is reached. The addresses an agent sends its calls to come
from the person's own file or options, or from what a service signed of itself
and pledge verified. The broker is not
trusted for where anything is, so it says nothing of its own about it, and no
message in its name that does is to be added. What it carries is what each
service said and signed of itself, its entry (section 5), of which a pledge
believes nothing that it has not verified itself.

## 9. Open, decided, and for p-act

**Decided by the designer, followed here:**

- G1: `connection-v1@procession` with the TLS binding, and `broker-v1@procession`
  with one always-complete standing, are in. `delegation-v1` and a proof by the
  agent's key are not: the certificate authorises a delegation (section 5).
- G2: pledge's answer is final to the deadline, from a store on disk (3.7).
- G3: the broker holds an answer in memory until `ack` or the deadline (section 4).
- G4: the deadline is check 0 (`deadline`, 3.7). G5: two anchors (section 8).
- G6: the certificate's person and groups (`approval-formats.md` section 3.1).
- G8: no clock; the standing is tied to the connection by nonce and counter.
- G10, G11: `cancel` in the exchange; `schema_version` and `v` (section 1).
- G12: the numbers on the open port are the table of section 4; there is no
  limit per person and none in total on held requests, for the reason given
  there.
- How group memberships reach the broker: `directory.json` beside the site
  file, on every kind of site.
- The dependency choice (section 8).

**Open:**

- **G9. Several devices per person** (`approvals.md` section 9). The sign-in names
  the person and a key; requests go to the one live connection of the person. A
  second device needs a rule (all? the first to answer?) and a connection key per
  device. Not designed, not closed off.

**What `p-act` needs for this** (the codec for section 3 lives there): the types
and the bounded line reader for `submit`, `answer`, `cancel`, `error`, the
closed code lists with `unknown`; the clearance members as configuration;
parsers for the connection document and the standing; reading and checking an
agent's certificate (issuer, section 3.1 rules, validity, its identifier as
`SHA256:...`); the fingerprint of the key behind a signature, for blocks (G7).

**Section 3 is the shared exchange** and is written to be lifted as it stands:
`submit`, `answer`, `cancel`, `error`, the reasons, the rules for every receiver.
The transports are the table of section 2, section 4 and section 5.
