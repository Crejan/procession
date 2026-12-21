# p-age - specification

The broker of the approval system: the one central program of a site. It
checks that a request may be put to a person, carries it to that person's
machine and the answer back, and registers delegations. Binary `page`: it
pages a person, and carries messages like a page.

The system as a whole is [`doc/approvals.md`](../../doc/approvals.md); this
document uses its terms (its section 1) and specifies only what the broker
does.

License: MIT OR Apache-2.0.

Status: stage 2 is built: the register, the two connections over TLS
(`doc/approval-connections.md`), passing a request through with persons and
hosts from two files (the site file and `directory.json`), the queue, the
clearance and the log; checks 0 to 3 (and 2a); the administrator's verbs
(`block`, `unblock`, `withdraw`, `status`, `init`, `serve`) over `admin.sock`,
and `check`;
blocking a person, a key or a delegation; the certificates the broker carries
and its own certificate; the list of services; of stage 3, a changed
`directory.json` taken while the broker runs, and its age; of check 4 (R10), that every group the delegation names is a
group the person is in. Not built: the other half of check 4 (a group of the service's binding for the host), `page load` and the other verbs, `page-sync`,
`page directory extend` and `resume`, and renewals. The name is a working name.

## What it is for

- A person's machine is behind NAT and often asleep; a service is somewhere
  else. Both connect out to the broker, and it joins them.
- Whether a person may have an action carried out on a host is a site's
  rule. The broker is the one place that evaluates it, so that no service
  has to hold the rules.
- An administrator needs one place to stop a person or a delegation at
  once.

## What it must not be able to do

- **Release an action.** A service acts only on an approval signed by the
  person's machine. The broker has no key a service would accept in its
  place.
- **Say who a person is.** Persons' keys are certified by the approvals CA, whose
  key is not here.
- **Put a foreign request in front of a person.** pledge checks itself that
  a request is from one of its own agents.

Anything that would give the broker one of these is a defect, not a feature:
a broker that renews certificates, a service that accepts a clearance alone,
a pledge that trusts the broker's word about a delegation.

## What it is trusted for

Keeping away from a person what the site would not let them have carried
out; honouring withdrawals and blocks; being there. Taken over, it can let a
person exceed their rights (with that person's own approval), ignore an
administrator's blocks, refuse everything, and see who asks for what.

## What it does

**It proves who it is.** Its key is certified by the approvals CA under the name
`broker`, which no person can have. It signs every clearance with it, and
everything it tells a pledge in its own name. Its TLS certificate is one that
the pledge and the services can verify, from the site's TLS root (the approvals CA's
key is the anchor for signatures only, never for TLS). A pledge or a service
that cannot verify both treats it as absent.

**Two kinds of connection**, both inbound, both TLS (version 1.3 only, no client authentication: who the peer is, is what it signs):

- from a person's pledge, signed in with that person's connection key. It
  stays open while the machine is awake.
- from a service, which signs each request with its own key, certified by
  its host's key; the connection itself needs no sign-in. A connection that
  begins with `service` brings a service's entry and nothing else.

**For a request from a service**, in this order; the first failure is the
answer, a refusal with its reason:

0. The call's deadline has not passed and is not more than 10 minutes
   ahead of the broker's clock, plus the 60 seconds of clock tolerance
   (`p_act::limits`; the tolerance applies to the bound ahead only). This
   bounds what the broker holds; it is a limit, not a trust.
1. The request is signed by a service key that a host of the site project
   certified, and host and service are the ones the call names.
2. The call is signed under a delegation that is registered, not ended, not
   withdrawn (`src/register.rs`).
2a. The broker is ready: it has a valid certificate of its own and usable
   directory data. If not, the request is refused (it has passed 0 to 2) with
   `not-ready` for the certificate, `directory-stale` for the directory, and
   `not-ready` if both hold; it is **not held**. A request already held stays
   held to its deadline, and an approval that comes back during the state is
   refused with the same code and logged `approval-lost:<code>`.
3. The delegation's person is enabled for the broker (in the site file and
   active in `directory.json`) and not blocked. **The order of 2a and 3 is not
   quite this:** a person who is *blocked* is refused `person` together with
   the delegation lookup of check 2 (stronger reasons first), so before 2a,
   whether the broker is ready or not; only "not enabled" comes after 2a.
4. That person may have this action carried out on this host
   (`doc/approvals.md`, R10): every group the delegation names (read from
   the extension `groups@procession` of the agent's certificate,
   `doc/approval-formats.md`, section 3.1, and from nowhere else) is a
   group the person is in at that moment (by `directory.json`'s `members`;
   a group the site file does not name counts as not a member), and at
   least one of them is among the groups that the service's binding names
   for this host. Every one, not one: a delegation can only narrow what the
   person has, and a service that grants by the certificate's groups may
   believe them only because the broker refuses a delegation that names
   more. Where a group may log in (`access`) plays no part. The refusal is
   `not-entitled`; the check is made again for an approval that comes back
   (the checks of a held answer given again). **Built: the every-group half.**
   Not built (stage 3): the binding half, which needs the `services` of the
   site file; until then no binding is read and a delegation with no group
   passes.
