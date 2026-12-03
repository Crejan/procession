---
id: an-actions-choices-come-from-the-register
title: An adapter action names where a parameter's choices come from, and the core fills them per resource and caller from the register
date: 2026-12-03
status: accepted
---

# An adapter action names where a parameter's choices come from, and the core fills them per resource and caller from the register

## Context

An adapter of place declares its actions once, in `describe`, which the
core reads at start and on `SIGHUP` (`crates/p-lace/SPEC.md`, 7.2). An
action's parameters are a JSON Schema, and the UI turns an `enum` into a
choice. One `describe` holds one schema per action for every resource and
every caller.

The `dcv` adapter of section 10.2 needs two choices that differ:

- `session`: one of the resource's `dcv.sessions`, a list the import
  writes into the resource's settings of the capability ("the provisioning
  model knows which desktops it installs", 10.2);
- `as`: the holder's login or one of the resource's `dcv.accounts`.

The first differs by resource, the second by resource and by whose
reservation the action concerns. As built, such a parameter can only be a
string the adapter checks, and the page shows it as a text field (SPEC,
"Open questions"). A person then types a session name or an account by
hand, and a typo is a refusal from the adapter instead of a choice that
was never offered.

The choices of 10.2 are facts of the register (the resource's settings and
the reservation), not of the target: 10.2 decided against asking the host
which desktops it has, because the seat protocol's sudo list does not cover
that. The decision of where the dcv adapter lives (fundament, written into
place's configuration by fundament's service type) and that the adapter's
side of the contract is the crate `p-lace-adapter`
([`python-binding-of-p-ermit`](python-binding-of-p-ermit.md)) frame this.

### Options

| Option | What changes | What it costs | What it protects |
|---|---|---|---|
| **A. As built**: a free string the adapter checks | Nothing; 10.2 says `session` and `as` are text | A person types a session or account name; a typo is a refusal after the click; the page cannot show what may be chosen | The contract stays as small as it is |
| **B. Choices from the register** (recommended): an action may name, per string parameter, the sources of its choices; the core resolves them from the resource's settings of the capability and the reservation, builds the form's choice from them and refuses a value outside them | Section 7.2: one optional member of an action; `p-lace-adapter`: the member read and checked in `describe`, one resolver both sides share; the core: the resolver before the form and before `act` | One member in the contract, a resolver of about two sources, a check in the core | The person picks from what the register says exists; the core refuses a value outside it before the adapter runs, as it does for the schema; no adapter process runs to build a form; `rate` can check it without calling out (6.1) |
| **C. A fifth verb** `choices`, which the core calls with the resource and the caller when a form opens | Section 7.2: a verb, its input and output, its time limit and failure; the UI waits on it; MCP cannot use it in `rate` | A process per form opened; a form that waits or fails when the adapter does; one more verb for every adapter author | Choices that only the target knows (a live list on a host) |
| **D. `describe` per resource** | `describe` gets the resource; the core holds a description per resource and reads them again on every import | One `describe` call per resource at start and on every change; the compiled schemas per resource | The same as B, and choices from anything the adapter computes from the settings |

C and D buy choices that do not come from the register. 10.2 needs none:
both its choices are in the resource's settings and the reservation. A
target-side list can come later as C, beside B, if an adapter needs one.

## Decision

Decided by the operator on 2026-12-03, option B ("Q1: B, the choices come
from the register").

An action may carry `choices`: for a parameter of type `string`, the list
of sources whose values, joined in order and without repeats, are the only
values the parameter may take.

```json
{"name": "start", "title": "Start desktop", "requires": "holder-or-sharee",
 "params": {"type": "object",
            "properties": {"session": {"type": "string"}, "as": {"type": "string"}},
            "required": ["as"]},
 "choices": {"session": [{"from": "settings", "pointer": "/sessions"}],
             "as": [{"from": "holder"}, {"from": "settings", "pointer": "/accounts"}]},
 "result": "none", "params_order": ["as", "session"],
 "rating": {"exposure": "internal", "damage": "recoverable", "disruption": "brief"}}
```

The sources, a closed list:

| `from` | Values |
|---|---|
| `settings` | the array of strings at the JSON pointer `pointer` in the resource's settings of this capability; nothing if it is absent or not an array of strings |
| `holder` | the login of the holder of the reservation the action concerns |
| `caller` | the caller's login |

The reservation an action concerns is the one `reservation_logins` already
goes to (7.2, "As built"): the caller's own, else the one shared with the
caller, else the resource's only one; with none, `holder` gives nothing.

- `describe` is refused (the adapter shown as broken) if `choices` names a
  parameter that is not a property of type `string`, a source not in the
  list, or a pointer that is not a JSON pointer.
- The core resolves the choices when it builds a panel for a viewer and
  again before it calls `act`; a value outside them is refused as
  `invalid` before the adapter runs, as a value that breaks the schema is.
  No choice left means the parameter cannot be given: if it is required,
  the action is shown without a button and refused when called.
- The UI shows the choices as it shows an `enum`. Over MCP the parameter
  stays a string; the tool's description says that the values come from
  the resource; `rate` and `perform` check them from the register.
- `p-lace-adapter` reads and checks the member and holds the resolver; its
  `check_params` takes the call (resource, reservations, caller) and
  checks the choices with the same code as the core, so an adapter's
  second check needs nothing of its own. The Python binding's
  `check_params` takes the call it read in the same way.
- `schema_version` stays 1: nothing of the contract is released, and the
  only core is the one that reads the member.

## Consequences

- 10.2 can be declared as written: `session` from `dcv.sessions`, `as`
  from the holder's login and `dcv.accounts`, both offered as choices.
- The settings schema an adapter declares should make the pointed-to array
  an array of strings, so an import with something else is refused there
  and not seen first as an empty choice.
- An adapter whose choices depend on the target still has a free string
  (option A) until a verb like C is decided.
- The core reads a resource's settings and its reservations when it builds
  a panel; it already does both for `status` and `requires`.

### What it changes

- `crates/p-lace/SPEC.md` 7.2: the member `choices` in the action list of
  `describe`; 7.4: a choice in the form; 6.1: the check in `rate` and
  `perform`; 10.2: the `params` column names the sources; "Open
  questions": the first entry goes.
- `crates/p-lace-adapter`: `Action` gains `choices`; `compile` checks it;
  a resolver of the three sources; `check_params` takes the call.
- `crates/p-lace`: the panel and the action form fill the choices; `act`
  checks them in its transaction.
- The Python binding: `check_params(describe, call)` instead of
  `check_params(describe, action, params)`; it is not built yet.

### Not verified

- That a `session` without a value is what the seat protocol's claim
  helper accepts (10.2 gives `[--session <s>]` as optional); nothing of
  the dcv adapter is in procession.
- The rating in the example is an illustration, not the dcv adapter's.
