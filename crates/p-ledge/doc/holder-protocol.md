# The key holder protocol: what pledge and its key holder say to each other

*Explanation.*

This page fixes, byte for byte, what `pledge serve` (the reader) and a key
holder process exchange. A key holder written against this page alone, in any
language, works with pledge. The holder in files (`pledge key-holder`,
[`../src/holder.rs`](../src/holder.rs)) speaks it, and the examples in
section 9 are checked against that code by the test
`the_bytes_on_the_pipe_are_those_of_the_page`.

Where a rule comes from is given in brackets: an ADR draft by its file, the
tracker item `port-mg0` by its name, or "chosen here" for what section 10
lists as chosen on this page.

## 1. The parts

- **pledge** (the reader) parses and decides; it holds no private key of this
  protocol ([`../SPEC.md`](../SPEC.md) section 7; the VPN key with keys in
  files, section 2 there, is none of it).
- **The key holder** holds the keys, signs what it is given and parses
  nothing that pledge did not frame for it. It never looks inside the data it
  signs and never reads the description stored with a key (`meta`).
- On a Mac there are two holders, one for keys that ask for the person and
  one for keys that do not; each speaks this protocol and answers one call at
  a time ([`../adr/mac-process-split.md`](../adr/mac-process-split.md)).
  Starting and choosing them is not part of this page.

## 2. Transport

The same bytes cross one of two transports, and `config.json` says which
([`../SPEC.md`](../SPEC.md) section 8)
([`../adr/mac-holder-binds-each-request-to-pledge.md`](../adr/mac-holder-binds-each-request-to-pledge.md),
"The transport"):

| Transport | For |
|---|---|
| a socket to a child pledge starts | the holder in files, and the fake of the Mac holder |
| XPC to the Mac holder's service | the key holder for a Mac |

Sections 3 to 9 are version 1 over either.

### The socket to a child

- pledge starts the holder as a child process. Requests and replies cross one
  connection of a Unix stream socket that no path leads to: pledge writes a
  request to it, the holder writes the reply back. Nothing else carries a
  key, a signature or prompt words: no file, no argument, and no socket
  another process can reach (`port-mg0`, plan section A, L1).
- pledge makes the socket before it starts the holder, for each holder one of
  its own:
  1. it makes a directory of mode 0700 below its socket directory, under a
     name from the system's random source;
  2. it binds a listening socket in it and connects to that socket;
  3. it checks that the listener is its own process, by the peer's process id
     (`SO_PEERCRED` on Linux, `LOCAL_PEERPID` on a Mac); if it is not, no
     holder is started;
  4. it removes the path and the directory;
  5. it starts the holder with the listening socket as standard input, and
     closes its own copy of the listening socket, so that a holder that ends
     before it accepts ends the connection too.
- The holder accepts **one** connection on its standard input, closes the
  listening socket, so that no second connection is ever accepted, and serves
  that connection. A standard input that is no listening Unix socket ends the
  holder with status 2, before it touches a key. Its standard output is not
  used.
- The holder may write lines of diagnosis on its standard error, which pledge
  passes through. They never carry a private key, a key handle or a
  signature (chosen here).
- The command line that starts a holder is not part of this protocol.
- The holder in files checks no caller: its keys are files any program of the
  account can read ([`../SPEC.md`](../SPEC.md) section 8). The fake answers
  any caller. The key holder for a Mac does not take this transport.

### XPC to the Mac holder's service

- The holder is a `launchd` service of the person's session with two Mach
  service names, `<holder identifier>.asking` and
  `<holder identifier>.automatic`, one process each. pledge starts no
  process: it connects to both.
- **One frame per message.** Each XPC message is a dictionary with one key,
  `frame`, whose value is data: exactly the bytes of one frame (section 3),
  its length included. A message of any other form cancels the connection.
  Both sides send with `xpc_connection_send_message`, never the reply form,
  so that stop can follow a request; messages on one connection arrive in
  order.
