---
id: presence-prompt-names-what-is-asked-and-never-cuts
title: The presence prompt names, after pledge's fixed words, the service, host and action of a call or the person and counts of a plan, and what does not fit is refused, never cut
date: 2026-12-02
status: proposed
supersedes: presence-prompt-words-never-cut
---

# The presence prompt names, after pledge's fixed words, the service, host and action of a call or the person and counts of a plan, and what does not fit is refused, never cut

## Context

The system's presence prompt on a Mac carries text the key holder sets. It
cannot show a request whole (the parameters alone may be 2000 characters), so
pledge's own dialog shows the request and the prompt names it in few words. The
prompt's words come from the reader through the key holder, not through the
dialog process; they are the person's check against a dialog that lies. The
owner's hand check 5 showed that the prompt cut a 600-character text after
about 510 characters of the program's own text, on one Mac in one language.

A plan ([`a-plan-is-exact-calls-approved-once`](a-plan-is-exact-calls-approved-once.md);
not built) has a prompt too: the confirmed approval key's signature over the
plan. It is no call and has no one service, host or action; a list of its steps
would not fit and would have to be cut. The accepted ADR names what a prompt
names for a request, a login and a delegation only.

## Decision

- The prompt's text is at most 300 characters. It begins with the key holder's
  fixed words (at most 40, the same for every prompt of one purpose); nothing
  stands before them.
- For a request it then names the service, its host and the action; for a
  login the user and the host (a name from `known_hosts`, or the fingerprint);
  for a delegation the person, the **number** of groups and the validity; for a
  plan the person, the **number** of its calls, the **number** of hosts, the
  **number** of changes among them, and the time until which it is good.
  Never a parameter, never the agent's claim, never a list of groups, never a
  list of steps or hosts.
- What does not fit is refused, never cut. A prompt that ends in "and more"
  checks nothing: what was left out is where a lie would be.
- The bound of a call is a property of the call: the service's name, host and
  action together are at most 240 characters, enforced by p-act's
  `Call::showable` with `not-showable`. A service refuses such a call before
  anybody is asked; pledge refuses it too, and pledge's refusal is the one that
  counts. The key holder still checks the length it is handed and fails rather
  than shorten.
- The words of a plan are built by pledge from the signed plan alone and fit
  the holder's bound by construction, since they hold a name, three counts and a
  time; a plan whose person's name would not fit is refused as not showable,
  never cut. The plan itself is read in pledge's dialog, which comes first
  ([`a-plan-keeps-two-steps-as-a-delegation-does`](../../crates/p-ledge/adr/a-plan-keeps-two-steps-as-a-delegation-does.md)).

## Consequences

- p-act (`MAX_PROMPT_NAMES_CHARS`), every service that checks a call before
  submitting it, and pledge change together if the bound changes.
- The bound holds with keys in files too, where there is no prompt, so a call
  that is showable on Linux is showable on a Mac.
- The prompt does not tell the person the parameters: a dialog that lies about
  parameters alone is not caught by comparing with the prompt. For a plan the
  prompt tells the counts and the end, so a dialog that shows a longer plan or
  a later end than the prompt says is caught; what the calls are, the person
  reads only in the dialog.
