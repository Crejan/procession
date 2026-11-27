---
id: a-delegation-is-for-the-services-it-was-issued-with
title: A delegation is for the services it was issued with, kept and checked by pledge
date: 2026-11-24
status: accepted
---

# A delegation is for the services it was issued with, kept and checked by pledge

## Context

A delegation carries the person, some groups, a validity and a label, and
pledge keeps two ceilings beside it. Nothing in it names a service or a
host. The broker's group rule (R10, check 4) belongs to stage 3. So a
delegation's key signs calls that are approved at every service on every
host whose key the person's pledge knows, without a dialog up to the
automatic ceiling.

That reach is wider than any holder needs. `pledge agents start` already
takes the services the holder is to call (`--service host/name=url`, or the
`services` of `config.json`) and writes them into the bundle's configuration
line, which is under no signature; only the holder reads them. A browser
session of player is a delegation whose key lies on a realtime host, where
root can read it. With that key root reaches every other service of the
person as well.

Every approval is made by pledge: it signs a request in mode `automatic`
itself, with the automatic approval key, and neither the broker nor a
service lets an action through without an approval. A rule pledge keeps
therefore holds for the calls that pass unasked as for the ones put to the
person.

## Decision

- **A delegation is for the services it was issued with**: the pairs of
  host and service name that its bundle names. pledge keeps them in its
  entry of the delegation, beside the ceilings. There is no delegation for
  every service, and no option that makes one.
- **pledge refuses a request whose call names a service that is not among
  them**, once the call verifies under the delegation and before the
  request's signature, the limits and the ceilings are looked at, with the
  reason `service-not-delegated`. It is a verdict: stored and answered
  again like `ceiling`. The record entry names the service and the host. The
  first such refusal under a delegation is told to the person once, with the
  words that the delegation's key may be in other hands and how to withdraw
  it; a holder that got its bundle from pledge never causes one.
- **The person sees the services when issuing**: the question of `agents
  start` lists them, and `pledge agents list` shows them. Nothing is typed
  that was not typed before.
- **An entry without services is for none.** A delegation issued before
  this rule ends with the upgrade of pledge; the person starts the agent
  again.
- **Nothing signed changes**: not the certificate, the call, the request or
  the bundle. The broker and the services do not learn the binding and do
  not check it. `service-not-delegated` is a new word in pledge's closed
  list of reasons, which a reader that does not know it reads as `unknown`.

## Consequences

- A copied key of a delegation is good only at the services the person
  named for it, also for what passes unasked. For a browser session of
  player that is `player` on that one host, where root can act without it.
- The binding has the standing of the ceilings: pledge's own store and
  check, on the person's machine. Whoever can use the person's automatic
  approval key without pledge (a program in the person's session, with keys
  kept in files) is not held by it, as by no rule of pledge.
- The ceilings stay per delegation: within the bound services, a raised
  automatic ceiling holds for every action of every one of them.
- An administrator cannot see at the broker what a delegation is for.
  Binding by the certificate (a new extension, checked by the broker and
  the service) would give that; it is a change of the agent's certificate
  and of three parties' checks, and can follow without undoing this.
- The group rule of stage 3 stays what decides whether a person may have a
  service act at all. The binding narrows inside it and replaces none of it.
- A bundle a person builds by hand for a service not named at issuing no
  longer works.