- **The holder serves only messages XPC let through against pledge's
  requirement**, which XPC checks against the sender of the message
  (the ADR, "What identifies pledge"). A message that does not satisfy it is
  never delivered, and the holder cancels that connection.
- **pledge takes only what satisfies its requirement on the holder**, set on
  each connection before anything is sent: its own team and the holder
  identifier ([`../SPEC.md`](../SPEC.md) section 8). XPC checks what a side
  receives, so pledge's first message, the version request, reaches whatever
  serves the name; the reply of a program that does not satisfy the
  requirement is dropped, and the connection ends.
- pledge waits 10 seconds for the reply to the version request, in which
  `launchd` starts the program. Where section 8 has pledge end the holder's
  process, here it cancels the connection.
- **The end of either side** is the connection's end, invalid or interrupted,
  and section 7 holds: a holder that ended is a holder that died. pledge does
  not connect to it again, although `launchd` would start the program again,
  and sends nothing more on the connection.
- The holder's lines of diagnosis go to its standard error and the unified
  log, not through pledge. They never carry a private key, a key handle or a
  signature.

## 3. Encoding

The types are those of SSH (RFC 4251 section 5), as the holder format already
used them:

| Type | Bytes |
|---|---|
| `byte` | one byte |
| `uint32` | four bytes, most significant first |
| `int64` | eight bytes, two's complement, most significant first |
| `string` | a `uint32` length `n`, then `n` bytes |
| `text` | a `string` whose bytes are UTF-8 |

**Frame.** Every message, either way, is a `uint32` length `N`, then `N`
bytes. `1 <= N <= 262144` (`MAX_MESSAGE_LEN` of the SSH agent code, which the
holder format has always used). The first of the `N` bytes is the message
type; the rest is the payload. A frame of length 0 or above the limit is a
broken frame (section 7). A request of an unknown type, or whose payload has
bytes left over or missing, or a value outside its range (a timeout of 0, a
protection or purpose not in section 4.1) gets an error reply, and the holder
goes on. A reply that does not read is broken (section 7).

A **request** goes from pledge to the holder; its type is an operation
(section 4). A **reply** goes from the holder to pledge; its type is a
status:

| Status | Payload |
|---|---|
| `0` ok | the operation's answer (section 4) |
| `1` error | UTF-8 text, the rest of the frame (not a `string`): why the request could not be carried out. For pledge's log only; pledge never shows it as a reason to the person |

An error reply means "this request was not carried out and nothing was asked
of the person". Every ending that involved the person, or could have, is an
ok reply with an ending (section 5).

## 4. Operations

| Type | Operation | Request payload | Ok payload |
|---|---|---|---|
| `5` | version | `uint32` the version pledge speaks | `uint32` the version the holder speaks, `byte` asks |
| `1` | list | (none) | `uint32` count, then per key: `string` public blob, `string` meta, `byte` protection, `byte` purpose, `byte` state |
| `3` | create | `text` key type, `string` meta, `byte` protection, `byte` purpose | `string` public blob |
| `2` | sign | `string` public blob, `string` data, `text` words, `uint32` timeout | ending (section 5); for `done`, a `string` signature follows |
| `6` | check | `text` words, `uint32` timeout | ending, never `key-ended` |
| `4` | retire | `string` public blob, `text` words, `uint32` timeout | ending, never `key-ended` |
| `7` | stop | (none) | never answered |

### 4.1 Values

- **Public blob**: the SSH public key blob, `string "ecdsa-sha2-nistp256",
  string "nistp256", string point` with the 65-byte uncompressed point, or
  `string "ssh-ed25519", string key` (32 bytes). A key is named by its blob
  in every request.
- **Signature** (in `done` of sign): the SSH signature blob, `string type,
  string body`; for P-256 the body is `string mpint r, string mpint s`
  (`port-mg0`, "Facts the build relies on"; `KeyStore::sign`).
- **Key type** in create: `ecdsa-p256` or `ed25519`. A holder in hardware
  makes `ecdsa-p256` only (the Secure Enclave makes P-256 keys only,
  `port-mg0`) and answers `ed25519` with an error.
