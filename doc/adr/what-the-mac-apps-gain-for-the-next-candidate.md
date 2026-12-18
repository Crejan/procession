---
id: what-the-mac-apps-gain-for-the-next-candidate
title: For the next candidate pledge's app shows and takes the VPN over the commands pledge already has; preserve's app changes sources, excludes, schedule and retention within the site's bounds through four requests of the daemon's own; the last snapshot's count and size come from the engine's summary; each app notifies only what a person must act on, in fixed words
date: 2026-12-18
status: accepted
---

# For the next candidate pledge's app shows and takes the VPN over the commands pledge already has; preserve's app changes sources, excludes, schedule and retention within the site's bounds through four requests of the daemon's own; the last snapshot's count and size come from the engine's summary; each app notifies only what a person must act on, in fixed words

Accepted by the mayor on 2026-12-18 as the working out of the operator's decision of that day.

Sources are `path:line` at commit `4a2b4f5` of `agent/main`.

## Context

The operator decided on 2026-12-18 what the two Mac apps gain for the next
release candidate, from the mayor's list of what they did not do: (b)
pledge's app shows the VPN, the state of the profile and a button; (e)
preserve's app shows and changes what is backed up, sources and excludes;
(f) it shows and changes the schedule, the retention and the excludes; (g)
notifications; (h) the file count and the size of the last snapshot, so that
a person sees when their own excludes leave everything out. Deferred: the
app's own setup code, the person's pick of another link, search in
snapshots.

What stands today:

- **pledge's app** leaves the VPN to the command line
  (`mac/apps/README.md:122-124`). pledge has every piece: the key and its
  state in `keys.list` (`crates/p-ledge/SPEC.md:131-134`,
  `crates/p-ledge/src/vpn_retire.rs:31-46`), the VPN in `status`
  (`crates/p-ledge/src/status.rs:46-70`), the commands `vpn.certificate`,
  `vpn.profile` and `vpn.retire` (`crates/p-ledge/SPEC.md:1340-1372`,
  `:1424-1429`, `:112-130`), the renewal (`:1375-1408`) and the record's
  events `vpn-key-created` to `vpn-renewal-refused` (`:854-866`). The
  SPEC marks it as not yet shown on a Mac (`:45-47`). pledge's app may call every command; preserve's
  app none of `vpn.*` (`crates/p-ledge/src/control_rules.rs:40-62`,
  `crates/p-ledge/SPEC.md:967-981`).
- Two members are sentences, not codes: the renewal's `why` is the text a
  failure gave (`crates/p-ledge/src/vpn_renew.rs:50-62`, `:84-99`) and a VPN
  that cannot be read says `problem` in words
  (`crates/p-ledge/src/status.rs:46-53`). Requirement 3 of
  [`mac-apps-written-new-without-atticus`](mac-apps-written-new-without-atticus.md)
  asks codes and values. The renewal's state changes without a record entry
  (`retrying`, `due`, `expired`), so `events.subscribe` does not carry it
  (`crates/p-ledge/SPEC.md:1065-1072`; requirement 2).