Then it passes the request to that person's pledge. If that pledge is not
connected, the broker keeps the request and passes it on when the pledge
connects; per agent it keeps as many as the site's setting allows (five by
default) and refuses further ones. Either way it
waits until the request's deadline, and no longer. An approval that comes back gets the broker's clearance (a
signature over the same request, with the time) and both go to the service.
A decline goes back as it is; a refusal goes back with the pledge's own reason, and any other reason (a broker's, or one the
broker does not know) is passed on as `unknown`, logged `refused:unknown`. At the deadline the broker
forgets the request. **No clearance is given for a person who is not enabled
at that moment** (`directory.json` can change while a request waits): the answer
is `refused` `person`, logged `refused:person`. The checks of a held answer given
again (below) are run for an approval that comes back as well, so that a
delegation that has ended meanwhile refuses it `delegation`, logged
`approval-lost:delegation`.

**A clearance that cannot be signed.** When `ssh-keygen` fails to sign a
clearance, the approval stays held and nothing is said to the service. The
sweep (every second) tries the signature again, after running the checks of a
held answer given again (below), for at most 10 seconds from the first
failure; a later success is delivered as a normal `approved`. Still failing
after 10 seconds, the answer is `refused` with the reason `not-ready` (`busy`
is not used for this), held and delivered like any other answer, and the
approval is dropped with it; the log has `approval-lost:sign`. Each failed
attempt is one line on standard error with `ssh-keygen`'s exit status, never
its output. While the signature is tried again the pledge's answer has come:
another answer for the request is ignored, and the request is not put to a
pledge that signs in again. A deadline that passes meanwhile ends it
`expired`. The same holds when the clearance of a held answer given again
cannot be signed.

**A held answer given again.** An answer that was not delivered (the service's
connection broke, and a dead one is noticed only after 90 seconds of silence) is
held, and given again when the same bytes are submitted. A held **`approved`** is
not given as it was: the approval is the pledge's and stays the same bytes, but
the clearance is the broker's and is **made anew, with `at` = now**, after the
checks for the request are run again at that moment (the approval's key is not
blocked; the delegation is registered, not ended or withdrawn, its person not
blocked, no blocked key behind it; the broker is ready; the person is enabled).
If one no longer passes, the answer is `refused` with that reason, held in place
of the approval, and the log has `approval-lost:<code>` (the not-ready rule is
the same: `not-ready` or `directory-stale`). If the new clearance cannot be
signed, the rule above applies: the service is told nothing until it is signed
or the 10 seconds are over. One rule, with no age test on the old
clearance: a resubmission within the 60 seconds a service accepts a clearance for
gets a new one as well. The first delivery, to a connection that holds the
request, is as it always was.

It does not check the approval. That is the service's.

**For a service's entry** (`doc/approval-formats.md`, section 13; the message,
the answers and the limits: `doc/approval-connections.md`, section 4), the
first failure is the answer:

1. It reads: the message's form, the sizes, the document.
2. Its host is in the site file, and the host's certificate certifies the key
   the file has for it.
3. It is good, with that key as the trust in the host's key.
4. It is later than the entry of the same host and name in the list, which was
   taken at least 60 seconds ago (an entry read from `services.json` at start
   has no time of being taken: the first renewal after a restart is taken at
   once); or it is a new service and there is room for
   it (8 entries of a host, 512 in all).
5. It can be stored. What cannot be stored is not kept: what a pledge was told
   must survive a restart.

