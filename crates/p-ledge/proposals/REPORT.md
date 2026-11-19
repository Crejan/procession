# p-ledge report: step 1 and three proposals

Branch `agent/p-ledge`. Commits: `b9edf9e` (SSH agent protocol and parsers),
`557dae9` (proposals, rename to follow the terms), the merge of `integration`
(4c8c58b..., clean) and the commit adding this report and the update of
`service-sock.md` to the designer's decisions (base64 signatures, separable
from its transport). Step 2 and 3 not started; `rating.rs` untouched.

## What changed

`src/agent/`: `message` (framing, 256 KiB limit, strict parse of the three
messages understood, replies), `sign_content` (strict login and SSHSIG
parser, reserved namespaces), `binding` (`session-bind@openssh.com`,
per-connection state), `host_key`, `known_hosts`, `wire`, `text`.
Dependencies: `ring`, `base64` (both already in Cargo.lock). Fixtures in
`testdata/` made with ssh-keygen 10.2 (throwaway keys).

Choices of mine: R9 refusal instead of Atticus's cleaning (login user and
SSHSIG namespace with control/bidi characters or over 200 characters are
not understood; empty namespace and non-empty SSHSIG `reserved` too);
any namespace ending in `@procession` (ASCII case-insensitive) is
reserved for every key; messages with trailing bytes are malformed.

## Verified

- `cargo test -p p-ledge --offline`: 73 pass (45 new). `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo doc` clean; pedantic
  clean for `agent/` (existing policy/rating/main still warn).
- Four mutations (invalid bind not failing, CA signature unchecked,
  reserved namespace unchecked, SHA-1 RSA accepted) each made tests fail.
- Real ssh-keygen certificates parse and match `ssh-keygen -l`
  fingerprints: ed25519 under an ed25519 CA, P-256 under an RSA CA
  (rsa-sha2-512), a user certificate, a P-521 key.
- Ported from Atticus: 15 malformed-login cases, login parsing, SSHSIG
  refusals (`atticus-` becomes `@procession`), unknown data, every
  supported host key type, wrong signatures, SHA-1 RSA, 1024-bit RSA,
  unknown key types, forged and tampered certificates, bind framing,
  direct/unbound/failed/forwarded/unverifiable routes, bind rules (second
  bind, session id moving, 16-bind limit), known_hosts naming, CA,
  revoked, hashed, patterns, unknown opcode.
- Not ported: Atticus "own peers sign silently", key roles, upstream
  forwarding, user-certificate login (not in the first version),
  `describe`/`sanitize` (step 2; sanitising is deliberately not done).

## Not verified

- No real `ssh`/`ssh-add` (no socket yet); session binding is tested
  against my own signed fixtures.
- `ring` has no P-521 and RSA only 2048..8192 bits: such host keys give an
  unverifiable binding, so logins to them are refused while a binding is
  required (Atticus supports P-521 and RSA to 16384).
- The designer now limits key types to Ed25519 and ECDSA P-256. My host key
  code also accepts P-384 and RSA, since servers' host keys are not ours to
  restrict; say if you want that narrowed.
- Sandbox: crates.io blocked (used `--offline`); Unix sockets cannot be
  bound under `$TMPDIR` (/tmp/claude-501) but can under `/tmp/claude/`;
  local ports not tested.

## The three proposals

- `proposals/service-sock.md`: `ask`/`answer`/`cancel`/`error`, `ref`,
  closed reason list, same messages for service-pledge, service-broker,
  broker-pledge; sign, record, send; separable from transport (section 10).
- `proposals/record.md`: JSONL, hash over the raw bytes of the previous
  line, entry types `request`, `signing-request`, `event`; no record, no
  approval; unshowable text never stored as text.
- `proposals/control-sock.md`: `command`/`reply` in the same envelope,
  command table, presence check on `serve`'s terminal in the development
  form.

## Needs

- p-act: `Ask`/`Answer` types and line codec (or I write them in p-ledge
  and move them); parse/verify for call, request, approval; whether its
  strict-text check is exposed (I have `agent/text.rs`).
- p-robe: review of `service-sock.md` from the client side.
- Orchestrator: socket directory/group decision (service-sock section 6);
  `/tmp/claude/` for socket tests; reconciling the envelope with p-age's
  connection messages; `@procession` reserved-namespace rule in
  `approval-formats.md`.

## Open questions for the designer

1. Fifth record outcome for a cancelled ask (proposal: `cancelled`).
2. A declined call asked again (proposal: allowed until deadline, counts
   toward muting).
3. Fineness of the reasons given to the agent (oracle?).
4. First entry kept after a year's trim (proposal: `trimmed` event plus
   reader derives it from `seq`).
5. Delegation identifier (proposal: fingerprint of the agent's key). Note
   the designer's change: the certificate has the person as only
   principal and `groups@procession`; check this still fits the record's
   `person`/`delegation`/`agent` members.
6. Presence check in the development form on `serve`'s terminal.
7. Private key crossing `control.sock` in `agents.start`.
8. Which way the 60 s clock tolerance tilts for a deadline.
9. Name of the connection key's namespace (reserved as part of the
   `@procession` family meanwhile).

## Update: rating moved to p-act (done)

Merged `agent/p-act` (Cargo.lock conflict resolved by taking theirs and
letting cargo add p-ledge's deps). `p-ledge` depends on `p-act` by path;
nothing in p-ledge used `rating` besides its own module, so
`src/rating.rs` and its export are deleted (no re-export). Tests: 65 pass
(73 minus the 8 rating tests, which live in p-act), clippy `-D warnings`
and fmt clean. Not started: step 2, the `ask`/`answer` codec.

## Update: `service-sock.md` revised after the review and reconciliation

Rewritten as the Unix-socket transport only: it refers to p-age's shared
exchange for `submit`/`answer` instead of defining them. Changes: `ask`
became `submit`; correlation by the request's hash, no `ref`, no
`duplicate-ref`; `by` on `refused`/`expired`; line limit 96 KiB; 16 open
requests as a transport parameter; door fixed (0710/0660 with a group, else
0700/0600; the service checks the other end); stage 1 refuses clearance
members, stage 2 requires them by configuration; unknown hash in `cancel` or
`answer` is ignored and logged. Section 7 lists each p-robe point and
whether I adopt it (not adopted: `shown`, `ping`). Section 6 states what
pledge keeps under either reading of R5 (A idempotent by hash, B refuse any
second submit); I recommend A.
Notes for the reconciliation: p-age uses `v`, the orchestrator keeps
`schema_version`; p-age's pledge reasons (`not-mine`, `replayed`,
`bad-call`, `above-ceiling`) differ from mine and p-robe adopted mine;
`detail` is dropped (no free text). `record.md` is unchanged: its
`cancelled` result and `request_hash` already fit; the "ask" wording
there is not used for messages. Seven questions remain in section 8.

## Step 2: `pledge serve` with keys in files

Merged `integration` (f4a97a7) first; the proposals now follow the designer
(service-sock section 6 and 8, record section 8, control-sock section 7), and
the reserved-namespace rule is "ending in `@procession`" (ASCII
case-insensitive).

### What exists

- **Reader and key holder as two processes.** `pledge serve` (reader) starts
  `pledge key-holder` as a child. The holder (`holder.rs`) opens the key
  files, and speaks a fixed binary format on its pipes: list, sign (blob,
  data), create, retire. It reads nothing inside the data. The reader never
  opens a key file. Same user, so it protects nothing here; the separation is
  in place for hardware. Keys: Ed25519 and ECDSA P-256, PKCS#8 files, mode
  0600, with a description file the holder returns unread.
- **SSH agent socket** (`agent_conn.rs`): list identities per program
  (`Policy::offered`), signing requests through `SignContent::parse`, the
  session rules of `binding.rs`, then `policy.rs` decides; dialogs for the
  verdicts `AskAdmission` and `CheckPresence`; sign through the holder; the
  record entry is written and flushed before the signature is handed over,
  and a record that cannot be written means no signature (tested with a
  failing sink). Muting after three declines in ten minutes with a notice
  (`mute.rs`). Programs are identified by the path of the connecting process
  (`peer.rs`: `SO_PEERCRED` / `LOCAL_PEERPID` and `proc_pidpath`). A program
  that cannot be named or shown gets nothing.
