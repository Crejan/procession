---
id: the-site-file-names-service-bindings-and-a-clearance-says-r10-was-checked
title: Stage 3's forms - the site file names each service's binding, and a clearance says that R10 was checked
date: 2026-12-17
status: proposed
---

# Stage 3's forms: the site file names each service's binding, and a clearance says that R10 was checked

Sources are `path:line` on procession `agent/main` at `0a27dc0` and fundament
`agent/main` at `79d44b8c`; a path of fundament is named with its project
first. Nothing was built or run for this record.

## Context

Three pieces wait on forms that nobody has drafted:

- **The binding half of the broker's check 4 (R10).** R10 says: the person is
  enabled, every group the delegation names is a group the person is in, and
  "at least one of them is among the groups that the service's binding names
  for this host" (`doc/approvals.md:261-275`). The broker has built the
  every-group half and not the binding half, "which needs the `services` of
  the site file; until then no binding is read and a delegation with no group
  passes" (`crates/p-age/SPEC.md:91-106`, the code
  `crates/p-age/src/core.rs:622-624`). The site file has no `services` member
  (`crates/p-age/SPEC.md:527-536`, `crates/p-age/src/site.rs:91-100`).
- **How place learns that the site is at stage 3.** place grants by groups
  (`reserve_groups`, `admin_groups`), and "they are true membership only under
  a verified clearance of stage 3" (`crates/p-lace/SPEC.md:388-403`,
  `doc/adr/a-service-rates-with-the-caller-and-again-before-perform.md:24-28`).
  How place learns the stage "is not decided"
  (`crates/p-lace/adr/agent-entrance-only-from-stage-3.md:40`).
- **place's phase 4**, the agent entrance on the broker form
  (`crates/p-lace/SPEC.md:1571-1572`), which waits on both.

### What is fixed already, and what is only named

Decided:

- Which groups may use a service is a required `groups` parameter on the
  service's binding, "and that is its one home" (`doc/approvals.md:728-732`).
  The broker's host holds "which groups may use which service on which host,
  from the site project" (`doc/approvals.md:488`). fundament has the parameter
  (fundament `doc/model/approvals.md:49`, required, never defaulted) and a
  query for it, `agent_services(site)`, "per type and host the binding and its
  groups" (fundament `doc/model/approvals.md:603-604`); the site file's
  `groups` are "the groups those services name" (fundament
  `doc/model/approvals.md:267-274`).
- The broker's clearance "says 'passed' and nothing more"
  (`doc/approvals.md:656-658`). Its form is `v`, `type`, `request`,
  `approval`, `at` (`doc/approval-formats.md:312-343`,
  `crates/p-act/src/clearance.rs:33-42`), at most 1 KiB
  (`doc/approval-formats.md:104-105`).
- The freeze: a form is a draft until the stage that first runs it across
  real parts is declared done; from then a new member is a new `v` and a new
  namespace (`doc/approval-formats.md:56-63`). **The clearance freezes with
  stage 2**, not with stage 3 (`doc/approval-formats.md:68-70`). The site file
  "in its target form", the certificates the site CA issues, the site bundle,
  the code's tag, the enrolment request and the service entry freeze with
  stage 3 (`doc/approval-formats.md:71-74`).
- Stage 2 is not declared done: its keys in the Secure Enclave, the presence
  check in hardware and the sandbox of R2 are not built
  (`doc/approvals.md:17-21`); no record of a declaration was found in `doc/`
  or `crates/`. So the clearance is a draft today, at `v` 1, and stops being
  one when stage 2 is declared done.
- Unknown members make a document invalid (`doc/approval-formats.md:86-87`);
  the site file's reader refuses them (`#[serde(deny_unknown_fields)]`,
  `crates/p-age/src/site.rs:91`), and so does the clearance's
  (`o.finish()`, `crates/p-act/src/clearance.rs:41`). A new member is
  therefore a release that every reader takes before any writer writes it;
  the service entry's narrowing is the precedent
  (`doc/approval-formats.md:820-829`).
- No service but place reads a caller's groups: `Caller::groups` is called
  nowhere outside `p-act` (searched `crates/*/src`); the core says they are "a
  claim, and never a ground to grant anything"
  (`crates/p-act/src/service/core.rs:82-86`).