Then it takes the place of the older one, is stored, and is sent to every
pledge that has its standing; the service is answered `kept`. Until a signature
by a host of the site verified, the service is told `bad-entry` and nothing
more, with two exceptions: `at-ahead` (the entry's own time is more than 60 seconds ahead of the broker's clock, which is checked
before any signature) and `unavailable` (the broker's `ssh-keygen` cannot be used). The log has one line for every entry that was looked at, with the host,
the name, the hash of the document and the code: `entry-kept`,
`entry-refused:<code>`, and at the start `entry-dropped:<code>`. Nothing else
of an entry is logged, and no key.

The broker keeps an entry only so that a pledge need not ask the service. It
makes no entry and alters none, and **what it keeps decides nothing**: a pledge
verifies each entry itself, against an anchor the broker does not have.

**For a pledge:**

- it registers a delegation the pledge sends: the certificate, verified
  against that person's delegation key from the site project; the groups it
  records for the delegation are the certificate's, **without** any that fails the
  account rule (dropped from the record without a refusal), while check 4 judges the
  certificate's full set;
- it takes withdrawals from the delegation's own person;
- it sends what the pledge needs: an administrator's withdrawals and blocks
  concerning this person, renewed certificates, the names of the person's
  groups, the release of pledge the site has pinned (the optional setting
  `client_release`, `{"tag", "sha256"}`, `sha256` being `sha256:` and 64 hex digits; it decides nothing);
- after the standing it sends the entry of every service in its list, and each
  new one as it comes. A pledge that was told `not-ready` gets them with its
  standing.

**For an administrator**, on the broker's host: `page block` blocks a person or
one key, `page unblock` lifts a block, `page withdraw` withdraws a delegation
and `page status` says whether the broker is degraded and what it holds. They
speak to the running broker over a socket in its state directory (the
decision `admin-verbs-speak-to-the-running-broker`), never to
`register.json`, so that the rule for a register that cannot be written
holds for them: a restricting verb prints "blocked and stored" or "blocked,
NOT stored: <why>" and exits non-zero in the second case; unblocking is
refused while the register cannot be written. `page delegations` lists the
registered delegations; it is not built. `page load`, `page delegations` and `page log` are in the usage and end with
`not implemented yet` and exit 2.

**Who may block a key.** `page block --key` takes the fingerprint of a key of a person of the site file (any of the
four) or of a registered delegation; the key of a host or of a service is `unknown-key`, refused (exit 1).

**`page check [--config FILE]`** reads and builds everything `page serve`
would, in the same order and with the same refusals, and looks at the state
directory as the first step of binding `admin.sock` does, but binds nothing,
makes no file or directory, writes nothing to the log and leaves the register
and the state directory's mode as they are. It exits 0 when `serve` would
start, otherwise with `serve`'s exit code and, after the prefix `page check:`, `serve`'s message for the first fault. A
missing register is a fault (`page init` makes it), and a missing state
directory is reported as the missing register. A successful check says in two
lines that `serve` would start and what only binding shows (what it did not check). By contrast **`page serve` makes** a missing state directory
(mode 0700, with its parents) and then refuses for the missing register.

**`page serve` stops in order on SIGINT only.** SIGTERM ends the process at once with no clean end: `admin.sock` stays, and the next
start removes it only if nothing answers on it. The shipped unit (`contrib/page.service`) sets `KillSignal=SIGINT` for this; a person
who stops the broker from another unit or with `kill` sends SIGINT.

**`page --version`** prints the crate's version and the commit the binary was
built from: `page 0.0.0 (built from <commit>)`.

The verbs' exit codes have one meaning each; each verb's `--help` and usage
print this table in a shorter wording (the codes and what they stand for; the
help of the verbs does not repeat every clause):

| Code | Meaning |
|---|---|
| 0 | done (and stored, where something is stored) |
| 1 | refused (an unknown person, key or delegation; unblocking while the register cannot be written) |
| 2 | usage |
| 3 | no usable answer on `admin.sock`: no broker answers, or this account may not connect (it is not root, not the broker's own account, or, with `administrators_group` set, not in the group; the directory is 0710 and the socket 0660 then), or the broker dropped the connection (with `administrators_group` set, the broker's own account is accepted and dropped unread), or the answer does not parse. The message of the client says which of these can be meant; the exit code is one |
| 4 | in force but NOT stored (block, withdraw) |
| 5 | the broker is degraded: the register cannot be stored, or there is no valid `directory.json`, or it is past `directory_max_age_seconds` (`status` only; nothing else returns it) |
| 6 | an enabled person has no valid certificate for a purpose, or the `certificates` directory is refused whole (`status` only; the second condition shows instead of the person list) |
| 7 | the broker has no valid certificate of its own and issues no clearances (`status` only) |

`page status` also says how many services are in the list, and the host, the
name and the `at` of each: `services listed: N`, then a line for each. They
change no exit code.

When more than one of 5, 6 and 7 holds, `status` returns the gravest, 7, then 5, then 6 (nothing is vouched for at all; the register cannot be stored; some person cannot be approved), and prints a line for each; the exit code is the gravest condition and the lines are the complete list. Each code has one meaning.

**Silence, `ping` and the limits.** Every `ping` is answered with a `pong`
(`{"schema_version":1,"type":"pong"}`), on a pledge's connection and on a
service's. A connection of either kind on which the broker has **received
nothing** for 90 seconds (a `ping` counts, what the broker sends does not) is
closed with `error` `timeout`; the setting is one, `silence`. A pledge pings
every 30 seconds; a waiting service pings every 30 seconds and resubmits the
same bytes after 90 seconds of silence; a request whose service connection broke
(or was cut) stays held and is answered on the resubmission. A line that is begun
must be finished within 10 seconds, a service sends its `submit` within 10
seconds of connecting, a pledge answers the challenge within 10 seconds.
- **Connections:** `max_connections` (512) in total and
  `max_connections_per_address` (**64**) from one source address; both are
  settings. A source address is not a machine: an office behind one NAT address
  has every person's pledge on it, and one host's services hold one connection per
  waiting request.
- **Signature work:** at most 8 verifications of a stranger's signature at once,
  hard-coded (a property of the program, not of a site). Three paths use the places, and
  each says something different when none is free: vetting a request is refused `busy`;
  a service's entry is answered `not-kept` `busy`; a pledge's sign-in is answered `error`
  `signin` (the same as a wrong key). The broker's own signing (a standing, a clearance)
  and the checks of a registered agent's certificate and of its own certificate run one
  at a time under the core's lock, outside these places.
- **Beyond the limits:** a connection past `max_connections` or past
  `max_connections_per_address` is closed at once, before TLS, with nothing sent to
  the peer and nothing logged. The TLS handshake has its own limit of 10 seconds.
- **Requests held:** `waiting_per_agent` (5) per delegation, a setting. There is
  no limit per person and none in total, because a request is held only after
  checks 0 to 2, so only under a registered delegation, which exists only by the
  person's own issuing with a presence check, and each holds at most five: a
  stranger adds nothing to the held set.

**The broker's own certificate** is not in that directory and has no member in
the configuration: its path is derived, `<broker_key>-cert.pub` beside the key
(`ssh-keygen` finds the key by the certificate's name), and `page status` names
it. `site_ca` (the path to the approvals CA's public key) is required: there is no
mode, test support included, in which the broker does not check its own
certificate. It is checked at start and once a minute: its one principal is
`broker`, issued by the approvals CA, valid now, no critical option, no extension, and
it certifies the key the broker holds (the broker reads `<broker_key>-cert.pub`,
checks it with `p_act::sign::check_broker_certificate` and compares its key with
`<broker_key>.pub`; the time it judges itself, so that "not yet valid" and
"ended" are told apart). A broker without a
valid one, and a broker with **no usable directory data** (no valid
`directory.json`, or the one it holds is past its age, "While the broker runs"
below), are **not ready** and vouch for nothing; the two are
the same state to a pledge, and the message says which (`reason`):
- an approval that comes back is answered to the service `refused` with the
  reason `not-ready`, with no clearance; the broker logs `approval-lost:not-ready`
  and says on standard error whose approval was lost;
- a pledge that signs in is let in (the sign-in itself needs only the person's
  row and key from the site file: no `error`, no closing), gets `ready` and then
  `{"type":"not-ready","reason":"certificate"}` or `...,"reason":"directory"}`
  in place of a standing, and the connection stays open; on it only what
  restricts is served (`withdraw` is taken and answered as always; a registration
  is answered `not-registered` with `unavailable`); requests wait; when the
  data is good again the broker sends the standing and what waited, without a
  new sign-in;
- a pledge already connected when the certificate ends, or the directory data
  ages out, is told `not-ready` once (the sweep sees it, every second), and the
  same holds from then;
- **if both hold at once the reason is `certificate`**: without its certificate
  the broker could not sign a standing anyway.
`not-ready` is a code of its own; `busy` keeps its one meaning (too many open).
A clearance that cannot be signed for 10 seconds is answered `not-ready` as
well, logged `approval-lost:sign` (above).
What stays refused with its own reason is a request that needs a clearance:
`refused` `directory-stale`.

**`ssh-keygen`.** Every signature is made and verified by the system's
`ssh-keygen`, started only through `p_act::keygen::Keygen::system` (the broker
starts it nowhere else): `/usr/bin/ssh-keygen`, owned by root with the
directories above it, a cleared environment, version 8.9 or later. When it
cannot be used the broker can verify and sign nothing; `page status` then has
a line of its own, `ssh-keygen-unusable`, with the reason. It has the same
meaning as code 7 (the broker vouches for nothing), so it has the same exit
code and no code of its own.

**`page status`** prints every condition that holds, one line each, and exits with
the gravest, in the order 7, 5, 6; the exit code is the gravest condition and the
lines are the complete list. `page status --format json` gives the same list as
an array of `{"code","condition","detail"}`, `[]` when none holds. With the
broker's certificate valid it shows the days left.

**Certificates.** The certificates of persons' approval keys that the broker
carries to pledge are a separate input, not part of the site file (which has no
`certificates` member). The configuration has two members for them: `site_ca`, the path to the approvals CA's public key (one line, read
with the settings rule), which is **required** (the broker's own certificate is always checked against it), and `certificates`, a directory,
which is **optional**. Without `certificates` the broker carries no certificates, `page status` has no certificate lines and
exit 6 does not arise from a person's missing certificate. The broker reads the
files named `*-cert.pub` in it (OpenSSH's own convention; the writer's is
`<login>-<purpose>-cert.pub`) and nothing else there: a plain `*.pub` beside
them is not opened. The person, the purpose and the key are read from the
certificate, never from the file's name. The directory and each file follow
`p-ermit`'s settings rule (owned by root or the broker's user, no write bit for
group or others; a file that is a link is not a regular file); a directory that
fails it is refused whole and nothing is carried. Each certificate is checked
when it is loaded with `p_act::sign::check_approval_certificate` against the
approvals CA (one line, a user certificate with the one principal
`<person>:confirmed` or `:automatic`, no critical option, signature and issuer),
for validity now, and against the site file: the person must be in it with keys,
and the certified key must be the one the site file lists for that person and
purpose. One that fails is **not carried** and is reported on standard error
with its file and the reason, and counted in `page status`. They are read at
start, and again by the sweep, at most once a minute, when the directory's
listing changed or a carried certificate has ended or one not yet valid has
begun; a connected pledge whose person's set changed is sent a new standing.
The broker never makes or changes a certificate. `page status` shows how many
are carried, how many were not, and each enabled person who has no valid
certificate for a purpose (exit code 6).

**The revocation list.** The configuration has an optional member `tls_crl`, a path to a file with the site CA's revocation list
(`doc/approval-formats.md`, section 15). The broker reads it at start and again by the sweep, at most once a minute, when it is
another file than it read (modification time, length or inode), as it does the certificates; it follows the settings rule (owned by
root or the broker's user, no write bit for group or others). It judges **only the form** (one PEM block `X509 CRL`, at most 16 KiB
of DER, version 2, a `CRLNumber`) and never verifies the signature or says that a host is revoked: pledge does that under the TLS
root. What it holds it sends to every pledge it vouches for in the message `tls-crl` (`doc/approval-connections.md`, section 5),
after the standing and the entries at every sign-in and once to each when the list it holds is another one. A file that is missing at start, or that is there and fails the form, is not taken: the list held stays, nothing is sent, and one
line goes to standard error; a file that disappears later is silent and the list held stays. Nothing stops because the
list is old, missing or wrong. `page status` shows `tls crl: number N, next update T` (read from the file, not verified), or
`tls crl: none held`; it is no condition and changes no exit code, so that the site's monitoring can alert on a list near its time.

The socket is `admin.sock` in the state directory. **Who may use it** is one
rule, read from the kernel with `p_ermit::peer` (re-exported by `p_act::peer`):
without `administrators_group`, root and the broker's own user; with it, root
and the members of that group, and not the broker's own user (the next section).
A peer whose credentials cannot be read is dropped, told nothing.

**Who may use the socket: `administrators_group`.** Through `sudo` a caller
arrives as uid 0, and a name the client passes (`SUDO_USER`) is the client's
word and is never recorded. So that the register says *who*, the person must
be the peer: the members of one group connect to `admin.sock` as themselves.

- **The member.** One optional config member, `administrators_group` (a group
  name; in stage 3 it comes from the site file, in stage 2 this member is the
  source). Absent: root and the broker's own uid are admitted (without a group
  the broker commonly runs in a person's own account, in tests or a single-user
  setup, and that person administers it). Present: root and the group's
  members are admitted, and **the broker's own uid is refused** (with a group
  the broker is a service account that is in the group only so that it may set
  the socket's group). Either way the record for the own uid is the ordinary
  `by {kind: administrator, uid, account}`. It is
  resolved to a gid **once, at start**. An unknown name, group 0, and the
  broker's own primary group (which would admit every process of its user) are
  refused, naming the member, and so is any system that cannot tell the groups
  of a peer ("not supported here": Linux only, `SO_PEERGROUPS`); there is no
  fallback to a lookup.
- **The socket, and the directory as the guard.** There is no `umask` call (it
  would need libc); the state directory keeps everyone else out while the socket
  is made, in this order, and the broker does nothing that accepts before the
  last step has passed:
  1. the state directory is **checked, not only set**: the broker's own, a real
     directory and not a link, mode exactly 0700 (a 0710 left by a former run is
     made 0700 first; anything else refuses the start);
  2. `bind`; then `chmod 0600`. Between the two the socket carries the process
     umask's mode, inside a directory no one else can enter;
  3. the socket is given to the group, group = the gid, mode 0660;
  4. **only after that** the directory is given to it, group 0710 (the group may
     traverse it, nobody else may do anything; `register.json` stays 0600);
  5. both are looked at again (`lstat`); any difference refuses the start;
  6. only then is anything accepted, and the broker says `page: ready` on
     standard error.
  The broker's account is in the group as a supplementary group (the unit's
  matter) so that it may set it. Without a group, steps 1, 2 and 5's look at the
  mode are the same, and the socket stays 0600.