- **Rules of SPEC section 3 as built:** data not understood refused first for
  every program; a key pledge does not hold refused (`key-not-offered`) before
  any dialog; every login needs a verified host binding (a bound key too: its
  login is matched as `login <user>@<host>` against the names `known_hosts`
  gives the verified host); forwarded and failed-bind connections refused; a
  shared key signs SSHSIG in `git` and `file` only (added to `policy.rs`,
  with tests, as `KeyNotOffered`).
- **Record** (`record.rs`) as `record.md`: chain over raw line bytes, `flock`,
  fsync per entry, torn-tail repair, trim at start without re-hashing,
  `read_and_verify` (breaks reported, reading goes on). Entries: `signing-request`
  and events (`started`, `repaired`, `trimmed`, `key-created`, `key-retired`,
  `program-admitted/blocked/forgotten`, `program-muted`). Unreadable data is
  stored as hash and length, never as text; a program path that cannot be shown
  is stored as a hash.
- **Dialogs** (`dialog.rs`): on the terminal of `pledge serve`; fields one per
  line, each as signed (no quotes, no cleaning); one at a time; answers from
  standard input (a pipe works, which is how the tests answer); lines typed
  ahead are discarded only when standard input is a terminal; a login dialog
  closes after 60 s (`expired`). Admitting generally needs the program's name
  typed. No input at all is `refused/unavailable`.
- **`control.sock`** as `control-sock.md` for what step 2 needs: `status`,
  `keys.list/create/retire`, `programs.list/admit/block/forget`; presence
  check on `serve`'s terminal; peer must be the same user; `deny_unknown_fields`
  on commands and arguments; line reader with 96 KiB and 10 s from the first byte.
  Not built: `agents.*` (step 3), `subscribe`.
- **CLI:** `pledge serve | keys | programs | history` (`history` reads the file
  directly, verifies the chain, `--verify` exits 3 on a break; control
  characters are escaped on output). `programs admit` refuses without a terminal.
  `agents` still says not implemented. Exit codes 0, 2 usage, 3 failed, 4 refused.
- The warning at start is printed on standard error and tested.
- No `service.sock`.

### Verified

- `cargo test -p p-ledge --offline`: 117 unit tests and 6 integration tests
  pass, three runs in a row; `cargo clippy --all-targets -- -D warnings`,
  `cargo fmt --check`, `cargo doc` clean. Four mutations of the new code
  (signature handed over without a record, unknown key reaching the dialog,
  blocked program not refused, binding rule skipped) each failed tests;
  restored. Pedantic is not clean for the new files (about a dozen minor
  warnings: format-append, by-value arguments, casts); not fixed.
- **Real programs** (`tests/real_programs.rs`, against the built `pledge`):
  - `ssh-add -l` on an empty pledge (exit 1, "no identities"), then after
    `pledge keys create shared`: the fingerprint `ssh-add` prints is the one
    `pledge keys list` prints and `ssh-keygen -lf` computes; `ssh-add -L`
    equals the public line.
  - `ssh-keygen -Y sign -U` signs through pledge: the unknown program is asked
    about, admitted by typing its path, presence check, and the signature
    verifies with `ssh-keygen -Y check-novalidate`. Then the admitted program
    gets only the presence check (namespace `file`), and a declined one gets no
    signature. The history has `approved git`, `approved file`, `declined git`
    with the program's path.
  - `-n approval-v1@procession`, `call-v1@procession`, `anything@procession`
    refused with no dialog (`reserved-namespace`), `-n other` refused
    (`key-not-offered`).
  - A blocked program stays blocked without a dialog; a second `pledge serve`
    on the same directories exits 3 ("in use").
- **Did not run:** a login with real `ssh` against a local `sshd`
  (`ssh_logs_in_through_pledge_to_a_local_sshd_or_is_skipped`). Binding a TCP
  port is refused in this sandbox, so it prints
  `SKIPPED ... binding a local TCP port is not allowed here` and returns. It is
  written but has never run, so it may need fixing the first time it does.
  Session binding and the login rules are therefore tested only against my own
  signed fixtures (unit tests of `binding.rs` and `agent_conn.rs`), not a real
  `ssh` client.

### Not verified, limits, deviations

- Graceful shutdown: none. A killed `pledge serve` leaves its sockets; the next
  start replaces a stale one and refuses a live one. Trimming of the record is
  at start only (not daily).
- Program identity by process path: a pid that is reused, or a program that
  execs another, changes the answer. Said at start.
- Every login, a bound key's too, needs a verified host binding (SPEC
  section 3 says so; Atticus exempted its own silent peers). A client
  without `session-bind@openssh.com` or hostbound authentication (OpenSSH
  before 8.9) cannot use pledge for logins; there is no setting for it
  (`require_binding` exists in `Shared`, always true).
- A bound key names its host as `known_hosts` does; a host not in
  `known_hosts` (or only hashed) cannot match a bound key.
- The holder lists keys at start and after each create/retire; a key file
  placed by hand needs a restart.
- Admission "block" of a program is recorded `refused / blocked`; "decline once"
  and a "no" at the presence check are `declined` and count toward muting.
- macOS quirk, handled: `setsockopt(SO_RCVTIMEO)` fails with EINVAL on a socket
  whose peer has closed, so the line reader ignores that error (the read ends
  at once anyway).
- The sandbox allows Unix sockets under `/tmp/claude/` but not under `$TMPDIR`;
  `testing::TestDir` and the integration tests choose a directory where a bind
  works (never hard-coded outside tests).

### Questions for the designer (new)

1. Logins by a client without session binding (older than OpenSSH 8.9): refuse
   always (as built), or allow with the dialog saying "NOT verified" behind a
   setting, as Atticus does?
2. A bound key and a host that `known_hosts` knows only by hash or not at all:
   as built it cannot match. Should a bound key be able to name a host key
   fingerprint instead of a name?
3. Is "refused / blocked" (the person blocked it in the dialog) right for the
   record, or should it be `declined` with the block as an event?

## Review of the pact bundle (option B)

`proposals/review-pact-bundle.md`. Short: pledge can write exactly the bundle
(Ed25519 OpenSSH key block built by hand, certificate built by pledge and
signed by the key holder, `-O clear` plus `groups@procession`); it lacks the
services list (stage 1: the person's file or options; stage 2: the broker's
list narrowed by the person's own url configuration, TLS root from its own
broker setting). The leak risks are in delivery: I propose `agents.delivered`
(a delegation is pending and signs nothing until the command line reports
the bundle written; a closed connection withdraws it), no bundle to a terminal
by default, a redacting key type. Changes to `control-sock.md` are listed in
section 5 of the review; not yet applied to that file.

## Step 3: approvals with keys in files

Merged `agent/p-act` (`p_act::exchange`, `verify_call_agent`,
`verify_request`, `signature_agent`) and `integration`. Commit
`a837d5c`. Nothing of step 4 or later.

### What exists

- **`service.sock`** (`service_conn.rs`, `serve.rs`): the shared exchange
  with `p_act::exchange` under `ClearancePolicy::Refused`. 16 requests open
  per connection (`too-many-open` then close), one thread per submit, the
  end of a connection cancels what it had open, a request that does not parse
  is answered `refused/malformed` for its hash and the connection stays, a
  line not finished in 10 s ends the connection (`TimedRead`). Door: 0600 in
  0700, or with `service_group` in `config.json` 0660 in 0710 (group set by
  `chown`); the peer is recorded, not decided on.
- **The checks of SPEC section 4 in their order** (`approvals.rs`): the
  delegation (own, active, not withdrawn, not ended, and the call verified
  with `verify_call_agent` under the delegation key that issued it), the
  deadline by pledge's own clock, the identifier, the service's signature
  under the configured host's key, every field showable, the limits, the mode
  from the ceilings. Then sign, record, store, send. No record entry, no
  approval (tested with a failing record). The key holder is unchanged: it
  signs the bytes it is given.