- **preserve on a Mac** backs up the home with the default excludes, a
  schedule of its own and the preset retention, where `p-reserve.toml` does
  not declare its own (`crates/p-reserve/SPEC.md:480-546`). The person changes
  them only by editing `p-reserve.toml` and `~/.backup_excludes` and starting
  the daemon again (`:540-546`). The retention is the site's where the bundle
  sets one, and binds (`doc/approval-formats.md:495`, `:525-530`, the
  operator's answer of 2026-12-15); the excludes are the person's, "as
  Atticus" (`crates/p-reserve/SPEC.md:544-546`); freshness is the site's
  (`:539`, `:192-199`). The app shows the source and the schedule and edits
  neither, and sends no notification (`mac/apps/README.md:211-212`;
  `crates/p-reserve/SPEC.md:553-556`). No request changes the schedule
  (`crates/p-reserve/doc/socket-protocol.md:259-265`).
- **What widens on preserve's socket** is decided: a changed retention, a
  changed exclude rule and a changed schedule widen nothing and need no check
  of their own; a change is shown to every front end
  (`doc/adr/what-widens-on-preserves-socket.md:91-93`, `:189-201`). A target
  never comes from the peer (`:87`).
- **The count and size**: a finished backup job carries `files`, from the
  engine's summary (`crates/p-reserve-core/src/rustic.rs:304-312`), only while
  the daemon lists the job; the ledger keeps `last_added_bytes` and the
  unreadable count, no count or size of the snapshot
  (`crates/p-reserve-core/src/ledger.rs:168-185`;
  `crates/p-reserve/SPEC.md:547-552`).
- **Notifications**: neither app posts one. Nothing starts either app: a person
  opens it (`doc/mvp-install.md:883-884`). pledge's questions already reach
  the person without an app: its dialog process draws a window for each
  (`crates/p-ledge/SPEC.md:775-792`), and the key holder's prompt is the
  system's.

This record concerns p-ledge, p-reserve and the apps, so it lies in
`doc/adr/`. It decides the protocol and the words; what is direction is in
point 6.

## Decision

Each point says whether it **works out** a record or a SPEC (with the place)
or is **new**.

### 1. pledge's app shows the VPN (b)

**Commands.** pledge's app uses only commands that exist; the rule per
command and peer does not change (`crates/p-ledge/src/control_rules.rs:40-62`):
pledge's app may call every command, preserve's app none of `vpn.*`, and
`events.subscribe` stays refused to preserve's app, so it hears nothing of the
VPN. *Works out* `crates/p-ledge/SPEC.md:967-981`.

| Command | What the app takes from it | Who may call it (release's pledge) |
|---|---|---|
| `status` | `vpn`: `site`, `writes_profiles`, `certificate_from`, `profile` (`written`, `certificate_from`, `identities`, `waits`), `renewal` (`state`, `due`, `not_after`, and `cause`, new below); `null` where pledge was set up with no VPN | pledge's command line and app; preserve's app gets `status` with only the version, release, commit and protocol (`crates/p-ledge/SPEC.md:996`) |
| `keys.list` | `vpn`: `usable`, `certificate`, `not_after`, and `code` (new below) where it cannot be used; absent where pledge holds no VPN key | pledge's command line and app; preserve's app (it ignores `vpn`) |
| `vpn.certificate {file}` | the certificate file the person picked, read by the app, at most 16 KiB, sent as base64; the answer's `opened`, `trusted`, `not_after`, `identities` | pledge's command line and app only |
| `vpn.profile` | hands the written profile to the system again; `opened`, `trusted` | pledge's command line and app only |
| `vpn.retire` | ends the VPN key; pledge asks the person's presence | pledge's command line and app only |
| `events.subscribe` | the record's `vpn-*` entries, and the event `vpn` (new below) | pledge's command line and app only |

**Two small changes to pledge, for requirements 2 and 3.** *New.*

1. `status.vpn.renewal` gains `cause`, a code of a closed list, beside `why`,
   which stays for the terminal: where `state` is `retrying`: `unreachable`
   (the signer not reached), `timed-out` (no answer in 90 seconds),
   `unexpected-status`, `tls`; where it is `refused`: `rejected` (401, 403 or
   400), `revoked`, `expired`, `unknown-certificate`, `bad-certificate` (the
   TLS alert that names it); where it is `unusable`: `other-site`,
   `other-person`, `not-newer`, `bad-vpn-certificate` (the codes of
   `vpn.certificate`, `crates/p-ledge/SPEC.md:1350-1354`). `verdict` is the
   one place that sorts them (`:1396-1408`). `keys.list`'s `vpn` and
   `status.vpn` gain `code` beside `problem`: `bad-vpn-key` for the key
   (`:96-99`), `unavailable` for what pledge keeps of the VPN.
2. `events.subscribe` carries `{type: "event", name: "vpn", data}` with no
   `seq`, as a job's change does (`:1065-1072`), whenever the whole of
   `status.vpn` changes, the renewal's state included. `data` is that whole
   object. A front end that missed one reads `status` (requirement 2).

**What the app shows and what the button does, by state.** One row "VPN" in
the window's keys pane, and nothing where `status.vpn` is `null` and
`keys.list` has no `vpn` (the bundle names no VPN). The app words every state
from codes; it shows neither `why` nor `problem` nor `told`, which are
pledge's terminal's.

| State (from `keys.list.vpn` and `status.vpn`) | The row says | The button |
|---|---|---|
| `usable: false` | the VPN key cannot be used (`code`) | "Retire VPN key...": `vpn.retire`; pledge asks the person's presence; afterwards the row says to ask an administrator for a new setup |
| key, `certificate: false` | waiting for the VPN certificate from an administrator; the request went with the enrolment | "Take certificate file...": an open panel for one file; `vpn.certificate` |
| certificate, `profile: null` | certificate until `not_after`; no profile written (a refusal of `vpn.certificate` left none) | "Take certificate file..." |
| certificate, profile, `waits: false` | certificate until `not_after`; profile written `written`, identities | "Open profile": `vpn.profile` |
| certificate, profile, `waits: true` | a renewed profile waits to be installed before `not_after` of the old certificate | "Open profile" |
| after `vpn.certificate` or `vpn.profile`: `trusted: false` | the site's root is not trusted for the VPN yet | "Open profile" asks again |
| after either: `opened: false` | System Settings did not list the profile | "Open profile" again; the path of the file is not shown (requirement 10) |
| `renewal.state` `scheduled` | renews on `due` | none |
| `due` or `retrying` | renewal is tried again every hour (`cause`) | none |
| `refused` | the site does not renew this certificate: a new setup with a new bundle from an administrator | none |
| `unusable` | the signer's answer is not a certificate pledge takes: tell an administrator | none |
| `expired` | the certificate has ended: a new setup | none |

A refusal of `vpn.certificate` (`no-vpn`, `bad-vpn-key`, `other-site`,
`other-person`, `not-newer`, `bad-vpn-certificate`, `unavailable`,
`bad-arguments`; `crates/p-ledge/SPEC.md:1418-1421`) is shown in the app's
words for that code; nothing was changed. `vpn.profile` answers `no-vpn` or
`no-profile` (`:1424-1429`). "Retire VPN key..." stands in the row's menu in
every state with a key.

**What stays the person's in System Settings.** Installing the profile: macOS
installs no `.mobileconfig` silently, and pledge only hands it over (`open`
lists it, `:1453-1462`). The app says that the profile waits in System
Settings and is installed there, and, after `vpn.retire`, that the profile
`<site> VPN` is removed there (`:121-124`). Giving the trust for the site's
root is macOS's own prompt, which `vpn.certificate` and `vpn.profile` cause
(`:1453-1458`). Both calls wait up to five minutes for it: the app sends them
without holding the window, shows the call as running, and the answer closes
it.

**The question of point 3 of "Who answers on `control.sock`"**
(`crates/p-ledge/SPEC.md:1025-1027`). The app sends no secret (a certificate
is public, and is bound to the key pledge holds, which checks 2 to 6 of
section 14 tie it to, `:1350-1354`), and no reply of these commands leaves the
machine. A program that answers on `control.sock` in pledge's place can show a
false VPN state and swallow a retirement, as for every command (`:1009-1014`);
it gets no key, since the key never crosses the socket. So nothing here needs
more than the accepted limit
([`pledges-front-ends-trust-whoever-answers-on-control-sock`](../../crates/p-ledge/adr/pledges-front-ends-trust-whoever-answers-on-control-sock.md)).
*Works out* that record.

**What changes where.** `mac/apps/README.md:122-124` ("the VPN stay with the
command line") goes; `crates/p-ledge/SPEC.md` section 7, "What `control.sock`
gives an app" (`:1051-1085`), gains the `vpn` event and the two `code` and
`cause` members.

### 2. preserve's app changes what is backed up and when (e, f)

**What is the person's and what is the site's.** *Works out* the operator's
answers of 2026-12-15 (`crates/p-reserve/SPEC.md:540-546`,
`doc/approval-formats.md:525-530`).

| Part | The person's? | Bounds |
|---|---|---|
| Sources | yes | see "Bounds" below |
| Excludes | yes, whole, the home included ("as Atticus") | the rules of the excludes file (`crates/p-reserve/SPEC.md:502-516`) |
| Schedule | yes, within the site's freshness | `every`, `max_age`, `idle_for`, `external_power`; `network` and `reachable` stay asked |
| Retention | the person's only where the site sets none | the rules of a retention (`crates/p-reserve/SPEC.md:684-700`); none where the site binds |
| The target, the freshness limits, the always-left-out list | no | not shown as changeable (`:543-546`, `:495-501`) |

**Where a change is kept.** *New.*

- **Sources, schedule and retention** in `choices.json` in preserve's state
  directory (`~/Library/Application Support/p-reserve`), 0600, written by the
  daemon only, atomically and synced, JSON read as the settings files are (a
  regular file of the person, no group or other write bit, unknown member
  refused, at most 64 KiB). It is not the configuration: `p-reserve.toml` stays
  the person's own file, read once at start (`:572`). The order for each part
  is the one the SPEC has for the defaults (`:484-488`), with the person's
  choice placed after the file: the site where it binds (retention only); else
  the part as `p-reserve.toml` declares it; else the person's choice in
  `choices.json`; else the default. A part `p-reserve.toml` declares is shown
  with `from: "file"` and cannot be changed over the socket (`refused`,
  `set-in-file`): the app says that it is set in the file.
- **Excludes** stay in `~/.backup_excludes`, the file the SPEC reads before
  each backup (`:502-516`). The daemon writes it on the app's behalf, as the
  person's own file: atomically in the home, mode 0600, the lines as sent, so
  that a person who edits it by hand and the app work on one list. Without the
  file the default list applies, as now.
- The daemon takes a change at once: a schedule at its next tick, sources and
  excludes at the next backup, a retention at the next prune. Nothing needs a
  restart. *New*; the restart stays for `p-reserve.toml` (`:575-580`).
- **The excludes apply to every source of the Mac.** A pattern that starts
  with `/` names a path from the root of the source it is matched in. *New*;
  the SPEC's "for the source called `home`" (`:502`) becomes "for every
  source" on a Mac, since the person now adds sources.

**The requests.** On a Mac only; a daemon that serves them lists `settings` in
`can`; elsewhere they are `unsupported`. In the form of the protocol page
(`crates/p-reserve/doc/socket-protocol.md`). *New.*

- `status` gains `settings`, the whole object, and the topic `settings`
  carries it whole at every change, whoever made it, a hand edit of
  `~/.backup_excludes` included (the daemon reads the file at each `status`
  and before each backup, and sends the event where it differs from what it
  last reported). `settings` is:
  - `sources`: `{from, revision, list}`, `list` of `{name, path, escaped}`;
    `from` is `default`, `file` or `person`.
  - `excludes`: `{from, revision, lines, refused?}`; `from` `default` (the
    built-in list, `lines` that list) or `person` (the file); `lines` as the
    file holds them, comments and empty lines included, each a string;
    `refused` `{reason, line}` where the file cannot be used (the reasons of
    `excludes-refused`, `crates/p-reserve/SPEC.md:512-516`).
  - `schedule`: `{from, revision, every, max_age, idle_for, external_power,
    network, reachable, clamped}`, seconds; `clamped: true` where the site's
    limit has fallen below the person's `max_age` since it was set (below).
  - `retention`: `{from, revision, rules}`; `from` `site`, `file`, `person` or
    `default`.
  - `bounds`: `{every_min, every_max, max_age_max, idle_for_max,
    sources_max}`, so that the app offers only what the daemon takes.
  - `revision` is the daemon's word for the state of that part (for the
    excludes, a hash of the file's bytes).
- `sources.add {name, path, base}`: `name` a plain word
  (`[a-z0-9][a-z0-9._-]{0,63}`, `:211-213`), not one there is; `path` in the
  written form of a request's paths (`socket-protocol.md:271-272`). Answers the
  new `settings.sources`. A new source makes the pair `<name>` to `site`, with
  the snapshot rule of a source left out (`required`; off the Data volume read
  live, `crates/p-reserve/SPEC.md:454-455`).
- `sources.remove {name, base}`. The pair leaves the declared set; its ledger
  entries and snapshots stay until the retention forgets them, and the newest
  of each tree is always kept (`:698-699`).
- `sources.reset {base}`: back to the default (`home`).
- `excludes.set {lines, base}`: the whole file, at most 64 KiB; every line
  checked by the check a backup makes (`:512-516`). `excludes.reset {base}`
  removes the file, and the default list applies again.
- `schedule.set {every, max_age, idle_for, external_power, base}` and
  `schedule.reset {base}`.
- `retention.set {rules, base}` and `retention.reset {base}`.
- `retention.preview {rules}`: `{forget, keep}`, the counts of snapshots the
  next prune would forget and keep under those rules, from the repository's
  snapshot list, as `prune --dry-run` works them out (`:691-705`). It opens
  the repository as `snapshots` does and reads no contents; its errors are
  those of `snapshots`.

**Refusals.** `bad-request` (`bad-member`, and the reasons `name`, `path`);
`refused` with `reason`: `set-in-file` (the part is declared in
`p-reserve.toml`), `site-binds` (retention while the site sets one), `changed`
(`base` is not the part's present `revision`: another front end or a hand
edit came first; the answer carries the present `settings`),
`out-of-bounds` with `member`, `exists` (a name there is), `not-a-directory`,
`overlaps` (a path inside or around another source), `always-left-out` (a path
inside preserve's or pledge's state directory, `:495-501`), `last-source` (the
last source cannot be removed: a Mac without a source would still be judged
by its old ledger, `:176-177`), `too-many` (more than `sources_max`),
`excludes-line` with `line` (a line the backup would refuse; no pattern is
echoed). A change that cannot be written is `failed`, and nothing changed.

**Bounds.** *New*, each the answer a competent admin gives, except where
point 6 names it:

- `every` from 15 minutes to 24 hours; `max_age` from `every` to the site's
  `fresh_within_hours` (the built-in 26 hours where pledge gives none,
  `crates/p-reserve/SPEC.md:187`, `:192-199`), so that a forced run comes before a
  pair is overdue; `idle_for` 0 to 30 minutes; `external_power` true or false.
  Where a later bundle sets a lower limit, the daemon uses the limit, keeps
  the person's value, and says `clamped: true`.
- At most 32 sources; a source is an absolute path of a directory that exists
  when it is added, that the person's account can enter, not inside or around
  another source, and outside the always-left-out list. Whether it may lie
  outside the home is point 6, question 2; until it is decided, the daemon
  refuses a path outside the home with `out-of-bounds`, `member: "path"`.
- A retention by the rules there are: at least one rule, none 0, each 1 to
  100000 or `"unlimited"` (`doc/approval-formats.md:495`).

**Whether each request widens the socket.** "Widen" as in
[`what-widens-on-preserves-socket`](what-widens-on-preserves-socket.md): a peer
gets, or makes preserve do, what it could not as its user without preserve.

| Request | Widens? | Why that is acceptable |
|---|---|---|
| `status.settings`, topic `settings` | no | paths of the configuration and the lines of a file of the person's, which every program of the person reads; `snapshots` already gives the configured paths (`what-widens-on-preserves-socket.md:83`) |
| `excludes.set`, `excludes.reset` | no | *works out* row `:92`: an added rule copies less, a removed one more, to the same target; the peer gets no byte. It writes a file the peer could write itself |
| `schedule.set`, `schedule.reset` | no | *works out* row `:93`; the bound keeps a forced run within the site's freshness, so a schedule a program sets cannot let a pair go stale unseen |
| `retention.set`, `retention.reset` | no | *works out* row `:91`: it only takes away; the history against a Mac that is taken over rests on the provider's snapshots. A site that wants more sets `backup.retention`, which binds |
| `retention.preview` | no | counts of snapshots of the configured target, less than `snapshots` gives |
| `sources.add` | no, with one judgement *new* here | preserve reads the path with its grant to read what the platform withholds and copies it to the site's repository, the person's, encrypted with the password only the person holds; nothing of it comes back to the peer but counts, and reading contents waits for the person's yes (`what-widens-on-preserves-socket.md`, point 3). The counts of a source the peer named (files, bytes, point 3 below) tell how much lies under a path the peer could not read: no name, no byte, the kind of fact jobs already carry (row `:83`). The target is not touched (row `:87`) |
| `sources.remove`, `sources.reset` | no | copies less; shown by the event and by point 3 |

A narrowing another program makes is seen: the event reaches every front end,
and point 3 and point 4 make a backup of nothing loud. *Works out*
`what-widens-on-preserves-socket.md:196-201`.

**What the app shows.** A pane "What is backed up" (sources and excludes) and
the schedule and retention in the Backup and Repository panes, each part with
where it comes from (`from`), changeable only where `from` is not `file`, and
the retention not where it is `site`. A change of the retention to rules that
keep less shows the counts of `retention.preview` and asks the person once in
the app before `retention.set`. The excludes editor sends the whole file; a
refused line is marked by its number. The app checks nothing itself: the
daemon's refusal is the check. *Works out* `mac/apps/README.md:5-6`.

### 3. The last snapshot's count and size (h)

**Where they come from: the engine's summary, never a walk.** The engine
writes a summary into every snapshot it stores; preserve already takes
`total_files_processed` from it (`crates/p-reserve-core/src/rustic.rs:304-312`).
It takes `total_bytes_processed` beside it. A walk of the snapshot would read
the whole tree and be one more read of the repository; the summary is there
for nothing. *New.*

- **The ledger** keeps per pair, with the success (`ledger.rs:203-208`):
  `last_files`, `last_bytes`, and `previous_files`, the `last_files` of the
  success before. The ledger file gains the families
  `<prefix>backup_last_snapshot_files` and `..._bytes`, labelled as the others;
  nothing of fundament reads them, as for the maintenance families
  (`crates/p-reserve/SPEC.md:733-737`).
- **`health` per pair** (and so `status.health` and the topic `health`) gains
  `last_snapshot: {files, bytes, previous_files?}`, absent where the ledger has
  no count (a success of before this change).
- **`snapshots`** gives each snapshot's `files` and `bytes` where its summary
  has them (a snapshot written by another restic may have none), so that the
  Snapshots pane shows them too.
- **Two reasons, on a Mac only**: `empty-snapshot` where `last_files` is 0, a
  warning (exit code 1, `:161`); `snapshot-shrank` where `last_files` is
  below half of `previous_files` and `previous_files` is at least 100, a
  warning that ends with the next snapshot that does not shrink again. On a
  host the counts are recorded and judge nothing, so a host's health and the
  contract with fundament stay as they are (`:843`, "On a host: the contract with fundament"). *New*; the judgement is
  the daemon's, as every health rule is (requirement 3).
- **What the app says**, from the codes: the last snapshot's files and size
  beside each pair; for `empty-snapshot` "The last backup holds no files.
  Check what is left out." with a button to the pane of point 2; for
  `snapshot-shrank` "The last backup holds far fewer files than the one before
  (N, before M)." The counts are shown as numbers, never a path.

### 4. Notifications (g)

**Who posts.** Each app, through the system's user notifications of the app's
own bundle, while it runs. Neither daemon posts: `pledge serve` and
`preserve serve` are programs in `/usr/local/bin` with no bundle, and a
notification needs one. A local notification of an app outside the App Store,
signed with the hardened runtime and not sandboxed, needs **no entitlement**
by Apple's documentation (not checked on a Mac: hand property `notify`
below); only the interruption level "time sensitive" would, and it is not
used. The app asks for permission once, at its first start, for alerts and
sound, no badge. *New.*

**That an app runs.** Today nothing starts either app
(`doc/mvp-install.md:883-884`), so a notification reaches only a person who
opened the app. That a person learns without opening the app needs the app to
start at login: point 6, question 1.

**Which events notify.** The rule is in the models (`PreserveModel`,
`PledgeModel`), a function from the state before and after an event to at
most one notification, so the sweep can check it without a Mac. A notification
is posted on the change into a state, once; again at most once a day while the
state lasts; and once at the app's start for a state that is there then. It is
withdrawn when the state ends.

| App | Event (codes) | Title, body |
|---|---|---|
| preserve | a pair's level becomes critical by freshness (`stale`, or a pair never seen past its grace) | "No backup for N days", "Your Mac's backup has not completed since DATE." |
| preserve | a pair is `overdue` and its last outcome a failure | "Backups are failing", "The last backups did not complete. Open preserve to see why." |
| preserve | a failure with a cause only the person can fix: `no-file-access`, `excludes-refused` | "Backup needs your attention", "preserve cannot read your files." / "Your list of what is left out cannot be used." |
| preserve | `empty-snapshot` (point 3) | "The last backup holds no files", "Check what is left out." |
| preserve | a pair's first success | "First backup done", "Your Mac is backed up." |
| pledge | `status.vpn.profile.waits` becomes true | "A renewed VPN profile waits", "Install it in System Settings before DATE." |
| pledge | `renewal.state` becomes `refused`, `unusable` or `expired`, or the certificate ends within 7 days while the state is `retrying` | "VPN certificate", "It ends on DATE and is not renewed. Ask an administrator." / "It has ended." |

**Which never notify.** No approval, delegation, login or setup question: they
have pledge's own window and the key holder's prompt
(`crates/p-ledge/SPEC.md:775-792`), and a notification beside them would be a
second place to look that a program of the person can imitate. No job's
progress or success but the first backup; no question of preserve's (macOS
draws it, `crates/p-reserve/doc/socket-protocol.md:91-103`); no `snapshot-shrank`
(the app shows it).

**What a notification never holds.** The words are fixed per code with numbers
and dates only: no path, no file or source name, no site, person, host,
account or identity, no text from a daemon's free members (`why`, `problem`,
`told`), no secret. So a notification on a locked screen, or in the
notification history, says nothing the person would not say aloud, whatever
the person's preview setting. *New.*

