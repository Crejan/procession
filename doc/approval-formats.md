# Approvals - formats

*Explanation.*

The four things that are signed in the approval system
([`approvals.md`](approvals.md), whose terms this document uses): the call,
the request, the approval, the clearance. Beside them, the forms a person's
onboarding and the broker's list of services are made of: the site bundle,
the one-time code and its tag, the enrolment request, the service entry,
the VPN certificate, the TLS revocation list (sections 10 to 15). Who sends what to whom over which connection is not
here; that is the next document.

## 1. Principles

- **What is signed is bytes, and nobody re-creates them.** A signer writes a
  document, signs exactly those bytes, and sends bytes and signature. A
  verifier checks the signature over the bytes it received and only then
  reads them. A document that contains another carries the other's bytes,
  not a re-serialisation. There is no canonical form to get wrong.
- **A document or signature carried inside another is always the base64 of
  its exact bytes** (standard alphabet, padded).
- **One line of JSON.** A document is one JSON object, UTF-8, without a byte
  order mark and without a line break. That is this workspace's convention
  for machine output, and it is what a person's dialog is built from.
- **A signature is an armoured SSHSIG**, in the form `ssh-keygen -Y sign`
  writes. The form is that one; the writer need not be (`approvals.md`,
  section 5). A
  signature made with a certified key contains the certificate, so
  certificates are never sent separately.
- **One namespace per document type.** A signature for one type can never
  verify as another.
- **Every SSHSIG namespace ending in `@procession` is reserved for this
  system.** pledge's SSH agent socket refuses a signature in any of them,
  for every key.

| Document | Signed by | Namespace |
|---|---|---|
| call | the agent's key, certified by its person's delegation key | `call-v1@procession` |
| request | the service's key, certified by its host's key | `request-v1@procession` |
| approval | the person's confirmed or automatic approval key, certified by the approvals CA | `approval-v1@procession` |
| clearance | the broker's key, certified by the approvals CA | `clearance-v1@procession` |
| enrolment request (section 12) | the person's new connection key, a plain key | `enrolment-v1@procession` |
| service entry (section 13) | the service's key, certified by its host's key | `service-v1@procession` |

The site bundle (section 10) is signed by nobody: it carries a tag under a
one-time code (section 11), and the enrolment request carries one beside its
signature.

Two more namespaces belong to the connections
(`approval-connections.md`): `connection-v1@procession`, pledge's sign-in to
the broker with the person's connection key, and `broker-v1@procession`,
what the broker says to a pledge in its own name. A service's
allowed-signers lines never list either, nor `enrolment-v1@procession` or
`service-v1@procession`. `hosts-v1@procession` is dropped (section 6.1).

**The freeze.** A form is a draft until the stage that first runs it across
real parts is declared done (`approvals.md`, section 8; a stage is declared
done when its runs on Linux have passed and are recorded). Until then a
change to it changes the draft and keeps `v` at 1, because no reader exists
outside one commit of this workspace. From then it is frozen at `v` 1: a
member added to a signed document, or any change an old reader would
misread, is a new number in `v` and a new namespace, without exception. A
reader refuses a `v` it does not know.

- With stage 1: the call, the request, the approval (the signature over the
  request), the agent's certificate and the bundle, the exchange on
  `service.sock`, the call in MCP `_meta`, pledge's record.
- With stage 2: the clearance, the connection document, the standing, the
  messages on both of the broker's connections, the broker's register, the
  broker's own and the persons' certificates as far as stage 2 uses them.
- With stage 3: the broker's site file in its target form (what `page load`
  reads), the certificates the approvals CA issues, the site bundle, the code's
  tag, the enrolment request, the service entry and the messages that bring it
  to the broker and carry it.

## 2. Common rules

- **Strings** contain no control characters (U+0000 to U+001F, U+007F to
  U+009F), no bidirectional marks (U+061C, U+200E, U+200F, U+202A to
  U+202E, U+2066 to U+2069) and no line or paragraph separators (U+2028,
  U+2029). A document with one is refused, not cleaned.
- **Times** are UTC, to the second: `2026-11-11T15:04:05Z`.
- **Identifiers** of calls are UUIDs, version 4, lower case with hyphens.
- **A hash** of a document is SHA-256 over its bytes, written
  `sha256:<64 hex digits>`.
- **Unknown members** make a document invalid. Nothing is ignored: what a
  dialog does not show must not be in what is signed.
- **A repeated member** makes a document invalid, in every object of it,
  the parameters of a call and what `_meta` carries included. A reader
  never takes the first or the last of two equal names: two readers that
  choose differently would verify one signature over two meanings. This was
  always so (such a document was never a valid one); the rule is written
  down so that a second implementation does not depend on what the first
  happened to do.
- **A person's name** is the login of that person's Unix account on every
  host of the site: 1 to 32 characters, the first a lower-case letter or
  `_`, every other a lower-case letter, a digit, `_` or `-`
  (`[a-z_][a-z0-9_-]{0,31}`). It is the site project's grammar for a login.
  A program that needs the account looks the name up as it is. Whatever
  names a person otherwise (a certificate's principal, a member of a
  document, a setting) is refused. This is the one definition: every
  specification that names a person refers to it. A host's name has its own
  rule (section 3).
- **Size**: a call is at most 16 KiB; a request at most 32 KiB; a clearance
  at most 1 KiB; a connection document at most 1 KiB; a standing at most
  64 KiB (both in `approval-connections.md`, section 5). A site bundle's
  document is at most 256 KiB and its file at most 512 KiB; an enrolment
  request's document at most 4 KiB and its file at most 16 KiB; a service
  entry's document at most 4 KiB and the entry at most 16 KiB.

## 3. The call

What an agent asks for. Signed by the agent.