- **Meta**: bytes the holder stores with the key at create and returns
  unread in list. pledge writes its description of the key's purpose there.
- **Protection** (chosen per key at create, never changed): `0` none: the key
  signs without asking; `1` presence: every signature asks the person (Touch
  ID, or the login password where Touch ID is not possible or fails). There
  is no other value: no key is made with Touch ID only or bound to the current
  set of fingers
  ([`../adr/mac-key-handles-and-the-identity-on-the-same-mac.md`](../adr/mac-key-handles-and-the-identity-on-the-same-mac.md)).
  Every key a hardware holder makes is usable "after first unlock, this
  device only"
  ([`../adr/mac-keys-after-first-unlock.md`](../adr/mac-keys-after-first-unlock.md)).
  list reports the protection the key was made with, from the key or from
  what the holder stored beside it, never from meta (`port-mg0`, holder
  interface 3).
- **Purpose** (chosen here): what the key is for, from the table of
  [`../SPEC.md`](../SPEC.md) section 2. The holder stores it beside the key
  and uses it only to choose its fixed words (section 6) and to refuse a
  protection that does not fit:

  | Purpose | Name | Protection that fits |
  |---|---|---|
  | `1` | bound | `0` none |
  | `2` | shared | `1` presence |
  | `3` | confirmed approval | `1` presence |
  | `4` | automatic approval | `0` none |
  | `5` | delegation | `1` presence |
  | `6` | connection | `0` none |
  | `0` | not kept (only in list, only from a holder that asks nothing) | |

- **State** (in list): `0` usable; `1` ended: the holder lists the key but
  can no longer sign with it and never will again (section 5, `key-ended`),
  or cannot have its handle now (section 5.1).
- **Asks** (in version): `1` if the holder can ask the person, `0` if it
  cannot. A holder that asks nothing makes every key with protection `0`,
  answers create with protection `1` with an error, answers check with an
  error, and lists purpose `0`. The holder in files asks nothing.
- **Words**: what the prompt shows after the holder's fixed words
  (section 6).
- **Timeout**: milliseconds, counted by the holder from when it has read the
  request. `0` gets an error reply.

### 4.2 What each operation does

- **version** must be the first request. Until a version request naming a
  version the holder speaks has been answered, the holder answers every other
  request with an error. The holder always answers with its own version, even
  when it does not speak pledge's (section 8).
- **list** returns every key the holder has, in an order of its choosing.
- **create** makes a key of the type, protection and purpose given and stores
  meta with it. A holder that asks refuses (error) a protection that does not
  fit the purpose; a holder that asks nothing refuses protection `1`.
- **sign** signs the data with the key, under the key's protection. For a key
  with protection `1` the holder raises the system's prompt with its fixed
  words and the words handed in, and signs only after the person's answer; it
  makes one fresh authentication context for this one signature and
  invalidates it before it replies, on every path; nothing outlives the call
  ([`../adr/mac-presence-check-per-signature-also-for-a-plan.md`](../adr/mac-presence-check-per-signature-also-for-a-plan.md)).
  For a key with protection `0` it signs at once and shows nothing. A blob
  the holder does not have is an error reply.
- **check** is a presence check that ends in no signature: making a key,
  admitting a program generally, a delegation's ceilings
  ([`../adr/presence-for-acts-without-a-signature.md`](../adr/presence-for-acts-without-a-signature.md)).
  The holder asks the system to authenticate the device's owner, with a fresh
  context, the fixed words for a check and the words handed in. `done` means
  the person was there and said yes. This check is enforced by the holder's
  code, not by a key.