- **Modes**: `Ceilings::mode` from p-act. An automatic ceiling above the
  highest a person can set (and above the ask ceiling) is cut down on
  every load (`delegations.rs`), and refused when issuing; a request at the
  top of any scale is asked about and signed with the confirmed key. Tested
  with the file tampered and pledge restarted.
- **Store of answers** (`answers.rs`, `answers.jsonl`): `used` identifiers and
  `answer`s until the call's deadline, fsync per line, compacted at start.
  Verdicts, approvals and declines are kept; `limit`, `muted`, `unavailable`,
  `deadline-past`, `call-used`, expiry and cancellation are not. The same bytes
  get the same answer (same approval bytes) with no dialog and no new record
  entry, also after a restart; a different request under a used identifier is
  `call-used`. The identifier is used when the approval is about to be signed
  and when the person declines. Two connections with the same open request
  share one dialog and both get the answer.
- **Limits and muting**: 5 open requests per agent by default
  (`max_waiting`), refused `limit`; 3 declines within 10 minutes mute the
  agent for 10 minutes (`muted`, even harmless requests), the person is told;
  one dialog at a time; a dialog waits its turn within the deadline and
  closes at it (`expired`), or when cancelled.
- **Delegations** (`agents.rs`, `openssh.rs`, `delegations.rs`): `pledge
  agents start` makes an Ed25519 key in memory, builds the OpenSSH key block and
  the certificate (person as only principal, no critical option, extension
  `groups@procession`, `-O clear`), has the key holder sign it with the
  delegation key, checks it with `verify_call_agent` on a probe call, and
  replies with both. The delegation's identifier is the key's fingerprint.
  `list`, `withdraw`. Validity 60 s to 24 h, default 8 h. The delegation is
  pending until `agents.delivered`; a closed connection or `agents.failed`
  withdraws it. The bundle (`bundle.rs`) is as reviewed: line 1, the key block,
  the certificate line; the CLI writes it once from one buffer, refuses a
  terminal unless `--to-terminal`, creates `--output` exclusively with mode
  0600, and checks the configuration (services, https/http rule) before it
  starts a delegation.
- **Record**: `request` entries with the five outcomes (`approved`,
  `declined`, `refused`, `expired`, `cancelled`), delegation, person, service,
  call, deadline, shown fields, rating, mode, key role and fingerprint,
  `request_hash`, peer; events `delegation-issued`, `delegation-withdrawn`
  (`by` `person` or `delivery-failed`), `agent-muted`. `pledge history` prints them.
- **Keys**: `pledge keys create confirmed|automatic|delegation` (never offered
  on the SSH agent socket, tested; one of each).
- **Stage 1 configuration**: `config.json` in the state directory: `person`,
  `hosts` (name and public key line of the host that certifies services),
  `services` and `tls_root` (for the bundle), `deadline_seconds`, `max_waiting`,
  `service_group`.

### Verified

- `cargo test -p p-ledge --offline`: 165 unit, 3 + 6 integration tests; four runs
  in a row clean; `clippy --all-targets -D warnings`, `fmt --check`, `doc`
  clean. Mutations of the new code (deadline tolerance extended, verdicts not
  kept, used identifier not checked, pending delegation signing, limit off,
  request signature unchecked, call signature unchecked, ceiling not clamped)
  each failed a test (one, the call signature, needed a new test first).
- **With a service faked in the tests** (a throwaway host key certifying a
  throwaway service key, as p-act's tests do; calls signed with the key and
  certificate from our own `agents start`, by the real `ssh-keygen`; approvals
  verified by `ssh-keygen -Y verify` through `verify_approval`): approved
  automatic and confirmed, declined, refused (ceiling, service-mismatch,
  not-showable, malformed, call-used, deadline past/too far, limit, muted,
  unavailable, unknown and withdrawn and ended delegation, a foreign
  delegation, a loose key, a call signature carried to other bytes), expired
  with the dialog open, cancelled, a connection that ends, the same bytes
  again (stored), a different request under a used identifier, a restart
  between submit and repeat, the 17th open request, no record no approval, the
  certificate against `ssh-keygen -L` (and a reference made with `-O
  extension:groups@procession=`), the key block against `ssh-keygen -y`.
- **Against the real binary** (`tests/real_approvals.rs`): `pledge keys create`,
  `agents start --output`, the bundle read back (line 1, key block, cert line,
  mode 0600), a call signed with it by `ssh-keygen`, requests on `service.sock`
  from a faked service, answers verified, withdraw, `history --verify`, a
  restart of `pledge serve` and the same approval again, `agents start`
  refused without services and the withdrawal after a bundle that could not be
  written.

### Not verified

- The real `pact` and the real `probe serve`: neither exists in this
  worktree. Whether `pact` reads this bundle (key block without a `.pub`
  file, certificate line without comment) is only shown by `ssh-keygen`
  signing with it.
- Keys of type ECDSA P-256 for the delegation or approval keys: the holder
  signs P-256 and `agents start` would take it, but no test makes one.
- `service_group` with a group other than the user's own, and a peer that is
  not this user.
- The login test with real `ssh` and `sshd` is still skipped here (no port).
- Load: every request costs two to three `ssh-keygen` runs.
- The certificate-validity tolerance of the clock decision: `ssh-keygen`
  decides on the agent's certificate; pledge backdates the ones it makes by
  60 s. The 60 s is otherwise only in "more than 10 minutes ahead".

### Where I had to choose (all of them)

1. `config.json` and its members (above). The person's name is the
   configuration's; a call whose certificate names another person is
   `unknown-delegation`.
2. The presence check in the development form is a second prompt after the
   request's dialog.
3. A shown field is at most 200 characters, `action`, `parameters` and
   `claim` alike; a `parameter` of 201 to 512 (which the formats allow) is
   `not-showable`. The 2000 of a command is not applied (U6 is stage 4).
4. A control character or bidirectional mark never reaches that check:
   `p_act` refuses it at parsing, so it is `malformed`.
5. How long verdicts are kept: to the call's deadline, but at most 11
   minutes from now (a deadline far ahead would keep an entry for years); for
   `malformed` there is no deadline, so 11 minutes.
6. `deadline-past` and `call-used` are not in the document's lists of kept or
   not kept answers; I do not keep them. `expired` and `cancelled` are not kept.
7. `unknown-delegation` covers: a certificate that does not keep to 3.1, a
   fingerprint pledge did not issue, a pending delegation, a person that is
   not this pledge's, an issuing key pledge no longer has, a signature that
   does not verify, ceilings in words that are not the scale.
8. The identifier is marked used before the approval is signed; if pledge
   dies before it records and stores, the same bytes are decided again (a
   signature nobody got), a different request is `call-used`.
9. A repeated answer from the store is not recorded again (as `record.md`
   section 8 decided).
10. A `cancel` on one connection while another has submitted the same bytes
    removes only the first; the dialog closes when the last has gone.
11. A "no" at the presence check counts as a decline for muting and uses the
    identifier.
12. Waiting requests count while their dialog is queued or open, automatic
    ones only for the instant they take.
13. The record's `request` entry carries `peer` (uid, pid) of the connection.
14. The shared exchange's 10 s line timeout is applied by `TimedRead`
    (the clock starts when a read leaves an unfinished line).
15. The bundle's line-1 members: `v`, `services` (`host`, `name`, `url`),
    `deadline_seconds`, `tls_root` (named as `pact.md` section 2 names them;
    its option B text was not final in my copy); `min_wait_seconds` is never
    written.
16. An agent's label (the certificate's key id) is `pledge agent` unless given
    (`--label`), shown by nobody yet.
17. Verification uses `p_act`'s `ssh-keygen` runs in the reader process.
18. A delegation can be activated only once, from pending.

### Questions for the designer

1. Should `deadline-past` and `call-used` be answered again from the store?
   (They are verdicts on this request by the clock and by another request.)
2. Is a call with another person's certificate `unknown-delegation`, or does
   it deserve its own reason?
