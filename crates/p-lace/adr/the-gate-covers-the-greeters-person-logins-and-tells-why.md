---
id: the-gate-covers-the-greeters-person-logins-and-tells-why
title: The gate covers every greeter service that logs a person in, and a person it refuses there is told why
date: 2026-12-11
status: accepted
---
# The gate covers every greeter service that logs a person in, and a person it refuses there is told why

## Context

Under `enforce` the host's gate refuses a login in the account phase of the
PAM services named in `pam_services` (SPEC 8.2). The default names `sshd`
and `gdm-password` (SPEC 12). A builder read the sources of pam, openssh,
gdm3 and gnome-shell as Debian trixie and Ubuntu 26.04 ship them; no real
GDM login was run. What was found:

1. A person refused at GDM's greeter is told nothing. `pam_exec` sends the
   gate's line as an info message, and GNOME Shell drops queued info of a
   service when GDM sends its own error ("authentication didn't work").
   Over ssh the person is told.
2. A greeter login by fingerprint, by smart card, or through Ubuntu's
   `gdm-authd` (where authd is installed) uses its own PAM service, which
   the default does not name, so it passes the gate.
3. GDM ignores the account result of a reauthentication, so the gate
   refuses nothing at a screen unlock.
4. The console `login` is not gated.

What is decided and stays as it is:

- The gate is installed into the named PAM service files only, never into
  a common stack, and the console is the way in when everything else is
  wrong (SPEC 8.2, since the first form of the SPEC).
- The gate only adds a denial on top of the host's own PAM stack; place can
  let nobody in (SPEC 5.5).
- A reservation is a fact others can see; telling logged-in users when a
  reservation starts is planned for later (SPEC, Phases). A session that
  already runs is not ended, and a screen unlock belongs to such a session.
  Point 3 is therefore within what the product promises, not a gap.
- The first form of the SPEC said the gate refuses "the reason printed".

This record decides two things the SPEC leaves open: which services the
default names on a host with a greeter (point 2), and what reaches a person
the greeter refuses (point 1).

### Options for the default services

**A. Keep `sshd` and `gdm-password`.** Costs: on a host with a fingerprint
reader, a smart card reader or authd, the same greeter lets a person in by
another service while the password field refuses them; a site has to know
the service names to close it. Protects: nothing changes.

**B. A fixed list of the greeter services that log a person in:**
`gdm-password`, `gdm-fingerprint`, `gdm-smartcard` and `gdm-authd`, besides
`sshd`. `place host install` already skips a named service that has no
file and reports it, so one list serves both distributions and hosts
without the readers. Costs: the exact file names must be read from the
gdm3 packages of both releases when this is built; where a service file is
a symbolic link (an alternative), install's write by rename would replace
the link with a file, so install must write through the link or skip it
with a report. Protects: the default covers the greeter, which is what
naming `gdm-password` meant.

**C. Find the `gdm-*` services by a pattern.** Costs: a pattern also
catches the greeter's own session service (upstream gdm ships one for the
greeter account, `gdm-launch-environment`) and automatic login; gating the
first refuses the greeter account while the host is reserved and leaves
the host without a login screen. A pattern that needs exclusions is a
fixed list in disguise, and a new service of a later gdm would be gated
without anyone deciding it.

### Options for what a person refused at the greeter is told

**(a) Stock modules, in the greeter services only.** The gate's line in
`gdm-*` files becomes three lines:

```
account [success=2 default=ignore] pam_exec.so quiet /usr/bin/place host gate
account requisite pam_nologin.so file=/run/place/refused
account requisite pam_deny.so
```

`sshd` keeps its single line with `stdout`. How the stack behaves (from
pam_nologin(8) of pam 1.7.0-5):

- The gate exits 0 (free, root, let in, exempt, stale or missing copy):
  both lines are skipped, the rest of the stack runs as today.