- **retire** deletes the key. For a key with protection `1` the holder first
  signs the fixed data `pledge-holder retire v1` (23 ASCII bytes) followed by
  the key's public blob, raising the prompt as for sign, discards the
  signature, and deletes only after `done`
  ([`../adr/presence-for-acts-without-a-signature.md`](../adr/presence-for-acts-without-a-signature.md):
  retiring an asking key needs its own signature; that the holder makes it,
  and the fixed data, are chosen here). Any other ending leaves the key, and
  is the reply. A key with protection `0`, or one that has ended, is deleted
  at once and the reply is `done`. A blob the holder does not have is an
  error reply.
- **stop** ends the pending sign, check or retire (section 7).

## 5. Endings

A sign, check or retire that was carried out ends in one of these. The reply
is status `0`, then `byte` ending, then the ending's fields.

| Ending | Byte | Fields | Meaning |
|---|---|---|---|
| done | `0` | for sign: `string` signature | signed (sign); the person said yes (check); deleted (retire) |
| declined | `1` | | the person cancelled the prompt: the person's no |
| closed | `2` | `byte` cause: `1` deadline, `2` stop | the holder ended the prompt itself, at the timeout or on stop |
| cannot-ask-now | `3` | | no prompt can be raised now (the screen is locked); nothing was shown |
| failed | `4` | `byte` reason, `text` domain, `int64` code, `text` system text | not signed and not the person's no |
| key-ended | `5` | | this key can never sign again; sign only |

Failed reasons: `1` not recognised (the person tried and was not recognised;
pledge may ask once more), `2` words (the words handed in break section 6;
nothing was shown), `3` system (any other failure the system reported, or a
failure of the holder itself). For reason `2` the domain and the system text
are empty and the code is `0`. For reason `3` without a system error the
domain is `pledge-holder`, the code `0`, the text says what failed.

### 5.1 What the holder observed, and the ending it gives

An ending is read from the system's error **domain and code together**, from
one table in the holder; a code alone means nothing
([`../adr/mac-presence-check-per-signature-also-for-a-plan.md`](../adr/mac-presence-check-per-signature-also-for-a-plan.md)).
The pairs below were observed on the owner's Mac (`port-0kp`, results of
2026-11-18 and 2026-11-20, check numbers in brackets). Domain `LA` is
`com.apple.LocalAuthentication`.

| Observed | Ending |
|---|---|
| a signature | done |
| `LA` -2, "Canceled by user." (2a, 2b) | declined |
| `LA` -9, "Invalidated by client.", the holder invalidated at the timeout (2c) | closed, cause `1` |
| `LA` -9, the holder invalidated on stop | closed, cause `2` |
| `LA` -9 the holder did not cause | failed, reason `3` |
| `LA` -4, "System authentication is running.", at once behind a locked screen (10c) | cannot-ask-now |
| `LA` -1, "Application retry limit exceeded.", after wrong fingers (2d) | failed, reason `1` |
| `CryptoTokenKit` -3, "unable to sign digest" (15) | key-ended |
| the key's handle is not found where it is kept, for a key the holder lists | key-ended |
| what lies where the key's handle is kept cannot be read, or is not the holder's own | key-ended |
| -2 or -9 from any other domain | failed, reason `3` |
| any pair not in this table | failed, reason `3`, domain and code kept |

Not observed, and so not in the table: lockout after more failures, no
sensor, no finger enrolled, no interaction possible (`port-mg0`, "Not yet
observed"), and a session that is not in front: the holder of an account
that is switched out while another account is in front (fast user switching).
Whether `LocalAuthentication` answers there as behind a locked screen (-4,
then the request is cannot-ask-now, waits and is asked again within about 5
seconds after the switch) or with any other pair (then failed, reason `3`,
refused at once) is not known; no read-only command shows it. It is one request
that needs a touch, made to that account's pledge while another account is in
front, then the holder's log (about 5 minutes, for a release candidate's one
session; `a-site-per-account-on-a-mac.md`). They are failed, reason `3`, until a
hand check shows them.

A key that ended is listed with state `1` from then on.