3. Fields of 201 to 512 characters that the formats allow in `params` are
   refused here as `not-showable`; should the formats' limit follow the dialog's
   200, or the dialog's follow the formats?
4. Is a delegation that was started but whose bundle was not delivered
   rightly `withdrawn` in the record (`by` `delivery-failed`), or should it
   have its own event?

## Step 3, second pass: the designer's decisions A to D

Merged `integration` (SPEC sections 2, 3, 4) and `agent/p-act` 64077e0.
This replaces the parts of the step 3 report that say pledge writes a
certificate, a key block or a bundle.

**A. No writers in pledge.** `ssh-keygen -s <delegation .pub> -U` works against
my SSH agent code on the first try, for an Ed25519 and for a P-256 delegation
key, with `-O clear` and `-O extension:groups@procession=...`; nothing failed,
so nothing of my own was written. The one seam is `src/issue.rs`:
`issue(shared, work_dir, &Issuing{person, groups, label, valid_seconds, now})
-> Issued{key: KeyBlock, agent_public, certificate, agent}`; nothing else knows
how. Inside: `ssh-keygen -t ed25519 -N ''` into a private directory (0700), key
read and removed at once; a private SSH agent socket in that directory,
offering only the delegation key; `ssh-keygen -s ... -U` with `SSH_AUTH_SOCK`
set to it; the socket and directory are gone when it exits. The reader reads
the certificate out of the signing request (with p-act's `agent_certificate`,
the signature field padded empty) and lets the key holder sign only if it is
the certificate this issuing asked for: this person, exactly these groups,
this label, validity within a few seconds of what was chosen (and at most 24 h
plus the backdating), no critical option, no other extension, Ed25519 certified
key (all p-act's rules, plus the comparison). The result is read again with
`agent_certificate` and compared before it is used. The key holder still parses
nothing. `openssh.rs`, my bundle writer and the probe call are deleted; the key
is p-act's `KeyBlock` (prints nothing, zeroed on drop); the bundle is
`Bundle::write`, which reads it back with `pact`'s own parser. `p_act::limits`
replaces my copies of 600/60/8 h/24 h.
Tests: `ssh-keygen` issues for both delegation key types; six attempts at
other certificates (another person, other groups, no groups, a week, another
label, no `-O clear`) each get no signature from the private agent and
`ssh-keygen` fails; nothing is left behind in the work directory; the
certificate against `ssh-keygen -L` and a reference made with `-O
extension:`; the key block against `ssh-keygen -y`; calls signed by
`ssh-keygen -Y sign` with that key and certificate verify through
`verify_call_agent`; an agent under a P-256 delegation key is approved.

**B. Delivery.** A delegation exists for pledge only from `agents.delivered`:
until then it is held on the control connection that started it, is not in
`delegations.json`, signs for no call (`unknown-delegation`), and a connection
that ends first (or `agents.failed`) leaves one record entry,
`delegation-withdrawn` by `delivery-failed`. `State::Pending` is gone. A bundle
is never written to a terminal and there is no option (`--to-terminal` is
removed). `agents.start` now composes the bundle in `pledge serve` and replies
with its bytes (base64); the command line writes them once (`--output` created
exclusively, mode 0600, or a pipe). `control-sock.md` is updated as the review
said.

**C. Services in the bundle**: `--service host/name=url` (repeatable),
`--tls-root FILE`, `--deadline S`, overriding `config.json`'s `services`,
`tls_root`, `deadline_seconds`; never the broker's word.

**D. The SSH agent half.** (1) A login without a verified `session-bind`
is always refused (`require_binding` is gone); the record says
`host-not-verified` and the terminal tells the person why. (2) A bound key is
bound to a user and a host key's fingerprint (`policy::login_use`, `keys create
bound --program P --user U --host-key SHA256:...`); `known_hosts` names are
shown only. (3) "Block" is recorded as `declined` for that signing request, the
block as the event `program-blocked`, later requests are refused `blocked`; it
does not count toward muting.

`ApprovalTrust::PersonKeys` now takes the person: my tests pass `jan`.

### Verified (all of step 2 and 3)

`cargo test -p p-ledge --offline`: 163 unit + 3 + 6 integration tests, three
runs in a row clean; `clippy --all-targets -D warnings`, `fmt --check` and `doc`
clean. Earlier mutation checks stand; the new code's behaviours each have a
failing-then-passing test (six refused certificates, the pending/delivered
cases, bound by fingerprint, block as decline, unbound refused).

### The login test against a local sshd: written, never run

`tests/real_programs.rs`, test `ssh_logs_in_through_pledge_to_a_local_sshd_or_is_skipped`.
Here binding a TCP port is refused, so it prints
`SKIPPED ssh login test: binding a local TCP port is not allowed here` and
returns, which cargo counts as a pass. To run it by hand on the owner's
machine (a Mac or Linux box where `127.0.0.1` can be bound, with
`/usr/sbin/sshd` and OpenSSH 8.9 or later):

```
cargo test -p p-ledge --test real_programs ssh_logs_in -- --nocapture
```

It counts only if no `SKIPPED` line is printed. It makes a host key and a
`known_hosts`, starts `pledge serve` with that `known_hosts`, makes a shared
key, starts an unprivileged `sshd -D -f <config>` (`UsePAM no`,
`StrictModes no`, `AuthorizedKeysFile` = pledge's key) on a free port, runs
`ssh -p PORT user@127.0.0.1 true` with `IdentityAgent` set to pledge's
socket, admits `ssh` in the dialog (answers `g`, its path, `y` on pledge's
standard input) and checks that the login succeeded and the record has an
approved login with `host_verified: true` and the host's name. It has never
executed: if it fails on first run, look at `sshd`'s own refusal first (a
non-root `sshd` can be picky), then at the test.

### Not verified (changed from the step 3 report)

- The real `pact`: its parser reads what `Bundle::write` makes (that is how
  `Bundle::write` checks), and `ssh-keygen` signs with the key and certificate
  in it; `pact serve` itself was not run.
- `service_group` with a group other than the user's own.
- Everything that needs a Secure Enclave, a broker or a real `probe`.

## Step 3, third pass: the designer's reading of the 18 choices

Merged `integration`. Changes:
1. `deadline-past`, `call-used`, `expired`, `cancelled`: not stored (as built).
2. `unknown-delegation` split: a call that is not a valid call (a certificate
   breaking formats 3.1, a signature that does not verify, none) is `malformed`; a
   well-formed call not under a delegation pledge answers for (unknown fingerprint,
   another person's certificate, issuing key gone) is `unknown-delegation`;
   ceilings in words that are not the scales give `unavailable`, not kept, and the
   event `delegation-unusable` in the record. (A pending delegation no longer
   exists: it is not stored before delivery.)
3. A dialog shows a field whole: `action` and `claim` as p-act limits them, each
   parameter up to 512 bytes; all parameters together over 2000 characters, or any
   control or bidirectional mark, is `not-showable`. A 300-character parameter is
   shown whole (tested); five of 450 are refused.
4. A delegation started and not delivered: the event `delegation-not-delivered`,
   never `delegation-withdrawn`.
The 11-minute cap on kept verdicts is written next to `expiry()` as the 10 minutes
of `MAX_DEADLINE_AHEAD_SECONDS` plus the 1 minute of `CLOCK_TOLERANCE_SECONDS`.
Tests: 164 unit + 9 integration pass twice; clippy and fmt clean.

## The intermittent `Locked` in the unit tests

Not the helper alone and not a leaked `Arc`: `Rig::restart` replaces the old
record before reopening, so no owner of the old `Shared` can keep it. The cause
is `flock`: the lock belongs to the open file, and a child made by `fork` holds
it until it execs. Tests run in parallel and every `ssh-keygen` one of them
starts forks the whole process, so another test's record file (and its lock) is
briefly held by that child. In a real `pledge serve` the same can happen to a
quick restart if an `ssh-keygen` of the old one (issuing) is still alive.
Fix in pledge, not the helper: `Record::open` waits up to `LOCK_WAIT` (2 s) for
the lock before it says another `pledge serve` holds it (`open_waiting` for a
different wait); a real second instance is still refused, after the wait.
Result: 0 failures in 40 runs of the unit tests (before: 4 of 32 in the lead's
runs). I did not reproduce the failure before the fix myself.

## Stage-1 run: decisions 1 to 4

1. `pledge history` prints a legend on standard error (and `--help` says the
   same): `approved` means this machine signed, not that the action was done; what
   ran is in the service's own log, joined by the call's identifier. `record.md`
   section 9 likewise.
2. A submitter gone at or after the deadline, or within 2 s before it
   (`approvals::CANCEL_AS_EXPIRED_SECONDS`, local until `p_act::limits` holds it), is
   recorded `expired`; earlier `cancelled`. Tested at 3 s before, 1 s before and after.
3. `received` entry before a request that waits is queued or shown (no record, no
   dialog, tested); the answer is a second entry with the same hash; one answered at
   once keeps one entry. At start (`Shared::settle_lost`, before `started`) every
   `received` without an answer gets `lost` (when received, last entry before the
   start). Test with the real binary: killed with a dialog open, restarted,
   `history --verify` exits 0 and shows `received` then `lost`.
4. `Call::showable()` from p-act replaces my 2000-character sum; the person's name
   stays checked by pledge.
Unit tests 20 runs in a loop: 0 failures.

## Hello and JSON settings

1. The connection to the broker (step 6) is not built; nothing to do now. When it
   is, `hello` (`{"schema_version":1,"type":"hello"}`, within 10 s) is the first
   message, then `challenge`.
2. `config.json` had: one object (now explicit: serde would also read an array),
   unknown members refused. Added: refused if anyone but its owner or root can write
   it (no group or other write bit; owner this user or root). Tests for modes and
   for arrays, strings, two objects, comments.
3. The sshd test prints `SKIPPED ...` (stderr, visible only with `--nocapture`) and
   passes when it cannot bind a TCP port on 127.0.0.1 or finds no sshd. With
   `PLEDGE_REQUIRE_SSHD=1` the same conditions fail the test, so a pass then means it ran.

## The sshd login test has run (as reported by the owner, not run by me)

Reported by the owner, relayed by the designer: on 2026-11-18, on his Mac (macOS,
outside the sandbox), `PLEDGE_REQUIRE_SSHD=1 cargo test -p p-ledge --test
real_programs ssh_logs_in -- --nocapture` gave `test
ssh_logs_in_through_pledge_to_a_local_sshd_or_is_skipped ... ok`, 1 passed, 0
failed, 1.72 s, no SKIPPED line. So a login with real `ssh` against a local `sshd`
through pledge's SSH agent socket, with session binding and a verified host, has
run: on macOS. Not on Linux. This supersedes "written, never run" and the
"did not run" and "still skipped" lines above; in this sandbox it still cannot run.

## The flaky `real_programs` test

Cause: the test harness, not the program. `Server::start` called the server ready
when `agent.sock` connected; `pledge serve` binds `agent.sock`, `control.sock` and
`service.sock` one after the other, so a first `pledge keys create` run in that
gap found no control socket ("pledge serve is not running"). Reproduced under load
(10 busy loops, the test binary in a loop): 5 of 40 runs failed, every one at the
first `keys create`, in two different tests, never at the second `serve` of the
blocked-program test. In the program, a bound socket queues connections until its
accept loop runs, and "serving" is printed after all three are bound: no window in
which a running `pledge serve` does not answer. Fix: ready now means all three sockets
connect. Same load, 40 runs of each of the two real-binary test files: 0 failures.
Added the missing unit test for `Message::Hello` on `service.sock`.

## `config.json` read by `p_act::settings`

My own copy of the checks is gone; `Config::load` calls `p_act::settings::read`. A
missing file is still the empty configuration. Changes in behaviour:
- Refused now, read before: a member twice at the top (the last used to win); a file
  over 1 MiB; something that is not a regular file now says so (a directory was an
  I/O error before, a FIFO could block); the check is on the open file, so no gap
  between check and read.
- Different, same outcome: the owner is judged by the effective user (was the real
  user), the mode rule (no group or other write bit) is the same; array, string, two
  objects, trailing text, comments, byte order mark were already refused by serde, now
  by the helper with the same result; error texts no longer hold values from the file
  (serde's did, for some errors): tested.
- Accepted now that was refused before: nothing.
Unknown members are still refused by `deny_unknown_fields` on `Config` and its structs.
Nothing was missing in the helper. Unit and integration tests pass, clippy clean.

## `pledge serve` on Linux: what the start path does there (facts from the code, no fix yet)

Start path (`serve.rs:72-105`, `cli.rs:162-173`), in order: print the warning (stderr);
`ensure_private_dir(state)`; load `config.json`; `ensure_socket_dir(sockets)`; `Record::open`
(flock); spawn `pledge key-holder` as a child and `list` its keys (`Shared::new`);
`settle_lost`, `started`; only then bind `agent.sock`, `control.sock`, `service.sock`, print
"serving". Every failure before that is an `Error` printed by `cli.rs:117-119` as
`pledge serve: <message>` on **stderr**, exit code 3; stdout is silent. A harness that
captures and drops stderr sees only "agent.sock does not answer".

- `cfg(target_os)`: only `peer.rs:27` and `:63` (Linux: `SO_PEERCRED` and
  `/proc/<pid>/exe`; else `getpeereid`, `LOCAL_PEERPID`, `proc_pidpath`) and `paths.rs:36`
  (default state dir). The Linux branches were never compiled or run by me: only
  `aarch64-apple-darwin` is installed here, `cargo check --target x86_64-unknown-linux-gnu`
  is not possible without installing a target (network). They are not on the start path.
  They run per connection, after "serving": `serve.rs:141,149`: a failing `peer()` is
  `.ok()` and the connection is **silently dropped** (the client connects, the server
  closes, no message). That would look like "does not answer" to a client that speaks the
  protocol; a bare `connect()` still succeeds (backlog).
- Program identity (`peer.rs:63`): `read_link(/proc/PID/exe)`; fails for a process of another
  user or under a restrictive `/proc` (hidepid) and then gives `None`: nothing offered,
  `program-unknown` in the record, no message on stderr.
- Socket path length: `UnixListener::bind` (`serve.rs:60`) fails with InvalidInput above
  108 bytes (104 on macOS): `pledge serve: binding <path>: ...` on stderr, exit 3, after the
  record, the holder and `started` were already done. The issuing socket
  (`issue.rs`, `<sockets>/issue-<16 hex>/issue.sock`) adds 35 bytes to the directory and
  fails at `agents start`, as `unavailable` to the client and a line on stderr.
- Directory checks (`paths.rs:91-101`, `check_private` `:144`): parents are created with
  `create_dir_all` (umask), the last component with 0700; an existing directory must be
  owned by the running user, not a symlink, and have no group or other bit (0700), else
  `Unsafe: ... is open to other users` (stderr, exit 3). A harness that made the state or
  socket directory with `mkdir`/`create_dir` (0755) gets exactly this on any OS. Parents
  are not examined: a sticky `/tmp` or `/var/tmp` does not matter for the final directory
  (only its owner can remove or rename it) and pledge never removes anything outside it;
  a world-writable parent without the sticky bit would allow swapping the directory
  between check and use (not checked).
- Locks (`record.rs:83-95`): `flock(LOCK_EX|LOCK_NB)` on the record, retried 2 s. Any error
  other than success is treated as "held": on a file system without `flock` (some network
  or overlay setups: `ENOLCK`, `EOPNOTSUPP`) the message is the wrong one,
  `... is in use by another pledge serve`, after 2 s. A second `serve` is also detected at
  `bind_socket` (`serve.rs:49-58`) by connecting to the socket.
- Holder child (`holder.rs:290`): started from `std::env::current_exe()` (`cli.rs:170`; on
  Linux `/proc/self/exe`, `" (deleted)"` if the binary was replaced after start). Its stdin
  and stdout are pipes, **its stderr is inherited**; if it dies (keys directory refused,
  exec refused) the parent only sees `key holder: the holder has gone` from `Shared::new`.
- HOME, tty, login session: HOME only for the default state dir and the default
  `known_hosts` list (`paths.rs:35`, `serve.rs:default_known_hosts`; unset HOME with
  `--state-dir` given is fine, with defaults it is `no HOME: give --state-dir`). Standard
  input is read by a thread for dialogs and only decides whether dialogs are possible
  (`dialog.rs`: EOF means `unavailable` per dialog, not a failed start). No login session,
  no tty requirement.
- Tests that would have shown each, had they run on Linux: `peer.rs` unit test
  (SO_PEERCRED and `/proc/exe`), `paths.rs` and `serve.rs` tests (directory modes, socket
  binding), `real_programs`/`real_approvals` (whole start). None covers: a socket path over
  108 bytes (`TestDir` picks short paths), a directory made 0755 by a harness, a file system
  without `flock`, a hidepid `/proc`, a noexec temp directory.
Awaiting the owner's own stderr before anything is changed.

## Linux, as the owner ran it (2026-11-18), and three small fixes

**Owner's run, relayed by the designer (not run by me):** on Debian 13 (unprivileged LXC)
`pledge serve` run by hand as `probe-svc` came up and served; `cargo test -p p-ledge` as
root: 173 unit, 4 `real_approvals`, 6 `real_programs` passed, 0 failed. The sshd login test
was not in strict mode (`PLEDGE_REQUIRE_SSHD=1` not set), so on Linux it may have skipped:
the sshd login is verified on macOS only. The earlier start failure was p-robe's harness
writing `config.json` under umask 002 (mode 0664), which pledge rightly refuses.

1. `flock` failures: only `EWOULDBLOCK`/`EAGAIN` means another holder and is waited for
   (2 s); `EINTR` retries at once; anything else (`ENOLCK`, `EOPNOTSUPP`, ...) fails at once
   as an I/O error that says the file system does not support the lock and to put the state
   directory on a local one (`record.rs`, `classify`, tested for the mapping; not exercised on a
   real file system without `flock`).
2. A failing peer lookup after "serving" (`serve.rs`, `check_peer`): one line on stderr
   (`pledge: <socket>: could not read the peer's credentials (...): the connection was dropped`,
   or `a connection from user N (not this user) was dropped`); on `service.sock` the request is
   handled without the credentials and the line says so. Not in the record: a record entry is
   for a request or a decision, and whatever can connect (this user only, the directory is 0700)
   could otherwise fill it. The peer is told nothing. Tested with a non-socket fd.