```json
{"v":1,"type":"call","id":"3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f0a11","deadline":"2026-11-11T15:06:05Z","service":{"host":"a.example","name":"probe"},"action":"rt procs","params":["pid=4711"],"claim":"checking why the control loop misses cycles"}
```

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"call"` |
| `id` | string | a UUID the agent made for this call and never uses again |
| `deadline` | string | the time after which the call, and the request made from it, is void |
| `service.host` | string | the host's name as the site project has it: `[A-Za-z0-9._-]+`, at most 64 characters |
| `service.name` | string | the service's name: `[a-z][a-z0-9-]*`. It is the name of the service's type in the catalogue (`probe`), not a name a site gave; a host has at most one service of a type |
| `action` | string | the action, in the service's own words: words `[a-z][a-z0-9-]*` separated by single spaces |
| `params` | array of strings | the action's parameters, in the order the service defines; at most 64, each at most 512 bytes |
| `claim` | string, optional | what the agent says about its reasons; at most 200 characters. Shown as the agent's claim and never acted on |

- The deadline is the agent's choice: how long it is prepared to wait. It is
  the only time in the whole exchange. pledge and the service refuse a call
  whose deadline is more than 10 minutes after they first see it, or already
  past.
- The identifier is what makes a call single-use. pledge signs for an
  identifier once, and the service acts on one once; both keep it until the
  deadline, after which the call is void anyway.
- `service.name`, `service.host` and `action` are together at most 240
  characters. The host is bounded by itself; the service's name and the
  action are not, so this bound is what holds them. They are the words a
  person's machine shows where space is fixed (the prompt of a presence
  check), and what does not fit there is refused, never cut: a call over the
  bound cannot be shown and is refused as `not-showable`, by the service
  before anybody is asked and by pledge. The bound is the same on every
  platform, so that a call one person's machine can show every person's can.

The person the agent acts for is not a member: it is the name in the agent's
certificate, which is inside the signature.

### 3.1 The agent's certificate

The certificate pledge issues for an agent's key with the person's
delegation key (approvals.md, section 5), and which every call's signature
contains.

- **The person is its only principal**, a person's name by section 2. A
  certificate with no principal, with more than one, or with one that is
  not such a name is refused.
- **The delegation's groups are in the extension `groups@procession`**: the
  group names joined by commas, sorted, without spaces. A delegation without
  groups has no such extension. A value that is not sorted, has a duplicate
  or has an empty name is refused. The extension is inside the certificate,
  so it is signed by the person's delegation key; the broker reads the
  groups from there and from nowhere else.
- **The delegation's grant is fixed by a digest in the extension
  `grant@procession`** (below). A reader of the certificate accepts the
  extension once, refuses a certificate that has it twice, and does not read
  its value: only pledge, which keeps the salt, can compare it. A
  certificate without it is accepted by these readers.
- **Nothing else.** A certificate with any extension but `groups@procession`
  and `grant@procession`, or with any critical option, is refused. It is
  issued with `-O clear`, so that it carries none of the login extensions.
- **The key ID** is a free label for the person's dialogs and the record. No
  decision is ever made on it.
- **A delegation's identifier** is the SHA-256 fingerprint of the agent's
  public key, as `ssh-keygen -l` prints it (`SHA256:...`). The record and
  the broker's register know a delegation by it.
- **Key types**: the certified key of an agent's certificate is Ed25519,
  always (pledge creates it; the signer in the sandbox refuses any other);
  the issuing key, a person's delegation key, is P-256 or Ed25519. Every
  other key in this document is Ed25519 or ECDSA P-256. Any other type is
  refused, with an error that names it; a person's keys may be of either
  type. pledge with its keys in files makes Ed25519 by default and P-256
  with `--type ecdsa-p256`; a key in the Secure Enclave will be P-256,
  because the Secure Enclave makes nothing else. A host needs an Ed25519
  or P-256 host key to run a service.

```
ssh-keygen -s <delegation key> -I '<label>' -n <person> -V +8h -O clear \
    -O extension:groups@procession=admins,diag-readers agent.pub
```

Checked with OpenSSH 10.2: `-Y verify -I <person>` accepts a signature by
such a key (an unknown extension is ignored, unlike a critical option), and
`ssh-keygen -L` shows the extension. That `-Y verify` also accepts one by a
key whose certificate has both extensions is a test of `p-act`
(`crates/p-act/tests/ssh.rs`).

Who needs what from it: a service the person; the broker the person and the
groups; pledge neither, but it checks that the certificate is one it issued
and that its grant is the one pledge keeps.

**The grant** is what pledge lets through under the delegation: the
automatic ceiling, the ask ceiling, the services and the narrowings of
parameters. Why a digest of it is in the certificate:
[`a-delegations-grant-is-fixed-in-its-certificate`](adr/a-delegations-grant-is-fixed-in-its-certificate.md).
pledge writes the extension at issuing and compares it at every request
(`crates/p-ledge/SPEC.md` section 4).

The extension's value is the digest in 64 lower-case hex digits: SHA-256
over these, one after the other:

1. the ASCII bytes of `grant-digest-v1@procession`, then one byte `0x00`
   (as the label of a tag, section 11);
2. the salt: 32 random bytes pledge draws for this delegation and keeps with
   it. Neither the broker nor the agent is given it;
3. the grant's canonical bytes.

**The grant's canonical bytes.** Below, a *string* is its length in bytes as
four bytes, big-endian, then those bytes, which are UTF-8. The canonical
bytes are five strings:

| String | Holds |
|---|---|
| the version | the ASCII bytes of `grant-v1@procession` |
| the automatic ceiling | three strings: the exposure, the damage and the disruption, in the words of section 4 |
| the ask ceiling | the same |
| the services | for each service two strings: the host's name and the service's name (section 3) |
| the narrowings | for each narrowing six strings: the host's name, the service's name, the action in the call's words (section 3), the position's name (section 13), the form, the value |

- A narrowing is one exact value or one pattern of one position: the form is
  `exact` or `pattern`, the value is the exact value or the pattern's text,
  byte for byte as the person gave it. A position with several has one
  entry for each.
- Services are sorted by host, then name; narrowings by their six strings in
  the order above. Strings compare byte by byte, and one that begins another
  comes first. The length in front of a string takes no part in the order.
- No service and no narrowing appears twice: what is given twice is written
  once.
- A delegation without services, or without narrowings, has that string
  empty.

### 3.2 The certificates the approvals CA issues

For a person's two approval keys and for the broker's key. Each is a user
certificate, issued by the approvals CA's key and no other, with exactly one
principal (`<person>:confirmed`, `<person>:automatic`, or `broker`), a
validity (`approvals.md`, section 7), **no critical option and no
extension**: issued with everything cleared (`-O clear`), and a verifier
refuses one that carries any. What is not specified must not be there, since
some other consumer of OpenSSH certificates might honour it.

## 4. The request

What a service states it will do. Signed by the service.

```json
{"v":1,"type":"request","call":"eyJ2IjoxLCJ0eXBlIjoiY2FsbCIs...","call_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K...","rating":{"exposure":"internal","damage":"none","disruption":"none"},"host_text":false}
```

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"request"` |
| `call` | string | the call's bytes, base64 (standard alphabet, padded) |
| `call_sig` | string | the call's armoured signature as the agent made it, its bytes base64 (standard alphabet, padded) |
| `rating.exposure` | string | `open`, `internal` or `secret` |
| `rating.damage` | string | `none`, `recoverable` or `lasting` |
| `rating.disruption` | string | `none`, `brief` or `outage` |
| `host_text` | boolean | whether the action's result can carry text that is not the service's: chosen by whoever runs processes on the host or wrote a file that is read (`approvals.md`, R2). Required, always written, `true` or `false`; there is no "absent means false". pledge shows one fixed line in the dialog when it is `true` |

A request says nothing of its own about what will be done: the action, its
parameters, the service and the deadline are the call's, and they are in the
request as the bytes the agent signed. So a request cannot say something
else than the call (approvals.md, R6); what pledge compares is that the
service that signed the request is the service the call names. The service
adds two things, the rating and `host_text`. Both bind it: what it carries
out is checked against what was approved where the action runs, and a call
whose action can return such text while the approved request said `false` is
refused like a call above the approved rating. A service cannot obtain an
approval for "no host text" and return some.

There is no second identifier and no second time. The call's `id` and
`deadline` are the request's.

## 5. The approval