For list the holder reads every key's handle and uses nothing of what it
read. A key whose handle is not there, cannot be read or is not the one the
holder stored with it has ended for as long as that lasts: it is listed with
state `1`, a sign with it ends `key-ended`, a retire deletes it at once, with
what lies in the handle's place (seen 2026-12-01: an item another program put
in a handle's place is refused with `NSOSStatusErrorDomain` -25293). What is
not the holder's own is no key at all: it is not listed, and a request that
names it gets the error reply of a blob the holder does not have. How the
holder for a Mac tells its own is in
[`keys-on-a-mac.md`](keys-on-a-mac.md).

### 5.2 What pledge makes of an ending

From [`../adr/mac-presence-check-per-signature-also-for-a-plan.md`](../adr/mac-presence-check-per-signature-also-for-a-plan.md)
and [`../adr/a-plan-keeps-two-steps-as-a-delegation-does.md`](../adr/a-plan-keeps-two-steps-as-a-delegation-does.md):

- **done**: the signature is used; for check, the act goes on.
- **declined**: the person's no; it counts toward muting.
- **closed**: `expired` at cause `1`, `cancelled` at cause `2`, as pledge
  asked for it. A signature that arrives after pledge sent stop is not used.
- **cannot-ask-now**: never a refusal. The request is not answered; pledge
  asks again at the latest every 5 seconds, and at its deadline it is
  `expired`; the record says why it could not be asked.
- **failed**, reason `1`: dialog and prompt are raised once more, saying the
  person was not recognised; a second failure is refused, reason
  `presence-failed`.
- **failed**, reasons `2` and `3`: refused, reason `presence-failed`, logged
  with domain and code; never guessed, never counted toward muting.
- **key-ended**: refused; the key is shown as ended in `pledge keys`, and
  later requests are not each reported as a failed presence check.

## 6. Prompt words

From [`../../../doc/adr/presence-prompt-names-what-is-asked-and-never-cuts.md`](../../../doc/adr/presence-prompt-names-what-is-asked-and-never-cuts.md)
and [`../SPEC.md`](../SPEC.md) section 11 ("the key holder always puts its
own fixed words first"):

- The prompt's text is the holder's **fixed words**, one space (U+0020), then
  the **words** handed in. Nothing stands before the fixed words.
- The fixed words are the holder's own, built into it, at most 40
  characters, chosen by the key's purpose (for a check: by the operation).
  They never come from pledge:

  | For | Fixed words |
  |---|---|
  | purpose `2` shared | `pledge (shared key):` |
  | purpose `3` confirmed approval | `pledge (approval):` |
  | purpose `5` delegation | `pledge (delegation):` |
  | check | `pledge (confirm):` |

  Keys with protection `0` show no prompt, so they have no fixed words.
- The words handed in are UTF-8, at least 1 and at most **259** characters
  (300, less 40 for the fixed words, less the space), counted as Unicode
  scalar values (Rust `chars().count()`, Swift `unicodeScalars.count`, not
  grapheme clusters), and hold no control character (U+0000 to U+001F,
  U+007F to U+009F).
- Words that break this are **never cut**: the operation ends `failed`,
  reason `2`, and nothing is shown. The holder checks them on every sign,
  check and retire, also for a key with protection `0` and in a holder that
  asks nothing, so that what fits on Linux fits on a Mac.
- What the words say is pledge's (the ADR: for a request the service, its
  host and the action; for a login the user and the host; for a delegation
  the person, the number of groups and the validity). The holder does not
  read them.

## 7. One call at a time, stop, and the end of either side

- **One call at a time** ([`../adr/mac-process-split.md`](../adr/mac-process-split.md)).
  pledge sends a request only after it has the reply to the one before, with
  one exception: stop.
- **While a sign, check or retire is pending** the holder keeps reading the
  connection. The only message pledge sends then is stop. Any other message then
  ends the holder, as a broken frame does.
- **Stop** ends the pending call: the holder invalidates the context, which
  closes the prompt, and replies to the pending call with its ending
  (normally closed, cause `2`; if the person answered first, that answer).
  Stop has no reply of its own. A stop when no call is pending is ignored:
  since pledge sends nothing else before the pending reply, a late stop
  always arrives before the next request.