3. The harness leaned on the umask in two places: `config.json` written with `fs::write` in
   the approvals unit-test lab (`approvals_tests.rs`) and in `real_approvals.rs` (0664 under umask
   002, refused). Fixed by writing settings files 0600 explicitly (`testing::write_settings`).
   Tests: a unit test and an integration test each run the stage-1 tests in a child process under
   `umask 002` (`sh -c 'umask 002; exec ...'`), with a premise test that a plain `fs::write` is
   0664 there and is refused (the unit one failed before the fix). pledge's own files (record,
   answers, delegations, programs, keys, sockets) already set their modes explicitly. Unit
   177, integration 5 + 6 pass; clippy clean.

## The suite under umask 002

Plainly: the owner's run of `cargo test -p p-ledge` in the container as root did not
exercise the umask: root's umask there is 022, so a 0644 `config.json` was accepted. The
designer's whole-workspace run under `umask 002` showed my harness failing (35 unit tests,
all of `real_approvals`) because it wrote `config.json` with the default mode. That is
fixed in the previous commit (explicit 0600, plus tests that re-run under umask 002 in
child processes); I did not run the whole suite under umask 002 myself then, I do now:
`sh -c 'umask 002; cargo test -p p-ledge --no-fail-fast'`: 177 unit, 5 `real_approvals`,
7 `real_programs`, 0 failed (and the same under 022).
`Server::start` no longer swallows pledge's words: when a socket does not appear it reports
whether `pledge serve` ended (and its exit status) or is still running, and everything it
wrote on stdout and stderr. Tested by a start that fails on a group-writable `config.json`.