A person's machine saying yes to one request. It is not a document: it is
the SSHSIG signature over the request's bytes, in the namespace
`approval-v1@procession`, by the person's confirmed or automatic approval
key. Which of the two it was is in the certificate inside the signature:
`<person>:confirmed` or `<person>:automatic`.

There is nothing else to sign. "No" has no signature: a decline, a refusal
and an expiry are reported (in the answer, whose format belongs to the
connections) and recorded, and a service acts on none of them.

An approval carries no signed time. When the person decided is in pledge's
record and nowhere else that is signed. What bounds an approval's use is the
call's deadline and the identifier being single-use, not the time of
signing.

**The bundle** an agent is given (its key, its certificate and one line of
configuration; `crates/p-act/doc/pact.md`) is under no signature. It
is a file pledge writes with mode 0600 for one agent; whoever can alter it
has the agent's key beside it, so a signature over the configuration line
would protect nothing the key does not already need protected. pledge keeps
the pairs of host and service name of that line with the delegation and
approves under it for no other service (approvals.md, R8); a holder that
alters its line gains no service by it.

## 6. The clearance

The broker saying a request passed its checks. Signed by the broker.

```json
{"v":1,"type":"clearance","request":"sha256:9c2f...e1","approval":"sha256:41ab...07","at":"2026-11-11T15:04:41Z"}
```

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"clearance"` |
| `request` | string | the hash of the request's bytes |
| `approval` | string | the hash of the approval's bytes: the armoured signature as pledge made it. A clearance says exactly what it cleared: one approval by one key. A service checks that the approval it holds is the one the clearance names, so an approval by another key of the same person for the same request (the automatic one where the confirmed one was cleared, or one by a key blocked since) can never be paired with it, by whatever path it arrives |
| `at` | string | when the broker issued it |

A service accepts a clearance while `at` is at most 60 seconds behind its
own clock and at most 60 seconds ahead of it. The 60 seconds ahead are the
tolerated clock difference; a clearance whose `at` lies further ahead is
refused.

`at` is the moment of issuing, not the moment the approval came back. The
two are the same on a first delivery. When the broker delivers an `approved`
that it held to a service that submits the same bytes again
(`approval-connections.md`, section 4), it runs its checks for that request
again at that moment and issues a new clearance with `at` set to then. If a
check no longer passes, the answer is `refused` with that check's reason.
The approval is pledge's and stays the same bytes; only the clearance is
made anew. A connection that dies silently is noticed only after 90 seconds
of silence, which is longer than a clearance is good for: without this, an
approval that arrived just after a cut would be fetched with a clearance
already too old, and the person would be asked a second time.

### 6.1 The list of hosts' keys, dropped

There is none. A document `hosts`, signed by the issuer with the approvals CA's key
itself, was to tell a pledge which key is a host's. It was never built. The
hosts' SSH host certificates in the service entries (section 13) take its place
([host-keys-reach-pledge-as-ssh-host-certificates](adr/host-keys-reach-pledge-as-ssh-host-certificates.md)).
Its namespace `hosts-v1@procession` is used for nothing else. pledge has a
host's key from a verified entry, and from its own configuration, as that ADR
leaves it for stages 1 and 2.

## 7. Verifying

Each party needs an allowed-signers file with a few lines, and one
`ssh-keygen` call per signature. `<person>`, `<host>` and `<service>` are
filled in from what is being verified.

**The call**, by pledge (against its own delegation key) and by the broker
(against the person's delegation key from the site project):

```
<person> cert-authority,namespaces="call-v1@procession" <the person's delegation public key>
```
```
ssh-keygen -Y verify -f allowed -I <person> -n call-v1@procession -s call.sig < call
```

`<person>` is the principal in the agent's certificate. `ssh-keygen` also
checks the certificate's validity, which is the delegation's.

**The request**, by pledge and by the broker:

```
<service>@<host> cert-authority,namespaces="request-v1@procession" <the host's public host key>
```
```
ssh-keygen -Y verify -f allowed -I <service>@<host> -n request-v1@procession -s request.sig < request
```

with `<service>` and `<host>` taken from the call inside the request;
`<service>` is the type's name (section 3). That
is the comparison of R6: a request signed by any other service or host does
not verify under this name.

**The approval and the clearance**, by a service:

```
*:confirmed,*:automatic cert-authority,namespaces="approval-v1@procession" <the approvals CA's public key>
broker cert-authority,namespaces="clearance-v1@procession" <the approvals CA's public key>
```

Two lines, so that a certificate under any other name verifies nowhere.
Run with OpenSSH 10.2 and keys in files, on 2026-11-11. Accepted: a
confirmed key as `<person>:confirmed` and an automatic key as
`<person>:automatic` for an approval; the broker's key as `broker` for a
clearance. Refused: an automatic key as `<person>:confirmed`; the broker's
key for an approval under either name; a person's key for a clearance under
either name; a certificate named `<person>` without an ending, under
`<person>` and under `<person>:confirmed`.
```
ssh-keygen -Y verify -f allowed -I <person>:confirmed -n approval-v1@procession -s approval.sig < request
ssh-keygen -Y verify -f allowed -I broker -n clearance-v1@procession -s clearance.sig < clearance
```

For a request rated below the top of every scale the service also accepts
`-I <person>:automatic`. `<person>` is the principal of the agent's
certificate inside `call_sig`; the service reads it from there and does not
verify that certificate, which it cannot (approvals.md, section 5): what
proves the person is the approval.

Run with OpenSSH 10.2 and keys in files, on 2026-11-11: all four verify as
written; an approval does not verify under the name `broker`, nor a
clearance key under a person's name, nor any signature under another
namespace.

A verifier may write a line with only the namespace it is verifying; it
must never write one with more.

**Names that the approvals CA must never certify for a person:** anything without
the `:confirmed` or `:automatic` ending. A person's name
never contains `:` or `@` (section 2): the endings rely on the first, and
by the second no person's name has the form of a service's,
`<service>@<host>`.

## 8. In the first stage

Stage 1 of approvals.md has no broker and no approvals CA. The formats are the
same; only the allowed-signers lines differ:

- the service lists the one person's two approval keys directly, as
  `<person>:confirmed <key>` and `<person>:automatic <key>` with the same
  namespaces, and checks no clearance. The two must be different keys: one
  key under both names would make every automatic approval verify as a
  confirmed one, so that is refused;
- pledge lists the one host's key as above.

## 9. Open

- How the call rides on an MCP tool call: decided, in the tool call's
  `_meta` (approvals.md, section 10); the member names are with the
  connections.
- Whether `params` should be named values rather than a list. A list is what
  the dispatcher of p-robe takes today (`key=value` tokens), and what a
  dialog can show without knowing the action.
Done since the first draft: the crate for these formats, `p-act`, used by
p-ledge, p-age and p-robe; it holds `rating` as well.

## 10. The site bundle

What an administrator sends a person so that their pledge can be set up: a
file `<person>-<site>.pledge`, written by the site project. It holds no secret
in the clear; what makes it good is its tag.

```json
{"doc":"eyJ2IjoxLCJ0eXBlIjoicGxlZGdlLXNldHVwIi...","mac":"A23qOxC2Xq5sEuyyiOI+UTb/S24ioOmKAUyetU3CNrk="}
```

`doc` is the base64 of the document's bytes, `mac` the base64 of its 32-byte
tag (section 11). The file is one line; one line feed may end it. A reader
checks the tag first and reads the document only then. The document:

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"pledge-setup"` |
| `site` | string | the site's name: `[a-z]([a-z0-9-]{0,30}[a-z0-9])?`, so at most 32 characters and no hyphen at the end |
| `person` | string | the person it was made for, a person's name (section 2) |
| `invite` | string | a random id, a version 4 UUID, made for this invitation and never used again |
| `expires` | string | from this time on the bundle is void |
| `broker.address` | string | `host:port`: a DNS name or an IPv4 address, and a decimal port |
| `broker.server_name` | string | the DNS name the broker's TLS certificate is checked for. Always written |
| `tls_root` | string | the site's TLS root: exactly one PEM certificate. It and `vpn.client_ca` are the strings in which a line feed (U+000A) is allowed |
| `approvals_ca` | string | the public key of the approvals CA (section 3.2), a key line |
| `ssh_ca` | string | the public key of the site's own SSH CA, which certifies its hosts' keys (section 13), one key line. Exactly one, and never an origin's |
| `release.tag` | string | the pledge the site has pinned: `[A-Za-z0-9][A-Za-z0-9._-]{0,63}`. It is the tag the source was built from, the one `pledge --version` names, so that the two can be compared; not the name of a page the signed package is published under |
| `release.sha256` | string | the digest of that release's package, in a hash's form (section 2) |
| `vpn` | object, optional | the site's VPN for persons. It holds no key and no password |
| `vpn.server` | string | the DNS name the client connects to |
| `vpn.remote_id` | string | the DNS name the server authenticates as, with a certificate under `tls_root`. It need not be `server` |
| `vpn.client_ca` | string | the root of the VPN's own CA, under which persons' VPN certificates are issued: exactly one PEM certificate, with basic constraints that say it is a CA's. Not `tls_root` |
| `vpn.domain` | string | the DNS name under which the site names its segments' identities, `vpn.<base domain>`: a segment's identity is `<person>@<segment>.<vpn.domain>` (section 14) |
| `vpn.signer` | string | where pledge renews the VPN certificate (section 14): the online signer's address, `https://<DNS name>` or `https://<DNS name>:<port>`, no path, no credentials |
| `vpn.key_exchange` | string, optional | the key exchange the site's responder takes for a profile pledge writes on a Mac: `"classical"` (X25519) or `"hybrid"` (X25519 and ML-KEM-768 added, which a Mac takes from macOS 26). Left out, it means `classical`: a bundle of before this member is read as it was. Any other value, `null` included, makes the bundle refused (see below) |
| `backup` | object, optional | where this person's Mac backs up. It holds no key of the person and no password |
| `backup.host` | string | the provider's DNS name |
| `backup.port` | number | the SSH port, 1 to 65535 |
| `backup.user` | string | the account at the provider for this person, a plain word: no space and no `@`, as the user of a bound key is |
| `backup.path` | string | the repository's path in the account: relative, `/`-separated, no empty segment, no `.` or `..` |
| `backup.host_key` | string | the provider's host key, one key line |
| `backup.fresh_within_hours` | number | the hours within which this Mac's last backup counts as fresh, 1 to 8760 |
| `backup.stale_after_hours` | number | the hours after which it is stale, above `fresh_within_hours`, at most 8760 |
| `backup.retention` | object, optional | the site's retention for this person's Mac, which binds: preserve's own `[site.retention]` is not used where it is there. Members `keep_last`, `keep_hourly`, `keep_daily`, `keep_weekly`, `keep_monthly`, `keep_yearly`, `keep_within_days`, each a whole number from 1 to 100000 or the string `"unlimited"` (every snapshot of its kind), at least one. Left out, never `null` or `{}` |