**Where the person refused notifications.** The app shows the same states in
its window and, for preserve, in the menu bar item's level as now
(`mac/apps/README.md:191-192`); one line in its settings says that
notifications are off and opens the system's notification settings. It never
asks again by itself.

### 5. What a check without a Mac shows, and what only the hand session shows

**Without a Mac** (the sweep's tests of the crates, and its step `mac-apps`,
which runs `front-checks` against a real `pledge serve` and `preserve serve`
on Linux, `mac/apps/README.md:31-42`). The settings requests are a Mac's; the
daemon's tests run them on Linux with the Mac form faked, as the tests of a
Mac's target and health do (`crates/p-reserve/src/config.rs:789`,
`crates/p-reserve/src/health.rs:236`). The checks, named as the property each
protects:

- `a_part_set_in_the_file_or_bound_by_the_site_is_not_changed_over_the_socket`
- `a_schedule_past_the_sites_freshness_is_refused_and_a_lower_limit_clamps_it`
- `an_exclude_line_a_backup_would_refuse_is_refused_when_set`
- `a_change_on_a_stale_revision_is_refused`
- `every_change_reaches_every_subscriber_whole`, a hand edit of the excludes
  file included
- `no_path_inside_the_always_left_out_list_becomes_a_source`
- `the_last_snapshots_count_and_size_come_from_the_engines_summary`
- `an_empty_snapshot_is_a_warning_on_a_mac_and_judges_nothing_on_a_host`
- `the_vpn_event_carries_the_whole_vpn_state` and
  `every_renewal_state_but_scheduled_has_a_cause_code` (p-ledge)