## One rule for all three sockets: a peer that cannot be read is dropped

`service.sock` now drops a connection whose peer credentials cannot be read (`serve.rs`,
`service_peer`), like the other two: no request is handled, nothing is sent (not even an
`error` line; the connection just ends, so the service sees end of stream or a reset and
must give its agent `unavailable` and nothing more specific). `service.sock` still takes any
user that can read the readable credentials, since the door is the file mode and a service
runs under its own account; the other two also drop another user. The stderr line is
throttled (`Throttle`): at most one per 10 s per socket, the next one carries the count held
back ("N more like it in the last 10s were not printed"); never in the record. SPEC section 7
says it. Tests: the throttle with a clock, `service_peer` on a non-socket (dropped) and a
socket pair (taken).

What decides the lookup on Linux (`peer.rs:27-41`): `getsockopt(fd, SOL_SOCKET, SO_PEERCRED)`
on the accepted stream socket, with a `ucred` buffer of the right size. The kernel records the
peer's pid, uid and gid when the connection is made; there is no permission check, it works
across accounts and for the same account alike, and it fails only if the fd is not a socket or
the buffer is wrong. In a user namespace (unprivileged LXC) the uid is translated into the
reader's namespace (an unmapped one shows as the overflow id, still a success) and a pid from
another pid namespace reads as 0, still a success; `service.sock` only records them. In the
owner's Stage A, `probe-svc` to `probe-svc` in one container, it succeeds. Evidence that the same
call works on that Debian: `agent.sock` and `control.sock` already drop a peer whose lookup fails or
is another user, and the owner's `real_programs` run there (`ssh-add -l`, `ssh-keygen -Y sign`
through pledge) passed, so the lookup succeeded on those sockets; a3 passing before did not
show it on `service.sock` itself, this reading of the code and that evidence is why this
change should not turn it red. Whole workspace (`cargo test --workspace --offline --features
p-robe/test-verbs,p-act/pact-tls --no-fail-fast`): 0 failed.

## Who connected to `service.sock`, shown in the record

Before: the final `request` entry already had `peer` (`uid`, `pid`); `received` did not, the
program was never read, and `pledge history` text did not print it. Now, in both the
`received` entry and the answer entry, and so in `pledge history --format json`:

    "peer": {"uid": <uid of the connecting account>, "pid": <pid or null/0>, "program": "<path>"}

`program` is read from the kernel (Linux `/proc/<pid>/exe`, macOS `proc_pidpath`) and left out
when it cannot be read (another user's process under a restrictive `/proc`, another pid
namespace gives pid 0) or cannot be shown as it is. All of it is read by `SO_PEERCRED` (Linux) or
`getpeereid`/`LOCAL_PEERPID` (macOS) on the accepted socket, so an entry with `peer.uid` shows
that the lookup succeeded for that connection. `pledge history` (text) prints `peer-uid=N` on
`received` and `request` lines. Tests: unit (the three entries, the history line) and
`real_approvals` against the real binary (uid equals the test's own, pid > 0, program is the test
binary).

## Step 6: pledge's connection to the broker (stage 2)

**Built** (`config.rs` `broker`, `broker_state.rs`, `certs.rs`, `broker_link.rs`, wiring in
`approvals.rs`, `agents.rs`, `control.rs`, `serve.rs`, `cli.rs`), as in
`proposals/broker-connection.md` with the designer's decisions: blocking rustls (TLS 1.3, ring) on
a link thread ticking every 50 ms; sign-in with the `connection` key (a new key purpose,
`keys create connection`) over the exporter binding; standing verified as `broker` with the site CA,
`accepted_by(person, nonce, last n)`; restrictions persisted in `broker-state.json`; certificates
of the approval keys verified by pledge against the CA (ssh-keygen) and re-verified on load; an
approval carries the certificate; registration before the bundle and withdrawal told to the broker
and followed until stored; backoff 1 s to 60 s with jitter; `carried` ignored. New codes
`broker-unavailable` and `broker-refused`. Stage 1 behaves as before when `broker` is absent.