- **A key line** here and in sections 12 and 13 is `<type> <base64>`: one
  space, no comment, nothing after it; Ed25519 or ECDSA P-256.
- **The anchors are different keys.** A bundle in which two of `tls_root`,
  `approvals_ca`, `ssh_ca` and, where there is one, `vpn.client_ca` hold the
  same key is refused: each says something else (how the broker is reached,
  who may approve, which key is a host's, whose VPN certificate is good), and
  one must never stand in for another.
- **The VPN has a CA of its own** (the operator's decision of 2026-11-30):
  what issues persons' VPN certificates lies on a host that is always on, and
  under `tls_root` it could issue a certificate for the broker's name or a
  service's.
- **One SSH CA, the site's own.** A bundle carries nothing of another site,
  an origin's included, and pledge accepts no second SSH CA that has no scope
  of names. A second one is not simply added, because a host is known by its
  name alone, and of two CAs without a scope either vouches for every name.
  Within one site the site project refuses a clash of names; across an origin
  it cannot: a site's own hosts share names with hosts of another site, and
  each site signs with its own CA. A host of the one could then enter
  services as a host of the other.
- A bundle holds no hosts and no services: those come from the service
  entries (section 13), so that a new host needs no new bundle.
- An absent `vpn` is left out, never `null`, and so is an absent `backup`.
- **The backup's host key is no anchor, and never one of them** (ADR
  `a-mac-gets-its-backup-target-from-the-site-bundle`). It vouches for the one
  server of `backup.host` and certifies nothing: the provider's host has no
  certificate of `ssh_ca`, so the key itself is pinned. A bundle in which it is
  the same key as `ssh_ca`, `approvals_ca`, the key of `tls_root` or of
  `vpn.client_ca` is refused.
- **`backup.retention` binds** (the operator's answer of 2026-12-15, by the pattern Atticus defined: a managed value
  cannot be changed by the person). pledge keeps it with `backup` and gives it in `backup.target` as the member
  `retention`, left out where the bundle has none; nothing is new on any socket's list of commands. preserve reads it
  from that answer each time a prune starts and keeps it nowhere. A pledge that does not know the member refuses the
  bundle, as for `backup` itself: a site sets it only with a pinned release that reads it (the first is named in the
  site project's finding, as for `backup`).
- **`backup.user` and `backup.path` are this person's;** the rest of `backup`
  is the site's. The two freshness limits travel with the target, so that the
  Mac and any check of the site judge by the same values.
- **A reader that does not know `backup` refuses the whole bundle**, as it does
  every unknown member. The site project cannot tell whether the release it pins
  (`release.tag`) reads it: while a person has `mac_backup`, it names that
  release in a finding, and an administrator answers it from the release's
  commit. A site with `mac_backup` may pin the first release whose tag contains
  `352ee842cd09b27a0e888670932de9d96f645ce0`, or a later one: from that commit
  on pledge reads `backup` and sends `backup_key`. The site project's
  `person enrol` refuses a request without `backup_key` where the bundle had
  `backup` (ADR
  `a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup`).
- **`vpn.key_exchange`** (the record `vpn-key-exchange-hybrid-post-quantum` of p-ledge, proposed; the mayor's
  decision of 2026-12-17, which the operator can object to): the site project writes `hybrid` only where its
  responder lists the hybrid proposal, so that the profile never names a key exchange the responder does not
  take. pledge writes ML-KEM-768 into the profile only where the member is `hybrid` and the Mac runs macOS 26 or
  later, always with no fallback to the classical exchange (`AllowPostQuantumKeyExchangeFallback` 0), so that a
  forged refusal cannot take the Mac down to X25519. The member is read at setup and kept with the rest of `vpn`;
  a responder that gains the hybrid reaches a profile at the person's next setup from a new bundle.
  - **An unknown value refuses the whole bundle**, as an unknown member does: a bundle is one document under one
    tag and pledge reads all of it or none, and a value read as `classical` would be a silent downgrade. The site
    project writes the member only as `hybrid`, and leaves it out for `classical`, so that a site whose pinned
    release does not read it keeps a bundle that release reads: **a pledge that does not know the member refuses
    the bundle that has it**, as for `backup`; a site that says `hybrid` pins a release that reads it (the site
    project's finding names the first, as for `backup`). `"classical"` is read all the same.
  - Where the site requires the hybrid, its responder refuses the classical exchange and the bundle still says
    `hybrid`: a Mac before macOS 26 gets the classical profile, does not connect, and pledge tells the person why.
    The bundle has no value for "required": the site's own word is the responder's.
- **Why `vpn.domain` is in the bundle** (2026-12-06): pledge makes a profile
  per segment from the names in the certificate (section 14), and has to tell
  a segment's identity from the person's mail, which stands beside it. The
  bundle is the one document pledge gets with a tag; a member of the
  certificate's document has none. `vpn.signer` is there for the same reason:
  pledge sends its certificate to it.

Examples: `crates/p-ledge/contrib/kim-harbor.pledge`, `eva-lab.pledge`
beside it with a `vpn`, and `noa-lab.pledge` with a `vpn` and a `backup`. Read
by pledge (`crates/p-ledge/src/site_bundle.rs`, `vpn.rs`, `backup.rs`);
`pledge setup` uses it (`crates/p-ledge/SPEC.md`, section 7).

## 11. The one-time code and its tag

**The code** is 80 random bits, made by the site project from the system's
random source for one invitation and handed to the person by another channel
than the bundle. It proves to pledge that the anchors are the site's, and to
the site that the keys in the enrolment request come from whoever holds it.
80 bits cannot be guessed offline from a captured bundle or request, so no
slow key derivation is added.

- **Written** as 16 characters of the RFC 4648 base32 alphabet (`A` to `Z`,
  `2` to `7`), without padding, shown in four groups of four:
  `TEST-CODE-ONLY-2345`.
- **Typed** in either case. A reader drops every space (U+0020) and hyphen
  (U+002D), takes the ASCII letters as upper case, and then has exactly 16
  characters of that alphabet, or refuses the code. **What is not done:**
  `0`, `1` and `8` are not mapped to `O`, `I` and `B`; they are refused, as
  is every other character. Only ASCII letters change case: a letter whose
  Unicode upper case happens to be in the alphabet is refused.
- **The key** is the 10 bytes the 16 characters decode to.

**The tag** is HMAC-SHA256. Its key is the 10 decoded bytes. Its message is
three parts, one after the other:

1. the label's ASCII bytes;
2. one byte `0x00`;
3. the document's bytes, exactly as they stand base64-decoded in the
   envelope's `doc`, never a re-serialised form.

| Document | Label, as a byte string | Length |
|---|---|---|
| site bundle | `pledge-setup-v1@procession` | 26 bytes |
| enrolment request | `enrolment-v1@procession` | 23 bytes |

Chosen: a label per kind of document, so that a tag of one kind never
verifies as the other, although both are made with one code. It is the rule
of one SSHSIG namespace per document type (section 1), for tags. The zero
byte ends the label: no label holds one, so no label and document run
together into another pair. A verifier compares in constant time.

**Worked examples**, from six files in `crates/p-ledge/contrib`. The code
is a test value and is of no use anywhere else.

| | |
|---|---|
| code | `TEST-CODE-ONLY-2345` |
| key, the 10 decoded bytes in hex | `992531386473578d6f9d` |

The site bundle, `crates/p-ledge/contrib/kim-harbor.pledge`:

| | |
|---|---|
| label | `pledge-setup-v1@procession` |
| document's length | 1085 bytes |
| document's SHA-256 | `88b89deb0455735bb8736b1ce461c5a7f0a84f987a7eb5e378c77936ab85a59f` |
| tag in hex | `036dea3b10b65eae6c12ecb288e23e5136ff4b6e22a0e98a014c9eb54dc236b9` |
| tag in base64, the form in the file's `mac` | `A23qOxC2Xq5sEuyyiOI+UTb/S24ioOmKAUyetU3CNrk=` |

The enrolment request, `crates/p-ledge/contrib/kim-harbor.enrolment`:

| | |
|---|---|
| label | `enrolment-v1@procession` |
| document's length | 687 bytes |
| document's SHA-256 | `309c15847678d81ebf34bbdaeb09273878407308972510fca50d86a4eb2f1817` |
| tag in hex | `6c9858d96cc7ea3fac62ddd07dc46e7dbd46ebd96ab23925c727b4fe1dac443c` |
| tag in base64, the form in the file's `mac` | `bJhY2WzH6j+sYt3QfcRufb1G69lqsjklxye0/h2sRDw=` |

The site bundle with a `vpn`, `crates/p-ledge/contrib/eva-lab.pledge`:

| | |
|---|---|
| label | `pledge-setup-v1@procession` |
| document's length | 1805 bytes |
| document's SHA-256 | `a4c86bfa0bad11ab8c0a00421bc94172738a3542dae3591209e5757e7d6babe9` |
| tag in hex | `ec09b146dc4536c2a2832b5c1947e7805bdd657177523b45e887c95c07942f84` |
| tag in base64, the form in the file's `mac` | `7AmxRtxFNsKigytcGUfngFvdZXF3UjtF6IfJXAeUL4Q=` |

The enrolment request with a `vpn_request`, `crates/p-ledge/contrib/eva-lab.enrolment`:

| | |
|---|---|
| label | `enrolment-v1@procession` |
| document's length | 973 bytes |
| document's SHA-256 | `f8d2245589afb444221149db67307d40b42a5ae8f28e60d32c743659a4cc197c` |
| tag in hex | `c597ce784bde6e8ffc58dad9d1b52d2992538e668d017840e384369dd5d0ff8b` |
| tag in base64, the form in the file's `mac` | `xZfOeEvebo/8WNrZ0bUtKZJTjmaNAXhA44Q2ndXQ/4s=` |

The site bundle with a `vpn` and a `backup`, `crates/p-ledge/contrib/noa-lab.pledge`:

| | |
|---|---|
| label | `pledge-setup-v1@procession` |
| document's length | 2033 bytes |
| document's SHA-256 | `448e8160400fc526e795a730bebad73121267a7932cb2affe03e94c33dd17195` |
| tag in hex | `0de6f2b2796f8447745f4a5264c8877828c4499b2b12b17ebe3c38faef6db12c` |
| tag in base64, the form in the file's `mac` | `DebysnlvhEd0X0pSZMiHeCjESZsrErF+vjw4+u9tsSw=` |

Its `backup`:

```json
{"host":"backup.lab.example","port":22,"user":"mac-noa","path":"restic/noa","host_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIKI16+V/RZ6sKY9wIgdiSZgp/nGzycECE9f8mCH15sE8","fresh_within_hours":72,"stale_after_hours":336}
```

The enrolment request with a `vpn_request` and a `backup_key`, `crates/p-ledge/contrib/noa-lab.enrolment`:

| | |
|---|---|
| label | `enrolment-v1@procession` |
| document's length | 1149 bytes |
| document's SHA-256 | `a3524254e7a52394313dd737a07ea928e0add33ea7aa585d3fd0946921719ea4` |
| tag in hex | `b81017f761c0e75d87cbdb0fedfa1043bf2ce64c738ad9579fbfe358c9c7e707` |
| tag in base64, the form in the file's `mac` | `uBAX92HA512Hy9sP7foQQ78s5kxzitlXn7/jWMnH5wc=` |

The document's bytes are the envelope's `doc`, base64-decoded:

```
python3 -c 'import base64, json, sys; sys.stdout.buffer.write(base64.b64decode(json.load(open(sys.argv[1]))["doc"]))' crates/p-ledge/contrib/kim-harbor.pledge
```

pledge's test asserts every value of these tables
(`crates/p-ledge/tests/onboarding_examples.rs`).

## 12. The enrolment request

What a person's pledge sends back once it has made their keys: a file
`<person>-<site>.enrolment`, which answers one site bundle.

```json
{"doc":"eyJ2IjoxLCJ0eXBlIjoiZW5yb2xtZW50Ii...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K...","mac":"bJhY2WzH6j+sYt3QfcRufb1G69lqsjklxye0/h2sRDw="}
```

`doc` and `mac` are as in section 10. `doc_sig` is the base64 of the armoured
SSHSIG over the document's bytes, by the connection key the document names,
in `enrolment-v1@procession`. The document:

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"enrolment"` |
| `site`, `person`, `invite` | string | the bundle's |
| `bundle` | string | the hash of the bundle's document |
| `at` | string | when pledge made the request, by its own clock. Nothing is decided on it: the sender chose it |
| `keys.confirmed` | string | the key of approvals the person was asked for, a key line |
| `keys.automatic` | string | the key of approvals given without asking, a key line |
| `keys.delegation` | string | the key that certifies agents' keys, a key line |
| `keys.connection` | string | the key pledge signs in to the broker with, a key line |
| `vpn_request` | string, optional | a certificate signing request for the key pledge makes for the VPN: PKCS#10 in DER, at most 1024 bytes, as base64. There exactly when the bundle it answers has `vpn` |
| `backup_key` | string, optional | the public half of the bound key pledge holds for preserve's login to `backup.user` at the host key of `backup.host_key`, a key line, ECDSA P-256. There exactly when the bundle it answers has `backup` |

The four keys are four different keys; a request that names one twice is
refused.

**The signing request** has one form, and a reader refuses every other: the
key is ECDSA P-256, uncompressed, and none of the four keys (compared as
points); the subject is one common name, a UTF8String that equals `person`;
no attribute, so no requested extension; signed by its own key,
ecdsa-with-SHA256. Whoever has the certificate made takes the public key from
it and nothing else: subject, mail and admission come from the site project.
The tag and the signature cover it, since it lies in the document. An absent
`vpn_request` is left out, never `null`.

**The backup key** (ADR `a-macs-backup-key-travels-in-the-enrolment-request`)
is no approval key: it stays out of `keys`, whose four purposes stay four. It
is the key a Mac's backup logs in to the provider with, so it reaches the site
as the four keys do and by no other way. A reader refuses one that is not
ECDSA P-256 (a Mac's key hardware makes no other), is one of the four keys, or
is the key of `vpn_request` (compared as keys). The tag and the signature cover
it, and a reader takes it only under the rules below that take the four keys.
An absent `backup_key` is left out, never `null`. Nothing in the request shows
that the key is in key hardware: that, as for the four, rests on the pledge
that held the code.

A reader checks the tag first, then reads the document, then verifies the
signature with a plain line, under the person's name. A signature that
carries a certificate is refused: the connection key is plain.

```
<person> namespaces="enrolment-v1@procession" <keys.connection>
```
```
ssh-keygen -Y verify -f allowed -I <person> -n enrolment-v1@procession -s doc.sig < doc
```

The signature shows that the sender holds the connection key. That the keys
are this person's is said by the tag alone, and the tag says no more than that
the sender had the code: a setup is as safe as the person's account at that
moment (`crates/p-ledge/SPEC.md`, section 7, "Who answers on `control.sock`").
The site project takes the keys
only if the tag verifies under the code it stored, the signature verifies,
`site`, `person`, `invite` and `bundle` are those of the bundle that code was
made for, `vpn_request` is there exactly when that bundle has `vpn`,
`backup_key` exactly when it has `backup`, and its
own clock is before the bundle's `expires`. It deletes the code after taking
them: a second request finds none.

The certificate that is issued comes back to pledge in the VPN certificate's
document (section 14). pledge keeps the VPN key in a file under every form of
keys (`crates/p-ledge/SPEC.md`, section 7). A bundle with `backup` is taken
only by a release's pledge with a key holder; every other refuses it before
anything is asked.

**Which readers take `backup_key`.** A reader that does not know a member
refuses the whole request. A pledge that sends `backup_key` is therefore pinned
at a site only after the site project's reader takes it.

Examples: `crates/p-ledge/contrib/kim-harbor.enrolment`, with a `vpn_request`
`eva-lab.enrolment`, and with a `backup_key` too `noa-lab.enrolment`, each
answering the bundle beside it.
Written and read by `crates/p-ledge/src/enrolment.rs`, the signing request by
`crates/p-ledge/src/vpn.rs`.

## 13. The service entry

What a service says of itself to the persons of its site: that it is there,
and where. A service sends its entry to the broker; the broker keeps the
latest of each service in **the broker's list of services** and carries it to
every signed-in pledge as it is. The message that brings an entry to the
broker has the type `service`; how it is sent and carried is in
[`approval-connections.md`](approval-connections.md), sections 4 and 5. (The
onboarding design calls the list "the register". The broker's register is the
delegations, so neither the list nor the message has that name.)

```json
{"doc":"eyJ2IjoxLCJ0eXBlIjoic2VydmljZSIs...","doc_sig":"LS0tLS1CRUdJTiBTU0ggU0lHTkFUVVJFLS0tLS0K...","host_cert":"ssh-ed25519-cert-v01@openssh.com AAAA..."}
```

`doc_sig` is the base64 of the armoured SSHSIG over the document's bytes, by
the service's key, in `service-v1@procession`. `host_cert` is the host's SSH
host certificate, as `<type> <base64>` without a comment. The document:

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"service"` |
| `host` | string | the host's name (section 3) |
| `name` | string | the service's name (section 3) |
| `url` | string | where an agent reaches it: `https`, with a DNS name; never loopback, never an IP address. No credentials, no fragment |
| `at` | string | when the service made the entry |
| `narrowable` | object, optional | per action, the positions of its parameters a delegation may narrow, by name (below) |

- **The service's certificate is not a member.** It is inside the signature,
  as in every signature by a certified key (section 1).
- `service-v1@procession` is not `request-v1@procession`, although one key
  signs in both: an entry never verifies as a request.

**The narrowable positions.** A service says by this member which positions of
its parameters a delegation may narrow. pledge turns the name a person writes
in a narrowing into a place in the call's `params` by it
(`crates/p-ledge/SPEC.md` section 4, "Narrowings"). The reader is
`ServiceEntry`; the writer takes names and places from the service's catalogue
(`ParamSpec::narrowable`).

```json
{"v":1,"type":"service","host":"city.example","name":"command","url":"https://city.example:8445/","at":"2026-12-03T15:04:05Z","narrowable":{"mail send":{"to":0,"subject":1},"mail reply":{"id":0,"to":1,"subject":2}}}
```

- `narrowable` is an object from an action to an object from a position's
  name to its place. The action is in the call's words (section 3), never
  the tool's name. It is at most 64 characters, the bound of the tool's
  name the catalogue derives from it. A name is
  `[a-z][a-z0-9_]{0,31}`, the catalogue's position name. A place is an
  integer from 0 to 63.
- Within one action no two names give one place. Neither object is
  empty: a service with no narrowable position leaves the member out,
  never writes it empty or `null`. So an entry without it is byte for byte
  what it was before the member existed.
- The entry stays at `v` 1 in `service-v1@procession`: the service entry is
  a form of stage 3, which is not frozen (section 1, "The freeze"). A
  reader without the member refuses an entry that has it (unknown member),
  so the broker, pledge and the service that writes it take the reader
  with one release. A broker without it answers such an entry `not-kept`,
  `bad-entry`, and does not start over a stored list of services that
  holds one; a pledge without it does not take the entry and records
  `service-entry-refused`.

**When an entry is good.** All of these, and an entry that fails one is not
used. They are one function (`ServiceEntry::verify`), with one of two kinds of
trust in the host's key: the site's SSH CA, for pledge, and the host's key
itself, for the broker, which has it from its site file. The function, the
broker's use of it and pledge's are built.

1. `host_cert` is a host certificate for an Ed25519 or P-256 key. It is
   issued by the bundle's `ssh_ca` and no other key, is valid now, and has no
   critical option. The entry's `host` is one of its principals, letter for
   letter and never by a pattern; a certificate without principals is
   refused.
2. `doc_sig` verifies against the key that `host_cert` certifies, as a
   request's signature does (section 7):
   ```
   <name>@<host> cert-authority,namespaces="service-v1@procession" <the key host_cert certifies>
   ```
   ```
   ssh-keygen -Y verify -f allowed -I <name>@<host> -n service-v1@procession -s doc.sig < doc
   ```
3. Its `at` is later than that of the entry the reader holds for the same
   host and name.
4. Its `at` is at most 60 seconds ahead of the reader's clock, the tolerated
   clock difference (`p_act::limits::CLOCK_TOLERANCE_SECONDS`). One further
   ahead is refused: by point 3 a service with a wrong clock would otherwise
   lock out its own later entries.

The key `host_cert` certifies is then, for pledge, the host's key that
requests of this service are checked against, as long as point 1's "valid now"
and point 4 hold when the request comes. Where the person's own configuration
has another key for the host, the request is refused
(`crates/p-ledge/SPEC.md`, section 4; its bounds and its store are there too).
The broker can withhold an entry or repeat an older one; it cannot make one,
and a repeated one ends at point 3: pledge keeps the `at` of what it took
across restarts. One repetition pledge verifies again: of the `at` of an entry
it has only read from its store since it started
(`crates/p-ledge/SPEC.md`, section 4, "The store").

**The broker's trust is another one.** It has no SSH CA. Point 1 is for it:
the certificate certifies exactly the key its site file has for the host, its
own signature is good, and everything else of the point holds but the issuer.
Points 2 to 4 are the same. So a certificate by another CA for the host's own
key would pass the broker, and is pledge's to refuse: what the broker keeps
decides nothing.

Verified in this order: what needs no `ssh-keygen`, then `doc_sig`, then the
certificate's own signature and issuer. A host's certificate is public, so a
stranger's entry ends at `doc_sig`.

Example: `crates/p-ledge/contrib/service-entry.json`. The entry lives in
`p-act`, which the broker, the services and pledge share
(`crates/p-act/src/service_entry.rs`, `p_act::ServiceEntry`). Run with
OpenSSH 10.5 on 2026-12-02: the example's signature verifies as written in
point 2, its certificate is inside the signature, and it does not verify
under `request-v1@procession`.

## 14. The VPN certificate

What the site project gives back for a `vpn_request` it has had signed
(section 12): a file `<person>-<site>.vpn`, which the administrator sends the
person by any channel, as the bundle went. pledge takes it with a command of
`control.sock`. A certificate pledge gets at a renewal passes the same checks.
fundament's record `vpn-segment-group-is-asked-at-issuance` (accepted
2026-12-06) says what the certificate names; this section is what pledge
reads of it.

```json
{"v":1,"type":"vpn-certificate","site":"lab","person":"eva","chain":["-----BEGIN CERTIFICATE-----\nMIIB...","-----BEGIN CERTIFICATE-----\nMIIB..."]}
```

The file is the document itself, one line of at most 16 KiB; one line feed
may end it. There is no envelope, no tag and no signature. None could be
made, since the site's code is deleted when it takes the request (section
12), and none is needed: everything pledge acts on stands in the
certificate, signed under the bundle's `vpn.client_ca`, over a key pledge
holds. Whoever can change the file can withhold it, which leaves the person
without a VPN, or send an older certificate of the person, which ends at
point 6.

| Member | Type | Meaning |
|---|---|---|
| `v` | number | `1` |
| `type` | string | `"vpn-certificate"` |
| `site`, `person` | string | those of the bundle the request answered |
| `chain` | array of two strings | the person's certificate, then the signer's intermediate that issued it, each exactly one PEM certificate, in which a line feed is allowed. The root is not in it: pledge has it from the bundle |

**When a certificate is good.** All of these. pledge takes none that fails
one, and then changes nothing: the certificate it holds and the profiles stay.
One function, for the document and for a renewal's answer.

1. `site` and `person` are those pledge is set up for, with a bundle that has
   `vpn`. (A renewal's answer has no document; this point is pledge's own
   then.)
2. The intermediate is signed by the key of `vpn.client_ca`, has basic
   constraints that say it is a CA's, and is valid now.
3. The person's certificate is signed by the intermediate's key, has no basic
   constraints that say it is a CA's, and is valid now. Exactly this chain of
   three: a certificate the root signs itself is refused.
4. Its public key is the VPN key, compared as a P-256 point: the key of the
   `vpn_request` pledge sent, or at a renewal the key it renews with.
5. Its identities are as below, and there is at least one.
6. Its start (`notBefore`) is later than that of the certificate pledge holds
   for the key. pledge keeps that start across restarts, so an older
   certificate is not taken back.

"Valid now" allows the tolerated clock difference of section 13, point 4, at
the start and none at the end.

**The identities.** pledge reads the e-mail form names (`rfc822Name`) among
the certificate's subject alternative names. A name whose domain is
`vpn.domain` or ends with `.` and `vpn.domain` is an identity:

- each is `<person>@<segment>.<vpn.domain>`: `<person>` letter for letter the
  bundle's, `<segment>` one DNS label, `[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?`.
  A name there of any other form (another login, two labels, upper case, the
  domain itself) refuses the whole certificate, and pledge names it: the site
  has issued what it must not;
- no identity twice;
- every other name, the person's mail among them, and every name of another
  kind is read for nothing: it makes no profile and refuses nothing;
- a certificate without an identity is refused: a site issues none to a
  person no segment admits.

**The profiles.** pledge writes one VPN profile per identity, from the
identities alone: no member of the document names a segment, so a document
cannot ask for a profile the certificate does not carry. A profile holds:

| What | Value |
|---|---|
| the name the person sees | `<site> <segment>`, for example `lab admins` |
| server | `vpn.server` |
| remote identifier | `vpn.remote_id`; the server's certificate is checked under `tls_root` |
| local identifier | the identity, `<person>@<segment>.<vpn.domain>` |
| authentication | by certificate |
| the identity used | the VPN key with the certificate pledge holds, one for all profiles of the site |

- pledge touches only profiles it wrote, known by an identifier made of the
  site and the segment.
- When it takes a certificate it adds a profile for each identity that is
  new, and removes the profile of each identity the certificate no longer
  has, after the new certificate is in place. Names change only with a new
  issue: a renewal keeps them (below). A person who leaves a segment's group
  has their certificate revoked (fundament's record, Q2 a) and gets a new one
  by enrolling again.
- How a profile is written on a Mac and where the VPN key lies there: the
  ADR `vpn-profiles-on-a-mac` of p-ledge (accepted 2026-12-06), one
  configuration profile per site with the VPN key in a PKCS#12 payload.

**Renewal.** At 40 of 60 days pledge renews at `vpn.signer` with the
certificate itself, as step-ca renews: the same key, the same names, new
dates. The answer passes points 2 to 6. What is replaced is the certificate;
the key stays. pledge writes the site's profiles again after each renewal, as
for a new certificate, and asks of the person what writing a profile asks (the
ADR says what). The signer's own TLS certificate is checked under
`vpn.client_ca`, the VPN CA, not `tls_root`: step-ca issues its TLS certificate
from its intermediate, which the VPN CA signs (fundament's page on a person's VPN certificate at enrolment).
A renewal the signer refuses is a state of its own: the person enrols again.

**After a full expiry** the person is enrolled again (section 12, and
`doc/a-persons-approval-keys.md`). The setup again sends a `vpn_request` over
the VPN key pledge holds; where it holds none, because the site added its VPN
later, it makes one, the only key a setup again makes. The answer is a
document of this section.

**Read by pledge** (`crates/p-ledge/src/vpn_certificate.rs`): the document and
the checks of a certificate, as one function for both. The signatures it
verifies are ECDSA, by a key on P-256 or P-384, with SHA-256 or SHA-384; a
certificate signed otherwise fails point 2 or 3. Of a certificate it reads the
signature, the validity, the key, the basic constraints and the e-mail form
names, and nothing else.

Examples, judged at 2026-12-10: `crates/p-ledge/contrib/eva-lab.vpn`, good
beside `eva-lab.pledge` and `eva-lab.enrolment`, and the refused ones in
`crates/p-ledge/contrib/vpn-refused/`, each with its fault in
`crates/p-ledge/contrib/README.md`.

Built: the command `vpn.certificate` of `control.sock` takes the file, passes it
through this function against the VPN key pledge holds and the bundle's `vpn`
(which a setup keeps), keeps the chain and the start of the person's
certificate in the state directory, so that point 6 holds across restarts, and
on a Mac writes the site's configuration profile for it and hands it to the
person (`crates/p-ledge/SPEC.md`, section 7; not run on a Mac yet). A profile
written for a certificate replaces the earlier one of the site, so the profile
of an identity the certificate no longer has goes with it. The VPN key with a
key holder, what ends a VPN key, and the renewal with the profile written again
and `pledge vpn profile` are built too (`crates/p-ledge/SPEC.md`, sections 2 and
7); the document is written by the site project.

## 15. The TLS revocation list

The site CA that issues the hosts' TLS certificates signs one certificate revocation list (an X.509 CRL, RFC 5280) of the
certificates it has revoked while the host stays in the site. It is the one document of this page that is not ours: its form
is the CA's, and what is fixed here is what the programs of the approval system take of it. The record is
[a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle](adr/a-hosts-revoked-tls-certificates-reach-pact-in-the-agents-bundle.md).

**The form**, the same in the broker's file, in the message `tls-crl` (`approval-connections.md`, section 5) and in the agent's
bundle:

1. **One PEM block** `-----BEGIN X509 CRL-----` to `-----END X509 CRL-----`, a line feed after each line, the last one optional,
   and nothing else in the file or the string.
2. At most **16 KiB of DER** (a site's writer drops a serial once its certificate has ended, so a list stays within it).
3. **Version 2**, and a `CRLNumber` that is positive and fits 64 bits. The site's writer uses the signing time in seconds, so
   that of two lists the higher number is the newer.
4. `thisUpdate`, and `nextUpdate` if the list has one, within the years 0000 to 9999.

**What a program judges.** The broker judges only 1 to 4 and hands the list on as it is, unverified. Its signature does not
make the list good. `pledge` and `pact` also require 5 and 6, and refuse a list that fails them; the list is then not kept (pledge) or
the bundle is refused whole (pact):

5. The list's **issuer** is the subject of the certificate in `tls_root`, byte for byte.
6. Its **signature verifies under the public key** of that certificate.

**Where it goes.** The broker's setting `tls_crl`, a path to the file. The broker to pledge, in one message of its own. The
agent's bundle, in the member `tls_crl` of the configuration line, a string, which needs `tls_root`
(`crates/p-act/doc/pact.md`). The site's writer (fundament) writes the file by rename, readable by the broker's user, and names
its path in the broker's `tls_crl`.

**What it is used for.** A TLS client that holds the list refuses a server certificate that is on it: `pact` for the services
it calls, `pledge` for the broker's certificate. Only the end entity is looked up, and a certificate whose issuer has no entry in
the list is accepted (the site has one issuer). **A list past its `nextUpdate` is used all the same and is said so**: a rule that
stopped every call of a site because the broker's copy is late would make the list's writer a single point of failure, and the
bound on a late list is the life of a host certificate (the operator's rule of 2026-11-20, `approvals.md` "decided in
principle"). Nothing here is fail-closed.

**Older programs.** An older `pledge` answers the message with `error` `unknown-type` and closes the connection; an older `pact`
refuses a bundle with a member it does not know. So a site sets the broker's `tls_crl` only where the pledge release it pins
and the `pact` of its sandbox hosts read it, and learns that by a finding, as for `backup`
([a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup](adr/a-site-learns-by-a-finding-whether-its-pinned-pledge-reads-backup.md)).