- `preserves_app_is_refused_every_vpn_command` (the existing test of
  `control_rules.rs:298` covers it; nothing new)
- in `front-checks`: `a_notification_follows_only_the_listed_changes`,
  `a_notification_holds_no_path_or_name` (fed a pair, source and site whose
  names look like paths and persons), `the_vpn_row_is_worded_from_codes_only`
  (recorded `status` answers for each state of the table of point 1)

**Only the hand session at the candidate** shows the following, as properties
in the form of `ci/hand-test/session.sh` (`:120-127`, `:129-163`), each with
its title and its minutes:

| Property | Title | What its record shows | Minutes |
|---|---|---|---|
| `pledgeappvpn` | pledge's app shows the VPN and takes its certificate | against a site with a VPN: the row in the waiting state, "Take certificate file..." takes a real file, macOS asks for the root's trust, System Settings lists the profile, the row then shows the certificate; "Retire VPN key..." asks presence | 15, with M1 of `vpn-profiles-on-a-mac` |
| `appsettings` | preserve's app changes what is backed up and when | a source added and removed, an exclude line added, a refused line marked, the schedule changed and the next backup going by it, a retention changed with its preview, a part set in `p-reserve.toml` shown and not changeable | 15 |
| `appcounts` | preserve's app shows the last snapshot's files and size, and a backup of nothing | the counts after a backup; an excludes file of `*` and a backup: the warning and the notification | 5 |
| `notify` | the apps ask once for notifications and say nothing private | the system's question at the first start; "First backup done" and a refused excludes file notify; on the locked screen the words of point 4 and no path; with notifications refused, the window says so | 10 |
| `loginitem` | the apps start at login, and the person can stop it | only where point 6, question 1, is answered yes | 5 |