- **Admission, per connection, from the kernel only.** Peer uid 0; or the
  peer's groups contain the gid: its primary gid (`SO_PEERCRED`) or one of its
  supplementary groups (`SO_PEERGROUPS`). No name service decides admission.
  **The broker's own user is refused although it is in the group.** A peer whose
  groups cannot be read is dropped, never admitted. Everyone else is dropped
  without reading, as on every socket. Membership counts when the connection is
  made; one command per connection; nothing is cached.
- **Rights.** Members have the same rights as root on this socket: `block`,
  `unblock`, `withdraw`, `status`. There is no split in stage 2.
- **The record** is as decided: `by {kind: administrator, uid, account}`; the
  uid is the record, the account is `account_of` as of then and never stands
  between a verb and its answer. Nothing new is stored.
- **Root** may do everything. `page` run as uid 0 while a group is configured
  does the work and says on standard error: `page: recorded as root; run without
  sudo to be recorded by name`. Exit codes are unchanged.
- **`page status`** says `administrators: group NAME (gid N)`, or, without a
  group, `administrators: root and the broker's account (uid N)`.
- **Who is in the group is the operating system's matter**, not the broker's.
Blocking a connection key ends and refuses its connection (a pledge signed in
with it is closed with `error` `blocked` at once, and the next sign-in with it is
refused `blocked`); blocking an approval key means no approval by it is given a
clearance (the sign-in is not stopped, and the key is in the standing's
`blocked_keys`); blocking a person's delegation key refuses every call under
its certificates at check 2 (`delegation`) and a registration (`not-registered`
`blocked`); blocking an agent's key (a delegation's identifier) stops that
delegation at check 2 (`delegation`) and refuses its registration (`blocked`).
Requests held under a delegation that a key block stops are refused. A
person who is blocked and connected gets the standing with `blocked: true`
and stays connected, so that the block arrives signed; their next sign-in is
refused `blocked`.