Only named, never specified: the stage-3 "target form" of the site file. The
broker's SPEC lists how the built form differs from "the stage-3 form of the
site project's view" (`crates/p-age/SPEC.md:668-685`): `persons` and `hosts`
as mappings rather than lists, `groups` as a mapping with descriptions, and
the members `services`, `ca` and `settings`. Nothing says what `services`,
`ca` or `settings` hold. fundament writes the built form
(fundament `doc/model/approvals.md:267-274`).

### What is protected

- **By the binding half:** who may have a service on a host act at all, as
  the site project says, from a person whom the site gave no group of that
  binding. The path: the person's agent, a signed call, the service's
  request, the broker. The boundary is the broker (R10 is the broker's,
  `doc/approvals.md:301`). Without the half, every enabled person can have
  every service on every host the site file lists carry out what their
  pledge's ceilings let through.
- **By the clearance's fact:** place's group rights (`reserve_groups`,
  `admin_groups`, the release of another's reservation) from a person who
  names in a delegation a group they are not in. The path: agent, signed call,
  place's `mcp_listen`, place's `perform`. The boundary is the broker's
  every-group check; place cannot check membership itself. What place must
  know is not "the site's configuration says stage 3" but "the broker that
  cleared this call ran R10". A broker that predates the every-group half, or
  one that does not read bindings, clears a call whose groups only the person's
  own pledge wrote (`crates/p-lace/adr/agent-entrance-only-from-stage-3.md:11-14`).
- A broker that is taken over is outside both: R10 is gone with it
  (`doc/approvals.md:337`).

## Decision

Four parts. Part B holds the operator's choice; parts A, C and D are written
so that they hold under each of its options, and say where they differ.

### A. The site file's member `services`

```json
{"v":1,"persons":[...],"hosts":[{"name":"a.example","key":"ssh-ed25519 AAAA..."}],
 "groups":["place-admins","rt-operators"],
 "services":[{"host":"a.example","name":"place","groups":["place-admins","rt-operators"]}]}
```

| Member | Type | Meaning |
|---|---|---|
| `services` | array, required, may be empty | one entry per service for agents the site binds to a host |
| `services[].host` | string | a host of `hosts`, byte for byte (the model's host name, `doc/approval-formats.md` section 3) |
| `services[].name` | string | the service's type name, `[a-z][a-z0-9-]*`, as a call's `service.name` (`doc/approval-formats.md` section 3) |
| `services[].groups` | array of strings | the groups of the binding: at least one, sorted, no duplicate, each one of the site file's `groups` |

- **Refused, the whole file:** an entry whose host is not in `hosts`; two
  entries with one `host` and `name` (a host has at most one service of a
  type, `doc/approval-formats.md` section 3); an empty or unsorted `groups`,
  a duplicate, or a group the site file does not name; more than 8 entries for
  one host (the bound of the list of services,
  `doc/approval-connections.md:490`); more than 64 groups in one entry
  (proposed here; no source bounds it). A refused file refuses `page check`
  and the start, as every refused site file does.
- **Check 4, the binding half:** for a request from `service.name` on
  `service.host`, the entry with that host and name; at least one group of the
  delegation is one of its `groups`. **No entry** for that host and name is
  `not-entitled`. **A delegation with no group** is `not-entitled` everywhere:
  "at least one of them" has nothing to hold for it. That is R10 as decided
  (`doc/approvals.md:263-264`), and it ends what `crates/p-age/SPEC.md:104-106`
  allows until then. The check is made again for an answer that comes back, as
  the every-group half is.
- **Required, not optional.** A broker whose reader knows `services` refuses a
  site file without it. A member that, left out, runs the stage-2 check would
  let one slip in the site project's renderer widen every service on every
  host without a word; fundament has the data at every site that has a service
  for agents (its `groups` are required), and a site with none writes `[]`.
- **What `services` does not do.** It does not admit a service to the list of
  services, which stays the service's signed entry
  (`doc/approval-formats.md` section 13); an entry for a service the site file
  does not bind is still kept, and its requests are `not-entitled`. Finer rules
  per action or noun are not here (`doc/approvals.md:731-732`).

### B. The clearance's fact: how a service learns that R10 was checked

The three options of the earlier answer, as they change the forms.

**a. A setting.** The operator turns place's `mcp_listen` on only at a site
whose broker reads `services` (part A). The clearance stays as it is, and
`doc/approvals.md:656-658` stands. place checks nothing.

- Costs: nothing to build beyond part A. A sentence in place's SPEC and the
  operator's guide.
- Leaves open: a site that sets `mcp_listen` while its broker runs an older
  release (before the every-group half, or before part A) grants by groups the
  person's own pledge wrote, and nothing says so. The risk sits with whoever
  writes place's settings, at every site and every later pin.

**b. The clearance says so.** A new optional member:

```json
{"v":1,"type":"clearance","request":"sha256:9c2f...e1","approval":"sha256:41ab...07","at":"2026-11-11T15:04:41Z","r10":"checked"}
```

| Member | Type | Meaning |
|---|---|---|
| `r10` | string, optional | `"checked"`: the broker ran check 4 in full (every group the delegation names is the person's at `at`, and one of them is among the groups the service's binding names for this host) and it held. Absent: the broker did not run R10 in full; the delegation's groups are a claim. A reader refuses any other value |

- The broker writes it on every clearance once its reader knows `services`
  (part A), and never before. Its value is constant: the request, whose hash
  the clearance carries, already holds the agent's certificate and with it the
  groups that were checked, so the clearance names no groups and stays far
  below 1 KiB.
- **The core enforces it, not place.** `p_act`'s service core hands a service
  at `perform` a `Caller` whose groups are the certificate's only under a
  clearance with `r10`; under one without, the groups are empty and the person
  is still verified. At `rate` they stay a claim, as decided
  (`doc/adr/a-service-rates-with-the-caller-and-again-before-perform.md:24-28`).
  The core rates again before `perform` with that caller, so a call that needs
  a group and has none verified performs nothing
  (`doc/adr/a-service-rates-with-the-caller-and-again-before-perform.md:35-37`).
  No service but place reads groups today, so nothing else changes.
- `doc/approvals.md:656-658` is amended: the clearance says "passed", and
  whether it passed under R10.
- Costs: one optional member in a stage-2 form while it is still a draft; a
  reader and a writer in `p-act`; the core's rule; tests at the core.
- Leaves open: nothing on place's side. A site whose broker predates part A
  gets clearances without the member, and place grants nothing by groups
  there, by itself.

**c. b and the settings check.** b, and place refuses to start its agent
entrance without the broker form's settings. That part is already written:
the entrance's settings are the shared ones and the broker form's, not the
local approver's (`crates/p-lace/SPEC.md:1474-1478`). c builds what b builds.

**If stage 2 is declared done before b is built**, the clearance is frozen
and b becomes a new form: `v` 2 in a new namespace `clearance-v2@procession`,
a second allowed-signers line at every service
(`doc/approval-formats.md:388-393`), and a reader of both. Under b or c the
member should therefore land before stage 2 is declared done.

### C. What freezes with stage 3, and what a later stage may add

- **The site file freezes as the built form plus `services`**: `v` 1,
  `persons` (a list of `{name, keys}`, the four keys required, as built,
  `crates/p-age/src/site.rs:52-80`), `hosts` (a list of `{name, key}`),
  `groups` (a list of names), `services` (part A). The other differences
  named at `crates/p-age/SPEC.md:668-685` are dropped: a mapping by login and
  a list with unique names say the same, descriptions of groups are for people
  and the broker reads none, and the CA and the two settings stay in the
  broker's configuration (`site_ca`, `waiting_per_agent`,
  `directory_max_age_seconds`), where fundament's role writes them today.
  Changing them now costs both readers and writers a rewrite and protects
  nothing.
- **The clearance** freezes with stage 2, with `r10` under b or c and without
  it under a.
- **A later stage adds only by a new `v`.** Finer rules per action or noun
  (`doc/approvals.md:731-732`), a request between persons or a second
  person's approval (a clearance that names every person whose approval is
  needed, `doc/approvals.md:603-608`) are each a new `v` of the form they
  change, with a reader that refuses a `v` it does not know. Nothing is
  reserved in advance.