What only a Mac shows of these: that `UNUserNotificationCenter` posts from a
bundle with no entitlement; how System Settings lists the profile on the
macOS of the candidate's Mac; that `total_bytes_processed` of a snapshot of a
mount is the source's size; that the daemon's write of `~/.backup_excludes`
keeps the person's ownership.

### 6. Left open: direction for the operator

1. **Do the two apps start at login?** Without it, a notification reaches only
   a person who opened the app, and point 4 hardly works. Options: (a) each
   app registers itself as a login item at its first start (macOS 13's
   `SMAppService.mainApp`, no entitlement), shown in System Settings under
   Login Items, with a switch in the app; (b) the package starts them by a
   launch agent; (c) nothing starts them, as now. Recommendation: (a), for
   preserve's app at least, since the backup's failures are the reason;
   pledge's app the same for the VPN's renewal. Consequence: the package's
   "nothing starts it" changes, the menu bar item is there after login, and the
   person can switch it off. Waiting on it: g, and the hand property
   `loginitem`.
   *answered: (a), accepted by the mayor on 2026-12-18 and named to the operator, who can object: each app registers itself as a login item at its first start, with a switch in the app.*
2. **May a person back up paths outside their home** (another volume,
   `/Users/Shared`) to the site's repository? Atticus's pattern is "an include
   list, default the user's home" (`crates/p-reserve/SPEC.md:482-483`), which
   says nothing of outside. Outside the home costs the site storage at the
   provider (money) and may carry data that is not the person's. Options: (a)
   any directory the account can read; (b) only inside the home.
   Recommendation: (b) for this candidate; (a) later where a site asks.
   Waiting on it: the bound in point 2 (the daemon refuses outside the home
   until it is decided).
   *answered: (b), accepted by the mayor on 2026-12-18 and named to the operator, who can object: a person backs up only paths inside their home in this candidate.*