- **The deadline.** The holder ends the prompt at the timeout and replies
  closed, cause `1`. pledge does not rely on that alone: at its own deadline
  it sends stop, and if no reply has come 5 seconds after its deadline it
  takes the holder as broken.
- **A broken frame** from pledge: the holder writes nothing more, ends any
  pending prompt and exits. A broken frame or a reply that does not read from
  the holder, or no reply in time: pledge takes the holder as broken.
- **The holder dies** (end of file, a read or write error, or broken as
  above): the pending call ends as failed, never as signed or declined;
  pledge does not use that holder again and does not start it again; every
  later call fails until `pledge serve` is started again.
- **pledge dies** (the holder reads the end of the connection; where a reply
  was still unread, the read says that the connection was reset, which is the
  same end): the holder ends any pending prompt by invalidating its context,
  writes nothing and exits with status 0.

```mermaid
sequenceDiagram
    participant P as pledge
    participant H as key holder
    participant S as system prompt
    P->>H: version 1
    H-->>P: ok, version 1, asks 1
    P->>H: sign (blob, data, words, timeout)
    H->>S: fresh context, prompt with fixed words and words
    Note over P: the request is cancelled
    P->>H: stop
    H->>S: invalidate the context
    S-->>H: LA -9
    H-->>P: ok, closed, cause stop
```

## 8. Versions

- This page is **version 1**. Any change to the bytes of section 3 to 6 is a
  new version.
- pledge's first request is version, naming the one version it speaks. The
  holder answers with the one version it speaks and whether it asks.
- If the versions differ, or the holder answers version with an error (a
  holder older than this page), pledge does not use the holder: it ends the
  process and does not start serving; it names both versions on its standard
  error.
- pledge knows from its own build and configuration whether the holder it
  starts asks; a holder whose asks differs is not used either (chosen here;
  which holder is started is never decided by what arrives, `port-mg0`,
  dialog section).

## 9. Examples

Hex bytes as they cross the connection, frame length included. The key's blob is
shortened to `01 02` and the signature to `aa bb`; the encoding is the same
for real ones.

#### Example: version request

pledge speaks version 1.

```hex
00 00 00 05 05 00 00 00 01
```

#### Example: version reply

The holder speaks version 1 and asks nothing.

```hex
00 00 00 06 00 00 00 00 01 00
```

#### Example: list request

```hex
00 00 00 01 01
```

#### Example: list reply

One key, meta `{}`, protection presence, purpose confirmed approval, usable.

```hex
00 00 00 14 00 00 00 00 01 00 00 00 02 01 02 00 00 00 02 7b 7d 01 03 00
```

#### Example: create request

```hex
00 00 00 17 03 00 00 00 0a 65 63 64 73 61 2d 70 32 35 36 00 00 00 02 7b 7d 01 03
```

#### Example: create reply

```hex
00 00 00 07 00 00 00 00 02 01 02
```

#### Example: sign request

Data `hi`, words `log in`, timeout 60000 ms.

```hex
00 00 00 1b 02 00 00 00 02 01 02 00 00 00 02 68 69 00 00 00 06 6c 6f 67 20 69 6e 00 00 ea 60
```

#### Example: check request

```hex
00 00 00 13 06 00 00 00 0a 6d 61 6b 65 20 61 20 6b 65 79 00 00 ea 60
```

#### Example: retire request

```hex
00 00 00 15 04 00 00 00 02 01 02 00 00 00 06 72 65 74 69 72 65 00 00 ea 60
```

#### Example: stop

```hex
00 00 00 01 07
```

#### Example: signed

```hex
00 00 00 08 00 00 00 00 00 02 aa bb
```

#### Example: done

The reply to a check or a retire that went through.

```hex
00 00 00 02 00 00
```

#### Example: declined

```hex
00 00 00 02 00 01
```

#### Example: closed at the deadline

```hex
00 00 00 03 00 02 01
```

