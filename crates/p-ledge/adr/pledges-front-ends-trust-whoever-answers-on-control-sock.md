---
id: pledges-front-ends-trust-whoever-answers-on-control-sock
title: pledge's command line and app take whoever answers on control.sock for pledge, and the SPEC says what that leaves open, setup included
date: 2026-12-07
status: proposed
---

# pledge's command line and app take whoever answers on control.sock for pledge, and the SPEC says what that leaves open, setup included

Sources are `path:line` on procession `agent/main` at `bb2fd34` with the
changes of the commit that adds this draft. Nothing was built or run for the
draft; what a Mac does is named as not tried where it is.

## Context

pledge's command line finds `control.sock` in its socket directory:
`--socket-dir`, else `$XDG_RUNTIME_DIR/pledge`, else `$TMPDIR/pledge`
(`crates/p-ledge/src/paths.rs:25-26`, `:47-48`; `crates/p-ledge/SPEC.md:1327`).
pledge's app, being built, finds it the same way. Neither checks who answers.
pledge checks its peers by code signature (`crates/p-ledge/SPEC.md:915-919`,
`:941-954`); the other direction is checked by no record. The directory is the
person's: a program of the person's account can start a front end with
another directory, or remove the socket's name and bind its own while pledge
runs, or boot pledge's launch agent out first
(`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:33-49`, the same
finding for preserve). preserve's app stays on `control.sock` because what it
is told "is shown only, nothing of it is sent anywhere"
(`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:160-168`).

What is protected: what the person is shown and believes, and the one secret
a front end sends. From whom: any program of the person's account. Path: the
answer on `control.sock`. Trust boundary: from the person's account to what
only the signed `pledge serve` may say.

### What a false answerer gains

- **It cannot make the real pledge approve or sign.** It is not pledge; a
  release's pledge drops it as a peer of `control.sock`
  (`crates/p-ledge/SPEC.md:952-954`), so it cannot relay a command. What
  widens needs the person's yes in pledge's own dialog, then the key holder's
  touch (`crates/p-ledge/adr/control-sock-client-holds-no-decision.md:23-38`;
  `crates/p-ledge/doc/dialog-protocol.md:29-35`), neither of which it can
  draw for the real pledge.
- **It can show false state**: keys, programs, delegations, jobs, the status,
  the record with entries left out or made up. The SPEC already says the
  record "protects against forgetting, not against someone who controls the
  person's account" (`crates/p-ledge/SPEC.md:872`).
- **It can swallow what only takes away** (`programs.block`,
  `agents.withdraw`, `keys.retire`, `jobs.cancel`) and report success, while
  the real pledge goes on. The one stated mitigation it defeats: for an
  agent's copied key "the person withdraws the delegation in pledge, which
  stops signing for it at once" (`doc/approvals.md:328`). The delegation then
  lives to its end, within what it was issued for. It needs a copied agent
  key as well as a program on the account.
- **At `pledge setup` it gets the one-time code and writes the enrolment
  request.** The command line sends the bundle and the code
  (`crates/p-ledge/src/setup_client.rs:205-208`) and writes the reply's
  enrolment request into the file the person sends to the administrator
  (`:218-222`; `crates/p-ledge/doc/setup-on-a-mac.md:98`). With the code the
  answerer tags a request of keys of its own; the site takes them as the
  person's, since "that the keys are this person's is said by the tag
  alone" (`doc/approval-formats.md:724-731`) and whether they are in key
  hardware "rests on the pledge that held the code" (`:710-713`). That is an
  approval key, a delegation key, a connection key, a VPN certificate and a
  backup login of the person outside key hardware and outside every presence
  check: what the real pledge would never have made. The app sends no code
  as built; were it to run `setup`, the same holds for it.
- With `agents.start` it hands the command line an agent bundle of its own
  making, which the command line writes; a delegation it makes is not
  certified by the person's delegation key. What else such a bundle names was
  not read for this draft.

### What closes which path

The code is typed into the terminal the command line runs in, and from
nowhere else (`crates/p-ledge/SPEC.md:1036-1039`). A program of the person's
account that writes the shell's start files can run the person's next shell
under a terminal of its own and read what is typed there; that was not tried
on a Mac, it is how an interactive shell starts. So against a program of the
account the code is exposed at setup by the terminal, whatever the command
line checks on the socket. For the app, which is started from its installed
place and sends no code, what is left without the socket is a look-alike
window or menu bar item, which the person can see.

