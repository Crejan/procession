---
id: vpn-profiles-on-a-mac
title: How pledge writes a person's VPN profiles on a Mac, and where the VPN key lies there
date: 2026-12-06
status: proposed
---

# How pledge writes a person's VPN profiles on a Mac, and where the VPN key lies there

## Context

fundament's record `vpn-segment-group-is-asked-at-issuance`, accepted on
2026-12-06 with its Q1 (a), gives a person one VPN certificate with one
identity per segment that admits them, `<login>@<segment>.vpn.<base domain>`.
The gateway has one IKEv2 connection per segment and selects it by the
identity the device sends. So a person of two segments needs two VPN profiles
on their Mac, each sending one identity as its local identifier, both using
the one certificate and the one key. That record leaves the profiles to the
approval tools.

Decided before: pledge makes the VPN key (none of the four approval keys);
the signing request travels in the enrolment request; 60 days, renewal at 40
at the signer with the certificate itself; after a full expiry the person
enrols again. What a profile holds and when pledge adds or removes one is in
`doc/approval-formats.md`, section 14. What is not decided is how a profile
gets onto the Mac and where the key lies, and the two cannot be chosen apart:
a Mac profile uses an identity (key and certificate) that macOS can reach.

The operator tested two IKEv2 profiles to one server on macOS (word of
2026-12-06; not with the per-segment names). What follows of macOS is read in
Apple's documentation and not run, unless it says otherwise.

## Decision

Proposed; nothing is decided by this draft.

### Options

**A. One configuration profile per site, written by pledge.** A
`.mobileconfig` with one IKEv2 VPN payload per identity (server, remote and
local identifier, authentication by certificate) and the identity as a
PKCS#12 payload of the same profile, which all VPN payloads name. The person
opens the file and installs it in System Settings; a profile with the same
identifier replaces the earlier one, so a segment left out is gone with it.

- Costs: the VPN key is a software key. pledge makes it, writes it into the
  PKCS#12 (its password asked by macOS at installation, or written in the
  file), and macOS puts it in the login keychain, where it can be exported.
  pledge keeps its own copy to renew with. Each new profile is one approval by
  the person in System Settings: at enrolment, at each change of segments, and
  after each renewal unless macOS takes a renewed certificate beside the same
  key without a new profile (the hand check of renewal).
- Protects: the person types no field; a wrong local identifier cannot be
  made by hand; removal is a property of the replaced profile.

**B. The identity in the keychain, the profiles made by hand.** pledge puts
key and certificate into the login keychain and prints, per identity, what to
enter in System Settings (VPN, IKEv2: server, remote ID, local ID,
authentication by certificate, the certificate). The person makes one VPN
service per segment.

- Costs: a hand step per segment and per change; a mistake connects nowhere
  (the gateway refuses an identity not in the certificate, so it fails
  closed) but costs the person's time. pledge renews by replacing the
  certificate in the keychain; where macOS does not take it, the person picks
  the certificate again in every service every 40 days. pledge needs the
  keychain to renew with a key it may not read.
- Protects: the key can be made in the keychain and need not pass through a
  file.

**C. The Personal VPN API of NetworkExtension, from an app signed with the
project's Developer ID.** Rejected: by Apple's documentation an app has one
personal VPN configuration (`NEVPNManager.shared()`), so a person of two
segments cannot have two profiles from it; the app would also need an
entitlement the project's signed programs do not have. Not run on a Mac.

### Recommendation

A. It is the only option in which pledge writes the profiles, as fundament's
record asks of the approval tools, and the only one where a change of
segments needs one approval and no typing. Its price is a software key that
the person's account can export: it opens the person's segments only, for at
most 60 days, and revocation ends it at the gateway; the four approval keys
stay with their holder.

### Question for the operator

How do the profiles and the VPN key reach the Mac? Options: (A) a
configuration profile per site, the key in a PKCS#12 payload; (B) the
identity in the keychain and one VPN service per segment by hand; (C) the
Personal VPN API, rejected above. Recommendation: A. Consequence of A: the VPN
key is a software key, exportable from the login keychain, and each new
profile is one approval in System Settings. Of B: a hand step per segment and
change, and a renewal that may need the person in every service. Blocked:
where the VPN key lies with a key holder (A needs its bytes for the PKCS#12
payload, B keeps it in the keychain), the profile part of pledge's VPN work
and the renewal; not the format of the VPN certificate, the VPN key with keys
in files and its signing request, and the command that takes the file.

## Consequences

Under either option the format stays as `doc/approval-formats.md`, section
14, has it; what changes is how pledge writes a profile and what it asks of
the person.

### Not verified

No Mac was run for this draft. Open until tried on the chosen option: that
macOS sends the profile's local identifier as its identity; that a profile's
VPN payloads take the identity from its PKCS#12 payload (A); that a renewed
certificate over the same key is used without a new profile; that two
profiles with one certificate to one server both connect; that replacing a
configuration profile removes the VPN payload it no longer has (A).