**Tests.** `broker_tests.rs` (14): the session driven line by line with the broker played by the
tests (real ssh-keygen signatures, a throwaway CA, real approvals checked against the CA's one
line). `broker_tls_tests.rs` (7): p-age's real `Broker`, `serve_tls` and `serve_connection` as a
dev-dependency, real TLS 1.3 both sides over Unix sockets: sign-in and standing, registration, a
service's request answered through the broker with the approval verified against the site CA and
the broker's clearance read, repeat from the store, a delegation the site does not certify refused
(`broker-refused`), a person with another key never getting in and pledge trying again, a cut
connection made again, a block and its lifting, a withdrawal stored at the broker. These show the
two copies agree. **Never run over TCP:** `TcpStream::connect_timeout`, name resolution of
`address`, a real network's timeouts and the `TCP_NODELAY` path; the code after the connect is the
same generic `Wire` code the tests run. The service side of the test is p-age's in-memory
`serve_connection`, not a service process.

**What p-act lacks (reported, not written).** `ToPledge` has no `carried` variant (the line is read
as raw JSON and ignored); no verifier for an approval's certificate (pledge's `certs.rs` does it with
ssh-keygen); the TLS exporter label and version constants and a client configuration live in p-age
(tokio), so pledge has about 15 lines of its own rustls client config; `ConnectionDocument::sign`
needs a key file, so pledge signs through its key holder and builds the SSHSIG itself
(`sign_connection_document`; `sshsig.rs` stays until the signer seam is merged).
`cargo clippy -p p-act --features pact` stops on a `collapsible_if` in `pact/mcp.rs:172`
(p-ledge itself is clean with `--no-deps`).

## Integration follow-ups: peer, seam, blocked keys