- The gate refuses, or `pam_exec` cannot run it: `pam_nologin` runs. With
  the text file present and an account that is not uid 0 it returns
  `PAM_AUTH_ERR` and sends the file as an error message; `requisite` ends
  the stack: refused, with the text. With the file missing it returns
  `PAM_IGNORE` and `pam_deny` refuses: refused, silent as today.
- `pam_nologin` lets uid 0 through (with the text as info), and `pam_deny`
  then refuses. The gate already lets `root` through by name, so only a
  uid-0 account of another name gets here: the root exemption changes who
  is told, never who is refused. `pam_deny` makes the refusal independent
  of the text file.
- The gate's line carries no `stdout` in these files: the info message is
  dropped by GNOME Shell anyway and would show twice where it is kept.

The text must come from the copy the gate decided on. Written by the sync
it would be a second file with its own lag, and `claim` and `unclaim`
write the reservation file without it (SPEC 8.1), so a refused person
could read a former holder's name. The gate therefore writes
`/run/place/refused` itself (a temp file in the same directory, rename)
just before it exits non-zero. Two refusals at the same moment write the
same resource's text; the later one stands. The file is read by
`pam_nologin` only. Whoever can write `/run/place` can already write the
notice (SPEC 5.5), so the text adds no trust.

Costs: a three-line stack in the greeter services and a file the gate
writes as root. Protects: no new code in a privileged process; the person
reads who holds the host instead of a wrong-password message.

**(b) An own PAM module** that sends the gate's text as an error message.
Costs: new code inside gdm's and sshd's privileged processes; a fault in
it is a fault in that process, against SPEC 5.5's promise that the gate
only adds a denial. Protects: a single line in each service file.

**(c) The greeter stays silent**, as SPEC 8.2 now records. Costs: a refused
person reads "authentication didn't work", believes the password wrong and
tries again or asks for help; against the first SPEC's "the reason
printed". Protects: nothing to build.

## Decision

Decided by the mayor on 2026-12-11, as working out the earlier decisions that
the default gates the greeter and that a refused person is told why (the
operator can object): the default `pam_services` is `sshd` plus the greeter
services that log a person in (B); in those services the gate is followed by
`pam_nologin` with a text the gate writes and by `pam_deny` (a).

### Why

B and (a). B because naming `gdm-password` was meant to gate the greeter,
and a second way in at the same screen empties that. (a) because it tells
the person with stock modules only, keeps the refusal independent of the
text, and keeps privileged code where it is. Neither is a condition of a
release candidate: the gate refuses on the services named, as the SPEC
states, and the SPEC's import example puts `enforce` on a realtime host and
`warn` on a workstation (SPEC 4).

Confirmed in the sources before (a) was built (Debian trixie: pam 1.7.0-5,
gnome-shell 48.7-0+deb13u2, gdm3 48.0-2, from the signed archive): GDM's
worker sends a PAM error message as `problem` and, when the account phase
fails, its own "Sorry, that didn't work" as a second `problem`; GNOME Shell
keeps a queued message of the same type (it drops only those of a lower
type, the info messages) and shows the earlier one first. `pam_nologin`
sends the file as `PAM_ERROR_MSG` in the account phase for an account that
is not uid 0 and returns `PAM_IGNORE` for uid 0 and with the file missing.

## Consequences

- SPEC 8.2 states the promise in one sentence: under `enforce`, while the
  host's copy is fresh, a new login through a service in `pam_services` by
  an account that is not root, not let in by the reservation and in no
  exempt group is refused; a session that already runs, its screen unlock,
  the console and every service not named are outside the gate.
- SPEC 8.2 names the greeter services and the three-line stack; SPEC 12
  the new default.
- Whatever is chosen, SPEC 8.2 names what passes the default, so a site
  with readers or authd knows it.
- Not read, and outside this record until a site asks: remote desktops
  that authenticate by their own PAM service (DCV, xrdp, GNOME Remote
  Desktop).