3. **May a person shorten the retention where the site sets none**, down to
   one snapshot? Each prune then forgets the rest, which cannot be undone in
   preserve; any program of the person's account can ask it
   (`what-widens-on-preserves-socket.md:91`). Options: (a) yes, within the
   rules; (b) not below the preset Standard. Recommendation: (a): the record
   judged it as taking away only, a site that cares sets `backup.retention`,
   and the provider's snapshots stand behind. Consequence of (b): a bound the
   SPEC does not have. Waiting on it: nothing; (a) is built unless the
   operator says (b).
   *answered: (a), accepted by the mayor on 2026-12-18 and named to the operator, who can object: a person may shorten the retention within the rules where the site sets none.*
4. **May a person pause the schedule?** Not offered in this record.
   Recommendation: no pause in this candidate; the bounds keep backups within
   the site's freshness. Waiting on it: nothing.
   *answered: no pause of the schedule in this candidate, accepted by the mayor on 2026-12-18 and named to the operator, who can object.*

## Consequences

- pledge's app covers the VPN with no new command and no change of the rule
  per command and peer; pledge gains one event and two code members.
- preserve's socket gains `settings` in `status`, the topic `settings` and
  ten short requests on a Mac; none widens what a peer can do, and the one
  new judgement (counts of a source the peer names) is written above.