**From the site**, in two files ("What `page load` reads"): the site
file (persons = name and approval keys, hosts with their keys, the groups the
site names; service bindings with the groups they name are stage 3, not built)
and `directory.json` beside it (who is active, who is
in which group). The first comes from the site project when the broker's host
is converged; the second from the same converge on a local site, from the job
`page-sync` on a directory site (stage 3). The broker does not know what a
directory is. It holds a copy and nothing else: no rule is made here.

## The configuration file

`/etc/page.json` is the default path; `--config FILE` (for `serve`, `check`, `init` and the administrator's verbs) names another. It
is one JSON object, an unknown member refused, a file that anyone but its owner or root can write refused. **Required** members: `site`,
`listen` (a list), `tls_cert`, `tls_key`, `broker_key`, `state_dir`, `log` and `site_ca`; optional: `certificates`, `tls_crl`, `administrators_group`,
`client_release`, `waiting_per_agent`, `directory_max_age_seconds`, `max_connections` and `max_connections_per_address`. The administrator's verbs read this file too, so every member
of `administrators_group` needs read access to it, and a `directory_max_age_seconds` out of its range makes every verb exit 2.
`tls_cert` is read under the same rule as a settings file, and `tls_key` under the secret-file rule (the running
user's or root's, no permission for group or others); a refusal names the member.

## What it keeps

- The register of delegations, until each one's end. On disk it is
  `register.json` in the state directory: the file readable and writable by
  its owner only (0600, the directory 0700), with a member `v`, replaced by
  writing a new file and renaming it. The broker refuses to start on a
  register it cannot read whole, and on a missing one: a deleted file and a
  damaged file are the same doubt, and an empty register in their place
  would drop blocks without a word. The first start is explicit: `page init`
  creates the empty register and refuses if one exists.
  The clearance names the approval it cleared (`approval`, the hash of the
  armoured signature as pledge made it) and the standing says when the broker
  made it (`at`, the broker's clock, UTC to the second, shown and never decided
  on). At `v` 1 each delegation also records
  its groups (from the certificate's extension), the key's label and when it was
  registered; each block and each withdrawal records when it was made and by
  whom: `"by":{"kind":"pledge","person":...}` for the person's own pledge, or
  `"by":{"kind":"administrator","uid":N,"account":"name"}` for the administrator whose
  user `p_act::peer` read on `admin.sock`. The **uid** is what the kernel said
  and is the record; the **account** name is the name the system gave that uid
  at that moment, for a reader (it can change later, so it is never used to
  decide anything) and is left out if it cannot be looked up. Every name, label,
  group and account in the register is validated when it is read back
  (`p_ermit::text`, and the name patterns): a register with one that fails is
  one the broker cannot read whole, and it does not start.
  - **The lookup never stands between an administrator and a block.** The
    account database may be slow or hang (a directory site reaches it through
    the name service). The restriction takes effect and is stored with the uid
    first; the name is looked up afterwards, off the path that answers the verb,
    and added to the entry if it arrives. An entry without a name is complete.
  - **An administrator who acts through sudo arrives as uid 0.** The record says
    uid 0 and nothing more: `SUDO_USER` and anything else the caller could set
    is not read. The trail is as honest as the peer lookup and no more: on most
    hosts it will say uid 0. A site that wants names in it has its
    administrators run `page` as themselves, which needs
    `administrators_group` (above).
  - **Nothing is ever decided by the account database**: not who may connect,
    not what a verb does; the name is shown beside the uid, uid first.
- When the register cannot be written, what happens goes by direction. A
  change that restricts (a block, a withdrawal, forgetting a registration)
  takes effect in memory at once, always, and its caller is told that it is
  in force but not stored, with a non-zero result: the administrator's verbs
  say "blocked and stored" or "blocked, NOT stored: <why>". A change that
  permits (registering, lifting a block) is refused: nothing is permitted
  that would not survive a restart as recorded. From the first failed write
  the broker is degraded: its status output and stderr say so, it tries the
  whole write again on every later change and at least once a minute, and
  it leaves that state when a write succeeds. Degraded, it goes on serving
  with what it holds in memory. To a pledge the two cases look like this
  (`doc/approval-connections.md`, section 5): its withdrawal is answered
  `withdrawn` with `stored` false; its registration is answered
  `not-registered` with the reason `unavailable`, and the connection stays
  open.
- Blocks, until lifted.
- The list of services: the latest entry of each service, as the service signed
  it. On disk it is `services.json` beside the register, in the form
  `{"v":1,"entries":[...]}` with each entry in the form of
  `doc/approval-formats.md`, section 13; mode 0600, replaced by writing a new
  file and renaming it. The broker refuses to start on a list it cannot read
  whole. **A missing one is an empty list**, unlike a missing register: it
  holds no block, and nothing that a service does not say again. When the site
  file is read, an entry is dropped, from the file as well, if its host is not
  in the site file or the site file has another key for it. `page check` reads
  the list and writes nothing.
- A log of every request and every service's entry: when, from which host, for
  which person, what became of it. Not the parameters of the action; those are
  in the person's record and the service's. The setting `log` names a file the lines are
  appended to, or is `stderr`: the same JSON lines on standard error, and no
  file made (a file of that name is written `./stderr`). A file it makes is mode
  0600; it refuses to start on one that group or others can read. There an entry is a
  line that starts with `{`; what the broker says to the operator starts
  with `page`. The `result` of a line is one of: `approval-returned` (the broker never writes `approved`: that is the service's to say),
  `declined`, `expired`, `cancelled`, `refused:<code>` (also `refused:person` and `refused:bad-request`), `approval-lost:<code>`,
  `ignored:answer`, `ignored:cancel` or `ignored:ack` (an answer, a cancel or an acknowledgement for no held request),
  `foreign-withdrawal` (a pledge withdrawing another person's delegation), `directory-loaded:as_of=T`,
  `directory-sets:names=N,groups=N,empty=N`, and for a service's entry `entry-kept`, `entry-refused:<code>`, `entry-dropped:<code>`.

- Requests waiting for a pledge to connect, each until its deadline.

It keeps no request beyond its deadline. An answer, an approval included,
it holds in memory until the service has acknowledged it or the deadline has
passed, whichever is first, so that a connection lost at the last moment
does not cost the person a second dialog. Never on disk, never past the
deadline. An approval is not a secret and is of use only to the service
whose request it signs.

The register's `v`: `blocked_keys` was added with `v` still 1 and "a missing
member is empty", **this one time**, because no register exists outside tests
yet. From now on a member that is added is a new `v`, and a reader refuses a
`v` it does not know (it does).

A delegation is known in the register by the SHA-256 fingerprint of the
agent's public key (`doc/approval-formats.md`, section 3.1).

## Order of work

1. The register, the two connections, passing a request through, checks 0 to 3,
   the administrator's verbs and blocking (a person, a key, a delegation), with
   persons and hosts from two files. **Built**: stage 2 of `doc/approvals.md`.
2. `page load` from the site project, check 4 (R10), `page-sync`,
   `page directory extend` and `resume`. Stage 3. Built of it: the reread of
   `directory.json` and its age, and the every-group half of check 4.
3. Renewed certificates and group names to the pledges.

## What `page load` reads

The broker has **two inputs, the same on every kind of site**: the site file,
and `directory.json` beside it. A person is **enabled for the broker exactly
if the site file has the row and `active` of `directory.json` has the name**. A person who
is not in the site file is unknown: no sign-in, no clearance, no key held for
them. A person who is in it and not active is as `enabled: false` once was: no
sign-in and no clearance (their row stays; blocks and withdrawals still
work).

**The site file** (from the model, by the converge of the broker's host) has
the members `v`, `persons` (name and approval keys), `hosts` (with their keys)
and `groups` (the groups the site names). **It carries neither `enabled` nor
`members`**, on any kind of site; either is refused as an unknown member. `v`
is `1`. Service bindings, the groups each service names for a host, are what
check 4 needs: stage 3, not built, and there is no `services` member today
(below).

**A person's `name` is the login of that person's Unix account** on every host
of the site, in the one syntax of `doc/approval-formats.md`, section 2. The
broker checks the syntax; that the name is the account's is the site's to
guarantee. A host's name keeps its own rule (`[A-Za-z0-9._-]`, 1 to 64). The
same wider rule is what the broker asks of a name it only reads back or
restricts by: a name of `directory.json`, a person in the register on disk,
the person `page block` and `page unblock` name. A name there that is no
person of the site file admits nobody, and a block must reach a name written
before the syntax held.

**`directory.json`** (beside the site file; written 0644 by write-then-rename
by its writer, read with the usual file checks of `p_act::settings`):

```json
{"v":1,"source":"model","as_of":"2026-11-19T10:15:00Z",
 "active":["alice","bob"],
 "members":{"rt-operators":["alice"],"admins":[]}}
```

`source` is `model`, `freeipa` or `hosted-ldap`; it is shown by `page status`
and decides nothing. `as_of` is the writer's time, UTC to the second; it is
shown. A writer gives **every group the site file names as a key of `members`**,
possibly with an empty list, and `members` holds only persons that are in
`active`; the broker does not need the first to hold (below). R10's membership
comes from `members`.

**Each file is read and checked on its own, and replaces its predecessor when it
is valid in itself.** Nothing waits for the other: a converge that removes a
person or a group from the site file must not be held back until a fitting
`directory.json` arrives (a restricting change waiting on an outside system).

- **Refused whole, the file the broker holds standing** (the file contradicts
  itself or its form): the site file: a missing or unknown `v`, an unknown
  member of the object (`enabled` and `members` among them), a person's name that
  is not a login (above), a host's name outside its character rule, a person's keys that are not four different Ed25519 or
  ECDSA P-256 keys, a name or a group twice. `directory.json`: a missing or
  unknown `v`; an unknown member of the object; a `source` outside the three;
  an `as_of` that is not a UTC time to the second, or is more than 60 seconds
  ahead of the clock; a name outside the wider character rule (above); a name repeated
  within one list (`active`, or one group's); a key of `members` repeated; a
  name under `members` that is not in `active`.
- **What the broker decides from is the intersection, computed at load.** A
  person is enabled if the site file has the row **and** `active` has the
  name. A group's members are the names under its key that are enabled
  persons. A name in `active` or `members` that is no person of the site file
  is **ignored**; a key of `members` that is no group of the site file is
  **ignored**; a group of the site file that has no key in `members` is
  **empty**. Each of these only restricts, so no order of arrival admits what
  neither file admits, and nothing waits.
- **So that the tolerance does not hide a writer's fault**, `page status`
  prints, beside `directory: source S, as of T`, the counts and (escaped, the
  first ten) the names of the three kinds: `names not in the site file`,
  `groups not in the site file`, `groups of the site file without members key`;
  the audit log gets one line, `directory-sets:names=N,groups=N,empty=N`, when
  the view made at start has sets that are not all empty, and when a view taken
  later has sets that differ from the held one's (on standard error when `log`
  is `stderr`; there is no line of its own there). **The exit code is unchanged
  by them.**
- **At start:** the site file is required (missing or refused, there is no
  broker). `directory.json` is not: without a valid one (missing, or refused on
  its own faults) the broker is in **the same state as with a directory that is
  too old** (`directory-stale`) and looks the same:
  nobody is active, so **no standing and no clearance** is issued to anyone: a
  pledge that signs in is let in without a standing and told `not-ready` with the
  reason `directory` (above); a request that needs a clearance is `refused`
  `directory-stale` once its delegation is valid (stronger refusals such as
  `delegation` come first); a registration is refused (`unavailable`: p-act's
  `not-registered` has no `directory-stale`); blocks and
  withdrawals work and are the register's, and `page status` says
  `directory: none (why)`, gives a condition line `directory-none` and **exits
  5** (degraded). Code 5 stays one meaning, "the broker is degraded"; the
  register that cannot be stored and a missing directory are two of its
  conditions, each with a line of its own. Why start rather than refuse: that
  only restricts, and a broker that cannot start because an outside system's
  file is late is a worse failure for the persons waiting than one that refuses
  everyone and says why.

`directory.json` is beside the site file; no member of the configuration names
it.

### While the broker runs

**A changed `directory.json` is taken without a restart and without a verb**;
its writer gets no right on the broker, it writes a file by rename. The sweep
looks at the file once a minute and reads it when its device, inode, size or
modification time differ from the last look (a change of owner or mode alone is
not seen). It is checked on its own, as at start.

- **Valid:** the view is made anew from the site file the broker holds and
  replaces the held one in one step. The log has `directory-loaded:as_of=T`.
- **Refused, missing or unreadable:** the held view stands and goes on ageing;
  one line on standard error says why, once for each change of the file. With no
  directory held, `page status` gives the latest reason.
- **The site file is not read again**: a change there needs a restart.

**What a new view changes.** Requests that wait and answers that are held stay.
A connected pledge whose person's groups changed is sent a new standing. One
whose person is no longer in `active` is closed with `error` `signin`, and its
next sign-in is refused; requests waiting for that person are held to their
deadline and new ones are refused `person`. No clearance is given for a person
not enabled at that moment (above), and a registration still on its way from
such a connection is not taken.

**The age.** `directory_max_age_seconds`, an optional member of the
configuration file, from 60 to 31536000 (`page check` and `page serve` refuse
another value). The broker has no default; the value is the site's. Without it
the file does not age. The age is now minus the held file's `as_of` (0 for one
a little ahead). **Past the setting** the broker has no usable directory data:
the state of check 2a with the reason `directory`, toward services
`directory-stale`, as with no file: a pledge that signs in needs only the row
and key of the site file, and none is closed for not being in `active`. It is
judged at each use, so it begins on the second the file ages out; the sweep
tells connected pledges once. It ends when a valid file young enough is taken:
the standing and what waited are sent without a new sign-in. A valid file is
taken even if its `as_of` is earlier than the held one's, and ages from its own.
An older release refuses a configuration that has the member.

**`page status`** shows `directory: source S, as of T` (or `directory: none`),
and under it, whenever a `directory.json` is held, `directory age seconds: N
(directory_max_age_seconds: M)`, with `not set` for M without the setting.
Past the setting it has the condition line `directory-stale` with `as_of`, the
age and the setting, and exits 5; in `--format json` its `detail` is
`as_of=T,age_seconds=N,directory_max_age_seconds=M`. The age below the setting
is in the text form only: `--format json` lists conditions.

**Not built** (stage 3): `page-sync`, `page directory extend` and `resume`, and
the register's `directory_hold`. Stopping someone at once is `page block`; the
age is a bound on a failing writer.

**The file forms freeze with stage 3.** Until then the site file read today is
the stage-2 stand-in, and differs from the stage-3 form of the site project's
view:

1. `persons` is a list of `{name, keys}`, not a mapping by login; `hosts` a list
   of `{name, key}`, not a mapping by name.
2. `groups` is a list of names (the groups the site names), not a mapping with
   descriptions.
3. No `services` (check 4 is stage 3), no `ca`, no `settings`: the settings
   `waiting_per_agent` and `directory_max_age_seconds` are in the configuration
   file, and the CA is `site_ca`.
4. A person's `keys` are required: the four, each `{key, verified_on?}`, four
   different keys, none another person's or a host's, each Ed25519 or ECDSA
   P-256.

**Certificates are not part of this view.** The certificates the broker carries
to a pledge are products of the converge's signing step: a separate input
beside the view, with its own check (signed by the approvals CA; the name; the
validity), as above under "What it does".

## Open, each with a proposal

- **The name.** `page` unless a better one turns up.
- **Where it runs.** *Proposal:* one per site, on a host that can be reached
  from outside, as a service type in fundament's catalogue.
- **Whether `atticus-server`'s relay skeleton is a starting point.**
  *Proposal:* no. It was written for another protocol; the TLS and storage
  setup may be worth reading.
- **The interfaces**: the two connections. After the call, request and
  approval of `doc/approvals.md`.