#### Example: closed by stop

```hex
00 00 00 03 00 02 02
```

#### Example: cannot ask now

```hex
00 00 00 02 00 03
```

#### Example: failed

Reason not recognised, `com.apple.LocalAuthentication` -1, text
`retry limit`.

```hex
00 00 00 3b 00 04 01 00 00 00 1d 63 6f 6d 2e 61 70 70 6c 65 2e 4c 6f 63 61 6c 41 75 74 68 65 6e 74 69 63 61 74 69 6f 6e ff ff ff ff ff ff ff ff 00 00 00 0b 72 65 74 72 79 20 6c 69 6d 69 74
```

#### Example: key ended

```hex
00 00 00 02 00 05
```

#### Example: error

```hex
00 00 00 0c 01 6e 6f 20 73 75 63 68 20 6b 65 79
```

## 10. Chosen here

Neither the ADR drafts nor the tracker fixed these. Each is the simplest form
that makes the page complete, or, where it touches security, the stricter
one. A change is a new version (section 8).

All 19 points, and the questions 3a to 3e and 4a to 4e of `port-mg0` on
this page and on presence-failed: decided by the operator on 2026-11-26, as chosen.

1. **The words limit is 259 characters for every prompt**, whatever the
   fixed words' actual length, counted in Unicode scalar values. Other form:
   300 less the actual fixed words, which pledge would then have to know.
2. **Control characters in the words fail** with reason `2`. Other form:
   only the length is checked.
3. **The words are checked on every sign, check and retire**, also where no
   prompt is shown. Other form: only where a prompt is raised.
4. **Security: the fixed words follow the key's purpose, which the holder
   stores at create**, so pledge cannot make the confirmed approval key's
   prompt read like a login's. Other forms: one fixed text for every prompt;
   or a kind of prompt named by pledge in each sign.
5. **The fixed words themselves** (section 6).
6. **Security: a holder that asks refuses a protection that does not fit the
   purpose** (section 4.1), on top of pledge's own check. Other form: only
   pledge checks (`port-mg0`, holder interface 3: "the reader refuses a key
   whose protection does not fit its purpose").
7. **Security: the holder itself makes the signature that retiring an asking
   key needs**, over the fixed data `pledge-holder retire v1` and the blob, so
   a reader that is taken over cannot delete an asking key without the
   person. Other form: pledge asks for a sign over a fixed text, then a
   retire.
8. **A key in state ended is deleted at once** on retire. Other form: never
   deleted by pledge, only listed.
9. **The version request is the first, and versions must be equal.** Other
   form: the holder announces its version unasked; a range of versions.
10. **The holder says whether it asks**, and pledge refuses a holder whose
    answer differs from what pledge expects.
11. **The timeout is relative milliseconds, enforced by the holder; pledge
    sends stop at its own deadline and takes the holder as broken 5 seconds
    later.** Other form: only pledge ends the prompt, by stop.
12. **Stop has no reply of its own, and a signature that arrives after stop
    is not used.**
13. **Any message other than stop during a pending call ends the holder.**
    Other form: an error reply after the pending one.
14. **A holder that died is not started again** by pledge in this version.
15. **"Not recognised" is a reason of failed**, not an ending of its own.
16. **A handle that is gone ends the key; a refused handle is failed.** From
    the plan's list of what the fake must model ("a key that is gone: the
    store finds nothing, or is denied"), which names the cases but not the
    endings. Changed on 2026-12-01, when the operator decided that the holder
    tells its own items from planted ones: an item in a handle's place that
    the holder cannot read is not its own, so it ends the key as a handle
    that is gone does (section 5.1).
17. **A blob the holder does not have is an error reply**, not an ending;
    pledge treats it as failed.
18. **Purpose `0`** (not kept) in a holder that asks nothing, so that the
    holder in files keeps its files as they are.
19. **A request that does not read gets an error reply and the holder goes
    on**, as the holder format did before this page; only a broken frame ends
    it. Other form: any malformed request ends the holder.