### D. Introducing it at a site whose pinned release does not read it

Each reader refuses what it does not know, so the order is readers first,
then writers:

1. **The release.** One release holds the reader of `r10` (under b or c) in
   `p_act`, for every service, and the broker that reads `services`, runs the
   binding half and writes `r10`. Its commit is the floor.
2. **Every host with a service for agents is converged to that release first.**
   Its reader accepts a clearance with and without `r10`. A service still on
   an older release refuses every clearance with `r10` as malformed: its calls
   are refused, nothing runs (fail closed), until its host is converged.
3. **Then the broker's host**, with the site file carrying `services`. Here
   both directions fail closed at `page check`, which fundament's role runs in
   the handler chain before the restart (fundament
   `doc/model/approvals.md:207-226`): an older broker refuses the site file
   with `services` (unknown field), the new one refuses it without. The
   broker keeps running on what it read at its last start. fundament cannot
   tell from an archive whether its broker reads `services`
   (fundament `doc/model/approvals.md:220-226`); as for `client_release`, it
   writes `services` for a release at or after the floor commit and states
   the floor in its model page.
4. **From then every delegation needs a group** of the binding of each
   service it calls. A person whose delegations name no group is refused
   `not-entitled` at every service until their pledge issues new ones with
   groups.
5. **Then place's `mcp_listen`.** Under b or c, place grants by groups only
   for calls cleared with `r10`; an order of these steps that goes wrong
   grants nothing. Under a, setting `mcp_listen` before step 3 is the gap
   named in B.a.