- `choices.json` is a second place a Mac's settings come from, after
  `p-reserve.toml`; the app says per part which one holds.
- The ledger grows by two families, the health of a Mac's pair by two reasons;
  a host's health is unchanged.
- The apps post notifications, and only while they run; how often they run is
  point 6, question 1.
- Entered on acceptance: `mac/apps/README.md` ("pledge's app", "preserve's
  app"), `crates/p-ledge/SPEC.md` section 7 ("What `control.sock` gives an
  app", "`pledge status`"), `crates/p-reserve/SPEC.md` ("A Mac without a
  settings file", "Health", "The daemon") and
  `crates/p-reserve/doc/socket-protocol.md` (a correction with the requests,
  members, topic and refusals of point 2 and the members of point 3).

### Pieces to build, in order

1. pledge: the `vpn` event and the `cause` and `code` members; then pledge's
   app's VPN row.
2. p-reserve-core and the daemon: the counts in the ledger, health and
   `snapshots`, and the two reasons; then the app's counts.
3. The daemon: `choices.json`, `status.settings`, the topic and the requests;
   the excludes for every source; then the app's panes.
4. The notification rule in both models, then the posting in both apps; the
   login item after point 6, question 1.
5. The hand script's steps for the properties of point 5, in
   `crates/p-reserve/mac/hand-test/first-backup-run.sh` and
   `crates/p-ledge/mac/hand-test/app-run.sh`, and their names in
   `ci/hand-test/session.sh`.