## Decision

### The options

| Option | What it protects | What it costs | What it leaves open |
|---|---|---|---|
| A. As built, the limit named in the SPEC and the app's page | nothing more | four sentences | all of the above |
| B. The front end reads the peer of `control.sock` (`LOCAL_PEERPID`) and checks pledge's requirement on that process | nothing sound. A peer read by process id is judged once, before the process can `exec` or hand on its descriptor (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:76`). Here a program binds, forks a child that accepts, and execs the signed `pledge` with a command that waits (`pledge setup` at a terminal nobody types into): the identifier is the command line's and serve's alike (`crates/p-ledge/SPEC.md:941-946`). Which process `LOCAL_PEERPID` names for a client on macOS was not read | a reading of the peer's signature in the app and the command line |
| C. XPC: pledge serves its front ends over a Mach service, each front end setting pledge's requirement on the connection, as preserve got | the answer on each message, whatever the directory or environment (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:96-104`) | the whole of `control.sock` for the front ends over XPC, events, jobs and record pages included, or `setup` alone over a service of its own; on the command line a second transport beside the socket the development form and the hand scripts keep | the code in the terminal (above); a look-alike app |
| D. A release's front end takes no `--socket-dir` and no environment for the socket directory | starting it with another directory | the hand scripts run the release's command line with `--socket-dir` and `--state-dir` against a directory of their own (`crates/p-ledge/doc/setup-on-a-mac.md:95-98`), and would lose that separation from the person's real pledge | removing the name and binding it in the person's own directory (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:48-49`) |

### The recommendation

Option A, for both front ends. B is not sound. C is sound for the socket and
its cost is the whole control protocol on a second transport, but what it
would protect most, the code at setup, stays exposed to the same program
through the terminal, at the same effort; what it protects for the app, the
person's view, the SPEC already leaves to whoever controls the account
(`crates/p-ledge/SPEC.md:872`). D costs the hand scripts their separation and
leaves the cheaper path. Unlike preserve's target, where XPC closed the one
path to files the account cannot reach
(`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:51-54`), here no
option closes what a program of the account reaches another way.

What A writes, once decided, in `crates/p-ledge/SPEC.md` section 7 under
`control.sock`, and on the page of pledge's app:

1. The command line and the app take whoever answers on `control.sock` for
   pledge; a program of the person's account can answer in its place. It can
   show them false state and swallow what only takes away (a block, a
   withdrawal, a retirement) while saying it was done; it cannot make pledge
   approve or sign. What pledge's own dialog and the key holder's prompt show
   is pledge's.
2. `pledge setup` sends the one-time code: a setup on an account that a
   program has taken over is that program's, by the socket or by the
   terminal, and the site takes its keys as the person's. A setup is as safe
   as the person's account at that moment.
3. A front end that is to send a secret other than the code at setup, or a
   command whose reply leaves the machine, is a question for the designer
   first.

### Whose decision

- Points 1 and 3 work out accepted records: the record's own limit
  (`crates/p-ledge/SPEC.md:872`), that what only takes away needs no more
  than the socket
  (`crates/p-ledge/adr/control-sock-client-holds-no-decision.md:39-41`), and
  "shown only" for preserve's app
  (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:166-168`).
- Point 2 accepts a risk at the site that no record accepts: an enrolment of
  keys outside key hardware under the person's name. That is a risk only the
  operator owns, as option C of the target record was
  (`doc/adr/preserve-asks-pledge-for-its-target-over-xpc.md:215-217`).

### Checks

Under A none: a named limit protects no property. Were C chosen:
`front_end_takes_answers_only_from_pledge`, tested on Linux against the model
of libxpc and by hand on a Mac within the session's
`backup_target_only_from_pledge`; were D chosen,
`release_front_end_ignores_the_callers_socket_dir`.

### On a Mac

Under A nothing is asked of the release candidate's session: what a program
of the person can do to a socket or a shell is the attacker's means, and a
run that shows it working protects nothing. Not tried on a Mac, and leaned on
by the reasoning: that a program of the person can remove and bind
`control.sock` in the default socket directory while pledge runs, and that a
shell's start files can put a terminal of their own around the person's
shell.

## Consequences

- With A, the app's piece builds on as the command line is; the SPEC and the
  app's page get the three points.
- With A, the operator accepts point 2 or names what setup should be instead;
  none of B, C or D gives it.
- The question is asked again if a front end gains a secret or a command whose
  reply leaves the machine (point 3).