For place's groups to pass both halves, place's binding in fundament names
every group of `reserve_groups` and `admin_groups`: a group the site file does
not name counts as not a member (`crates/p-age/SPEC.md:96`), and the site
file's `groups` are those the bindings name.

### Recommendation

- **Part B: b**, or c, which builds the same. The fact is per clearance and
  cannot be forgotten in a settings file at the next pin; the accepted text
  already speaks per clearance ("true membership only under a verified
  clearance of stage 3", `crates/p-lace/SPEC.md:393-395`). It changes one
  decided line, `doc/approvals.md:656-658`, which is why it is the operator's.
  Correction to the earlier answer: it called the clearance "a form of
  stage 3"; it is a form of stage 2 (`doc/approval-formats.md:68`), still a
  draft, and it should take the member before stage 2 is declared done.
- **Part A as written**, with `services` required. It works out R10 and its
  "one home" (`doc/approvals.md:261-275`, `:728-732`).
- **Part C:** freeze the built form plus `services`.
- **Part D:** readers first; services' hosts before the broker's host for
  this release.

## Consequences

Under b or c, on acceptance:

- `doc/approval-formats.md` section 6 gains `r10`; `doc/approvals.md:656-658`
  says "passed, and whether under R10"; `doc/approval-formats.md:71-74`
  names the site file's frozen form as part C has it.
- `crates/p-age/SPEC.md`: the site file's members with `services`
  (`:527-536`), check 4's binding half (`:91-106`), the clearance with `r10`,
  the freeze list (`:668-685`) replaced by part C.
- `crates/p-act`: the clearance's reader and writer, and the core's rule on
  `Caller` at `perform`.
- `crates/p-lace/SPEC.md:402` and
  `crates/p-lace/adr/agent-entrance-only-from-stage-3.md:40` say how place
  learns it: per clearance, by `r10`. Phase 4 can be built.
- fundament: `approval_view(site)` writes `services` from
  `agent_services(site)`, with the floor; place's binding names place's
  groups.

Under a: no change to the clearance or the core; `doc/approvals.md:656-658`
stands; place's SPEC and the operator's guide say that `mcp_listen` is set
only at a site whose broker reads `services`, and the gap in B.a stays.

Either way, a delegation with no group is refused everywhere from the broker
that reads `services` on; a person learns it as `refused` (`not-entitled`)
at the first call.

### Open

- **The operator:** a, b or c (part B).
- **The mayor:** `services` required rather than optional (part A); the
  named stage-3 differences dropped (part C); the bound of 64 groups in one
  binding (part A); stage 2's declaration held until `r10` lands, under b or c
  (part B).