- **`p_act::peer`** replaces `peer.rs`/`Throttle` of pledge (what stays is `peer::Seen`, the record's shape).
  Behaviour unchanged: all three sockets drop an unreadable peer; `agent.sock` and `control.sock` also another
  user (`Policy::OwnUser`); `service.sock` takes any readable user (`AnyReadable`); log lines are word for word
  (label `pledge`). One difference of no consequence: the program path is now read for every admitted peer
  (also on `control.sock`), where it was read only on `agent.sock`. `p-robe` stage 1 passed unchanged.
- **The signer seam** (`p_act::sshsig`): pledge's key holder is a `KeyHolder` (`seam.rs`) behind `HolderSigner`;
  approvals, the connection document and the certificate probe go through it; `sshsig.rs` is deleted. The holder
  still answers with an SSH signature blob; `seam.rs` reads it into a `RawSignature` and `p-act` writes the file.
  **Which writer each recorded run used:** every run recorded up to this commit (the owner's Stage A, the Linux
  Debian run, the macOS sshd run) used pledge's own `sshsig.rs`; runs from this commit on use `p-act`'s. For an
  Ed25519 key the bytes are the same: pinned by `seam::tests::for_an_ed25519_key_the_approval_is_byte_for_byte_…`
  against a copy of the old writer. ECDSA signatures are random, so only verification (`ssh-keygen -Y verify`)
  can be pinned for them, and is by the existing tests.
- **Blocked keys** (designer): a blocked approval key is not signed with; the agent hears `blocked`, the record's
  `request` entry carries `why` with pledge's own exact reason (which key, blocked by the broker) and
  `pledge history` prints it. A blocked delegation key issues nothing (`agents.start` is `refused`, event
  `issuing-refused`, a line on stderr) and nothing under its delegations is signed. A sign-in the broker
  refuses with `error blocked` is its own ending (`End::Blocked`): event `broker-signin-refused` and a line on
  stderr once, then a retry every 10 minutes, not the 1 s to 60 s backoff.
- `control-sock.md` section 8: the note on `stage2-mac.md` 8.5 (no protocol change).

## Stage A on Linux with p-act's writer (the owner's run, relayed 2026-11-18)

Debian 13, unprivileged LXC, commit 2a38839, scripts unedited: **passed**. **Writer: p-act** (`p_act::sshsig`) and the
shared peer lookup (`p_act::peer`): the first recorded run with both; every earlier run used pledge's own. Shown:
`pledge serve` with keys in files came up and served the cross run; approvals signed through the seam were verified by
the service with `ssh-keygen -Y verify` (approved: two automatic, one confirmed twice over two calls; one declined);
the peer of `service.sock` was read on Linux (SO_PEERCRED, `/proc/<pid>/exe`) for every entry: eight `peer:` lines,
uid 999 (the test account `probe-svc`), the test binary as program. Not shown: a person at the dialog (stdin was a
pipe), a service under an account apart from the person, the broker connection over TCP.

`received` is written only for a request that waits for a person (mode `ask`), before it is queued or shown. An
automatic request is answered at once and has one entry, `request`; so the first two calls (automatic) have no
`received`, the later ones (confirmed) have it first.

## Audit: strings from elsewhere that pledge prints, shows or writes (from the code, nothing changed)

The rule pledge applies is `agent/text.rs`: `is_showable` (at most 200 characters, no control U+0000-001F, U+007F-009F, no bidi
U+061C, U+200E/F, U+202A-E, U+2066-9; refused, never cleaned), `is_clean` (the same without the length), `escape_unshowable` (written as
`\u{XXXX}`, for a reader that prints what it did not write). Calls, requests and approvals come through p-act's formats first
(`Call::showable()`).

| # | Site | Where the string comes from | Passed the rule before this point? | If not, what it could do |
|---|---|---|---|---|
| 1 | Approval dialog: action, params, claim | the agent's call | yes: `Call::showable` (refused as `not-showable` before any dialog; `approvals.rs` 424) | - |
| 2 | Approval dialog: person | the call's certificate | yes: `is_clean` (approvals 427) | - |
| 3 | Approval dialog: service and host names | the call | yes: formats' name rules at parse | - |
| 4 | Login dialog: user | the SSH agent data | yes: `is_showable` in `sign_content.rs` (not parsed otherwise: `unrecognised`) | - |
| 5 | Login dialog: host names | `known_hosts` (a file of the person) | yes: `is_showable` per name (`known_hosts.rs` 114), others dropped; plus the length bounds of the login | - |
| 6 | Login dialog and `tell` notices: the program | the connecting process's path (SSH agent socket) | yes: `showable_program`, else refused `program-not-showable` | - |
| 7 | Record, signing request: `program` | as 6 | yes; else `program_hash` instead | - |
| 8 | Record, request: `peer.program` (`service.sock`) | the kernel (`/proc/<pid>/exe`, `proc_pidpath`) | **`is_clean` only** (approvals 539: an unclean path is left out); **no length bound** (up to the 4096-byte buffer) | not shown by pledge itself; in the file it is JSON-escaped (below) |
| 9 | Record, `received`/`request`: names, claim, params, delegation | calls (as 1-3) | yes | - |
| 10 | Record file as a whole | pledge writes JSON; serde escapes U+0000-001F, `"`, `\` | partly: **not U+007F-009F, not bidi marks, not U+2028/9** (serde leaves them) | the file is not a terminal; the readers below matter |
| 11 | `pledge history` text | the record read back | **yes, at print**: every field through `escape_unshowable`, whoever wrote it (older/other pledge: not trusted) | - |
| 12 | `pledge history --format json` | the record read back, `println!("{entry}")` | **no**: serde's Display escapes only U+0000-001F | a record line from another writer with a C1 control (U+009B, a CSI in some terminals) or a bidi mark is printed raw to a terminal. Entries pledge wrote are clean (1-9), but the record is hash-chained, not signed: its own tamper-evidence does not make a line trustworthy |
| 13 | `pledge keys list` text / JSON | key meta from `keys` files and the holder | text: `escape_unshowable`; **JSON: raw** `println!("{data}")` | key comments are pledge's own words (`pledge bound user@host-fingerprint`, user checked at 354); a key file edited by hand could carry anything into JSON |
| 14 | `pledge programs list` text / JSON | `programs.json` (pledge's file) | text: escaped; **JSON raw**; **`load_programs` does not re-check names** read back | as 12/13 |
| 15 | `pledge agents list` text / JSON | pledge's delegation state | text: escaped (cli 450); JSON raw | labels and groups were checked at `agents start` (`is_showable`, `is_name`) |
| 16 | `ssh-add -l` comment | key meta comment | pledge's own words (control 379/397/425) | a hand-edited key file's comment goes out raw on the SSH agent socket |
| 17 | `control.sock` replies | pledge's state and closed `error` codes; nothing echoes a client's input | n/a: names in `args` are checked at entry (`is_showable`, 354/388/468) | - |
| 18 | stderr: peer lookup refusals | `p_act::peer`: a uid and an `io::Error` kind; **no program path** | n/a | - |
| 19 | stderr: `agents.rs` 136, 151 (`{e}`) | `IssueError::Tool(...)` is **ssh-keygen's own stderr**, trimmed | no | holds our scratch paths and the label (checked); a trusted system program, but unchecked |
| 20 | stderr: serde errors in `Error::Corrupt`, config/IO errors with paths | the person's own files (`config.json`, `programs.json`, key files) and their paths | no | an unknown field name or a path with an ESC in it is printed raw; the writer is the person or root |
| 21 | stderr: CLI usage errors (`unknown verb '{other}'`, `unexpected '{extra}'`, `'{text}' is not a duration`) | the person's own command line | no | the person's own typing echoed; no third party |
| 22 | stderr: `cancel for a request it does not hold: {key}`, `an answer from a service for {hash}: ignored` | a typed hash (`DocumentHash`) from the wire | yes: parsed type (hex) | - |
| 23 | Broker words: standing `groups`, `certificates`, certificate `key_id` | the broker, signed; certificates CA-verified | groups are checked by p-act's `Standing` rules; **never shown by pledge** (not built); `key_id` is never read or shown | `broker-state.json` stores the lines; not printed |
| 24 | `agents start` question (presence check) | the person's own groups/ceilings | `is_name`, ratings | - |

**Count: 24 sites; not covered by the rule before they are printed: 12, 13 (JSON), 14 (JSON and the read-back of `programs.json`), 15 (JSON), 16, 19, 20, 21;
8 is covered but without a length bound.** None of them is a string from a service, an agent or a host: those are all
refused at entry (1-7). The open ones are strings read back from pledge's own files, in JSON output, and the text of
errors that quote files and ssh-keygen.

**Where `p_ermit::text::escape` should replace refusing:** (a) the JSON forms (12-15): print `escape`d strings, not raw ones, for any
value read back from a file (they are data to be shown, not asked about); (b) site 8: write the program path escaped (and bounded to
200 characters) instead of leaving it out, so the record still says which program; (c) site 19/20: pass ssh-keygen's stderr and file
paths in messages through it; (d) replace `escape_unshowable` in the text forms by it, for the reversible form. Where pledge keeps refusing:
everything a person is asked about (1-7), because an escaped action is still not what was signed.

## Repeated JSON keys, place by place (`p_ermit::json`), and `directory-stale`

| Place | What it reads | Kind | Now |
|---|---|---|---|
| `control.rs` `serve_commands` (command line) | a command from a client | outside, decided on | `from_slice::<Command>`: repeated key in the envelope or in `args` -> `error malformed-line`, connection closed |
| `control.rs` `arguments` (`from_value`) | `args` already read | n/a | the object came from the strict reader above; left |
| `control.rs` client `call` | pledge's own server's reply | own server, shown | `parse_slice`; refused as a protocol error |
| service.sock messages | a service's line | outside, decided on | p-act's exchange reader (not pledge's); test: a `submit` with its first member repeated is carried out as neither; nothing approved |
| `answers.rs` | `answers.jsonl` | own state | `from_str`: repeated key -> `Error::Corrupt`, start refused (as for any corrupt answer store) |
| `delegations.rs` | `delegations.json` | own state | `from_slice`: -> `Error::Corrupt`, start refused |
| `shared.rs` `load_programs` | `programs.json` | own state | refused whole, nothing counts (an error names the file and the repeated key, escaped) |
| `shared.rs` key metadata | the holder's key meta | own state | `from_slice`; a repeated key reads as no metadata (as for unreadable meta) |
| `record.rs` `read_and_verify` | the record | own state | a repeated key is a *break* ("the key ... appears twice"), the line is not an entry; `Record::open` / `pledge history` handle a break as any other |
| `record.rs` `field` | the last line's members | own state | `from_slice` -> `None` as for an unreadable line |
| `broker_state.rs`, `config.rs` | `p_act::settings` | already strict | unchanged |
| writers (`json!`, `to_vec`) | own values | write only | left |

An error from `p_ermit::json` names the key path (escaped, bounded), which for `programs.json` includes the program name.

**The broker cannot clear (replaces my first `directory-stale` handling).** The designer's answer: the broker says `not-ready` with a
`reason`, for a missing certificate and for missing directory data alike. pledge has one state, "connected, no standing": no
issuing, restrictions kept, groups "as of" from disk, withdrawals still sent and re-sent; a standing ends it. Recorded once per
entering (a changed reason is a new entering): `broker-not-ready` (certificate, the word that already existed),
`broker-directory-stale` (directory), `broker-not-ready-unknown` (a reason pledge does not know; read from the wire as unknown,
not an error); the person is told once, in words that fit. Removed: the `error directory-stale` ending, `End::DirectoryStale` and
the 60 s asking again. Tests: each reason at sign-in and on a live connection, unknown reason, a withdrawal made in the state
reaches the broker, a standing ends it (and a new entering is recorded again), nothing is issued meanwhile. Run with p-age's
dev-dependency and `broker_tls_tests` taken out for the time p-age does not compile against p-act (its `net.rs` and `core.rs` still
use `ErrorCode::DirectoryStale` and the unit `NotReady`); the two real-p-age `not-ready` tests are therefore not run in this state.

## The package on the broker connection (item by item)

- **A1, silence (90 s):** new code, built now: any received line resets the timer; nothing for 90 s closes and reconnects
  (`End::Silent`, event `broker-connection-ended`, ordinary backoff). The 30 s ping stays. `ToPledge::Pong` (p-act e11c6e6) is
  matched as the keep-alive: nothing answered, allowed only once signed in; anything received, not only it, resets the limit. Test: a scripted broker that says
  something every 100 ms for half a second and then nothing, with the limit set to 300 ms through `Session::set_silence` (no
  clock injected; the run's own length is measured against the script).
- **B2, dialogs on not-ready:** new code. `Approvals::release_broker_waiting`: requests whose submitters are all the broker's are
  closed (dialog closes, no answer, nothing stored, one `request` entry, result `closed`, `why`); requests `service.sock` also holds
  are left alone; the broker sends them again with the standing. Test with one of each kind and a re-delivery that is then answered.
- **B3, `n` kept:** wording only. `last_n` is per connection, set by a verified standing and not touched by `not-ready`, so the first
  standing after it must be newer. Test: a standing after not-ready continues; `n = 0` after it is ignored.
- **B5, `superseded`:** new code. Its own ending on any phase (`End::Superseded`), event `broker-superseded`, the person told once,
  retried about every 60 s (the ceiling plus jitter), not from 1 s. Test through the supervisor with a scripted broker: one attempt in
  2.5 s.
- **B6, `signin` / `blocked` at sign-in:** `blocked` existed (retry was 10 minutes; now the 60 s ceiling); `signin` is new. Events
  `broker-signin-blocked` (kept as a restriction through `BrokerState::note_blocked`, waiting requests refused `blocked`) and
  `broker-signin-refused` (nothing kept changes); once per entering, told once.
- **SPEC:** the not-ready paragraph moved from the end to section 4 (what stage 2 has built) with B2, B5, B6 and the silence rule;
  "against the site's certificate authority" became the TLS root (the site CA's key is the anchor for signatures only).

Which tests ran against what: every test of this package (`broker_tests.rs`) runs against a scripted fake broker played by the test
(real signatures, real approvals). None ran against real p-age: p-age on `integration` does not answer pings yet and does not compile
against p-act's `pong`, so these lib tests ran with p-age's dev-dependency and `broker_tls_tests` taken out; the real-p-age tests
have not been run on these types.
