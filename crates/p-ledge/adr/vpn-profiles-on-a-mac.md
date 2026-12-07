---
id: vpn-profiles-on-a-mac
title: On a Mac pledge writes one configuration profile per site, with the VPN key as its PKCS#12 payload, and keeps the VPN key in its own file under every form of keys
date: 2026-12-06
status: accepted
---

# On a Mac pledge writes one configuration profile per site, with the VPN key as its PKCS#12 payload, and keeps the VPN key in its own file under every form of keys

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
`doc/approval-formats.md`, section 14. With keys in files the VPN key is
built: made in pledge's own process, kept as PKCS#8 in `vpn/key.pk8`
(`../SPEC.md`, section 2). What was open is how a profile gets onto the Mac
and where the key lies there, and the two cannot be chosen apart: a Mac
profile uses an identity (key and certificate) that macOS can reach.

The operator tested two IKEv2 profiles to one server on macOS (word of
2026-12-06; not with the per-segment names). What follows of macOS is read in
Apple's documentation and not run, unless it says otherwise.

### The options that were weighed

**A. One configuration profile per site, written by pledge.** A
`.mobileconfig` with one IKEv2 VPN payload per identity (server, remote and
local identifier, authentication by certificate) and the identity as a
PKCS#12 payload of the same profile, which all VPN payloads name. The person
opens the file and installs it in System Settings; a profile with the same
identifier replaces the earlier one, so a segment left out is gone with it.

- Costs: the VPN key is a software key. pledge makes it, writes it into the
  PKCS#12, and macOS puts it in the login keychain, where it can be exported.
  pledge keeps its own copy to renew with. Each new profile is one approval by
  the person in System Settings: at enrolment, at each change of segments, and
  after each renewal unless macOS takes a renewed certificate beside the same
  key without a new profile (hand check M6 below).
- Protects: the person types no field; a wrong local identifier cannot be
  made by hand; removal is a property of the replaced profile.

**B. The identity in the keychain, the profiles made by hand.** pledge puts
key and certificate into the login keychain and prints, per identity, what to
enter in System Settings. The person makes one VPN service per segment.

- Costs: a hand step per segment and per change; a mistake connects nowhere
  (the gateway refuses an identity not in the certificate) but costs the
  person's time. A renewal may need the person in every service every 40 days.
- Protects: the key can be made in the keychain and need not pass through a
  file.

**C. The Personal VPN API of NetworkExtension.** Rejected: by Apple's
documentation an app has one personal VPN configuration
(`NEVPNManager.shared()`), so a person of two segments cannot have two
profiles from it; the app would also need an entitlement the project's signed
programs do not have. Not run on a Mac.

## Decision

Decided on 2026-12-06 by the mayor, under the operator's rule of that day
("Whatever works out a decision already made, follows from the model or the
code, or has the one answer a competent admin would give, you decide, and you
name the choice in one line of your report, where the operator can object"):
**option A**, one configuration profile per site written by pledge, the
identity as a PKCS#12 payload. The mayor reported the price to the operator:
the VPN key is a software key, exportable from the login keychain.

The rest of this section works A out; each choice says why.

### Where the VPN key lies

**In `vpn/key.pk8` of pledge's state directory under every form of keys**:
with keys in files as built, and also where `config.json` names `key_holder`
or `key_holder_service`. pledge makes it in its own process, as built; the key
holder is never asked to make, keep or hand out the VPN key.

- Why: under A pledge needs the key's bytes each time it writes a profile
  (enrolment, change of segments, renewal) and for the renewal's TLS sign-in
  at the signer, so a key the keychain or the Secure Enclave keeps and does
  not hand out cannot serve. The other place weighed was the holder's data
  protection keychain, as bytes in an item of its access group that the
  holder hands to pledge on request. It would keep the key from a program of
  the account that reads pledge's directory, but it costs the holder a call
  that hands out a private key, which none of its calls does
  (`../doc/holder-protocol.md`), and it leaves the two other copies A makes
  anyway: the profile file while it lies there, and the login keychain.
- Protection: the file's, 0600 in a directory of mode 0700, the person's
  alone: any program running as the person reads it without a prompt, as it
  reads the four keys with keys in files. The copy macOS keeps in the login
  keychain is behind the keychain's access list: a program that did not
  import it is expected to be asked about before it exports it (not run).
  So on a Mac the VPN key is as safe as the file.
- What a copy opens: the person's segments, until the site revokes the
  certificate. Not only for the certificate's 60 days: the renewal at the
  signer is made with the certificate and its key (section 14), so whoever
  holds a copy of both renews as pledge does. The draft of this record said "for
  at most 60 days"; that was wrong and is not repeated here.

### What setup and the `.vpn` command do with a key holder

- **`pledge setup`** with `key_holder` or `key_holder_service` does what it
  does with keys in files for a bundle with `vpn` (`../SPEC.md`, section 7,
  points 2 to 8, and "Setting pledge up again"): it makes the VPN key where it
  holds none, puts its request into the enrolment request and writes the key
  after the record entry. The refusal `not-built` for a bundle with `vpn`
  beside a key holder goes. The presence check of point 3 already names the
  VPN key; the holder's own check is asked about the four keys only, as now.
- **The command that takes `<person>-<site>.vpn`** (P3) does the same under
  every form of keys: it checks the certificate, keeps it and its start, and
  on a Mac writes the profile below. On a platform other than macOS it keeps
  the certificate and answers that profiles are written on a Mac only
  (`not-built` for the profile).

### The profile (P4)

pledge serve writes one `.mobileconfig` per site, an XML property list,
unsigned. Unsigned is enough: what the person installs is what pledge wrote
in their own directory, and a signature would need a key no one holds;
System Settings shows such a profile as not verified, and the command says
that this is expected.

| Payload | Keys and values |
|---|---|
| the profile | `PayloadType` `Configuration`, `PayloadVersion` 1, `PayloadScope` `User`, `PayloadIdentifier` `pledge.vpn.<site>`, `PayloadUUID` a new version 4 UUID at each write, `PayloadDisplayName` `<site> VPN`, `PayloadDescription` `Written by pledge for <person> at <site>.`, `PayloadRemovalDisallowed` false |
| the identity | `PayloadType` `com.apple.security.pkcs12`, `PayloadVersion` 1, `PayloadIdentifier` `pledge.vpn.<site>.identity`, `PayloadUUID` a new version 4 UUID at each write, `PayloadDisplayName` `<site> VPN identity`, `PayloadCertificateFileName` `<person>-<site>.p12`, `Password` (below), `PayloadContent` the PKCS#12 |
| one per identity, in the order of the certificate's names | `PayloadType` `com.apple.vpn.managed`, `PayloadVersion` 1, `PayloadIdentifier` `pledge.vpn.<site>.segment.<segment>`, `PayloadUUID` a new version 4 UUID at each write, `PayloadDisplayName` and `UserDefinedName` `<site> <segment>`, `VPNType` `IKEv2`, and `IKEv2`: `RemoteAddress` `vpn.server`, `RemoteIdentifier` `vpn.remote_id`, `LocalIdentifier` the identity, `AuthenticationMethod` `Certificate`, `CertificateType` `ECDSA256`, `PayloadCertificateUUID` the identity payload's `PayloadUUID`, `ExtendedAuthEnabled` 0 |

- **Identifiers.** The profile's identifier is the site's, so a new write
  replaces the profile of the same site and no other. A segment's payload
  sits under `.segment.`, so no segment's label can take the identity's
  identifier. pledge touches no profile with another identifier.
- **No proposals.** The VPN payloads name no `IKESecurityAssociationParameters`
  or `ChildSecurityAssociationParameters`: macOS's defaults go, and the
  gateway accepts them (hand check M4). Where it does not, the proposals are
  fundament's to name, and the bundle would carry them: not decided here.
- **The server's name** is checked against `RemoteIdentifier`, which is what
  Apple's documentation says macOS does where `ServerCertificateCommonName`
  is not set; it is not set.
- **The PKCS#12.** The VPN key and the person's certificate as one identity,
  and the intermediate of the chain beside them, so the client can send it.
  Encrypted with `pbeWithSHAAnd3-KeyTripleDES-CBC` for both bags and a SHA-1
  MAC, 2048 iterations: the form every macOS imports. Its weakness costs
  nothing, because the password stands in the same file (next point); the
  newer form (PBES2 with AES-256) is known not to be read by some macOS
  versions, and a failed import would cost the person a broken install.
- **The password is written in the file** (`Password`), 32 characters of
  `[A-Za-z0-9]` from the system's random source, new at each write. Why:
  the file lies beside `vpn/key.pk8` with the same protection, so a password
  shown to the person would protect nothing that the file mode does not, and
  typing it would be the one field A lets the person avoid. The password is
  never printed.
- **No root certificate payload.** `tls_root` is not put into the profile:
  a root payload would make the person's account trust the site's TLS root
  for every TLS connection, not only the VPN's. See "The server's
  certificate" below.
- **Where.** `vpn/<site>.mobileconfig` in the state directory, 0600, written
  atomically and synced, replaced whole at each write. It holds the key, so
  it lies only where the key already lies, and it stays there, so the person
  can install it again. The record gets an event `vpn-profile-written` with
  the identities it names.
- **What the person is told.** The command that takes the `.vpn` file (and
  `pledge vpn profile`, below) runs `/usr/bin/open` with the file's absolute
  path, without a shell, and prints: the profile `<site> VPN` waits in System
  Settings; open it there and install it (the place on the operator's macOS
  is recorded by hand check M1 and named in the words); it shows as not
  verified, which is expected; it replaces the site's earlier profile. Where
  `open` fails, it prints the path and says to double-click the file.
- **What a replaced profile removes.** Installing a profile with the same
  `PayloadIdentifier` removes the earlier one and everything it installed:
  its VPN services, so the service of a segment the new certificate no longer
  names is gone, and its identity, so the login keychain keeps the new
  profile's identity only. This is section 14's removal "after the new
  certificate is in place": pledge writes only a profile with the certificate
  it took. pledge cannot see whether the person installed it; `pledge status`
  says when the profile was last written and for which certificate start.

### The server's certificate

Section 14 checks the server's certificate under `tls_root`. macOS checks an
IKEv2 server against the trust settings of the account. pledge gives
`tls_root` trust for the IPsec policy only: the command that writes the
profile checks with `security verify-cert` under the IPsec policy whether
`tls_root` is trusted already and, where it is not, runs `security
add-trusted-cert -r trustRoot -p IPSec -k` the login keychain with `tls_root`
written to `vpn/tls-root.pem`; macOS asks the person to allow that. It
changes nothing for any other policy. Where hand check M3 shows that macOS
does not connect with that trust, the next step widens the account's trust
in the site's TLS root to every TLS connection: that is not built, and goes
back to the mayor as a decision.

### Renewal (P5)

- pledge renews at 40 of 60 days as section 14 says, with `vpn/key.pk8` and
  the certificate it holds. The answer passes points 2 to 6.
- After each certificate it takes, renewal included, pledge writes the
  site's profile again, as at enrolment. This works whatever hand check M6
  shows; M6 only says whether the write after a renewal can later be left
  out.
- A renewal happens in `pledge serve` with no command of the person's, so
  pledge cannot open the file itself: its terminal says that a renewed
  profile waits, `pledge status` shows it, and `pledge vpn profile` opens the
  file as the `.vpn` command does. The person has the 20 days to the old
  certificate's end; a profile not installed by then leaves the VPN down,
  not pledge's certificate, which it goes on renewing.

### What ends a VPN key

- **An expiry ends no key.** A renewal keeps the key (section 14); after a
  full expiry, a setup again sends its request over the key pledge holds, as
  built.
- **A setup again keeps it.** It is for the person and site `config.json`
  names, as built.
- **A first setup takes none.** A first setup where a VPN key is there,
  whether or not the bundle has `vpn`, is refused (`already-exists`) and the
  words name the VPN key and how to retire it. Why: a first setup can be for
  another person or site (`config.json` moved away), and a key kept across it
  would carry one person's VPN identity into another's request; and pledge
  deletes no key by itself (section 7, "What a failure leaves"). A bundle
  without `vpn` is refused too, since a later setup again for a site that
  adds a VPN would use the key there.
- **Retiring the four keys does not retire it.** Retiring is per key, and a
  key of the four is retired for reasons that are not the VPN's. The first
  setup after them asks for it, above.
- **`pledge keys retire vpn`** retires it, while `pledge serve` runs, under
  the lock that every key is made and retired under, after one presence
  check that names the site and says that the VPN key is deleted (ADR
  `presence-for-acts-without-a-signature`). It deletes `vpn/key.pk8`, the
  certificate pledge keeps for it and its start, and the profile file;
  records `vpn-key-retired`; and tells the person to remove the profile
  `<site> VPN` in System Settings, which removes the key's copy in the login
  keychain (hand check M7), and to tell an administrator, since the
  certificate stays good at the gateway until it expires or the site revokes
  it. The IPsec trust in `tls_root` stays. `pledge keys list` shows the VPN
  key as one line `vpn`, with whether a certificate is held and until when.

### The pieces to build, in order

1. **P4, the profile**, as above: the `.mobileconfig` written by `pledge
   serve` after the `.vpn` command's certificate is in place, the PKCS#12,
   `open` and the words, the IPsec trust in `tls_root`, `vpn-profile-written`,
   and `pledge status`'s line. Waits on P3.
2. **The VPN key with a key holder**, as "What setup and the `.vpn` command
   do with a key holder" says: the `not-built` refusals go. Can be built
   beside 1.
3. **What ends a VPN key**: the refusal of a first setup, `pledge keys
   retire vpn`, `vpn-key-retired`, the line of `pledge keys list`. Can be
   built beside 1.
4. **P5, the renewal**, with the profile written after it and `pledge vpn
   profile`. Waits on 1, and on fundament's answer to the anchor of the
   signer's TLS certificate (section 14).
5. **The hand checks below**, on the commit that lands 1 to 4, run by the
   operator from a page the builder of 4 writes with complete commands.

## Consequences

The format stays as `doc/approval-formats.md`, section 14, has it. pledge's
`SPEC.md` gains, as each piece is built: in section 2 the VPN key's place
under every form of keys and its retiring; in section 7 the first setup's
refusal and the profile; in section 6 the events `vpn-profile-written` and
`vpn-key-retired`.

### The hand checks only a Mac shows

On the operator's Mac, with a site that has a VPN and a person of two
segments; each with what it shows:

- **M1.** `open` on the file in pledge's state directory lists the profile
  in System Settings (record where), installation asks for no password, and
  the identity lies in the login keychain afterwards.
- **M2.** Both VPN services, `<site> <segment>`, connect; the gateway's log
  shows each one's local identifier as the identity sent, with one
  certificate to one server.
- **M3.** The server is trusted with `tls_root` trusted for IPsec only, and
  refused before that trust is given.
- **M4.** The gateway accepts macOS's default proposals.
- **M5.** A profile written for a certificate with one segment fewer
  replaces the earlier one: the left-out service is gone, the other connects,
  and the login keychain holds one identity for the key.
- **M6.** A renewed certificate added to the login keychain alone, without
  a new profile: does the service connect with it? Recorded for later only.
- **M7.** Removing the profile in System Settings removes the identity from
  the login keychain.
- **M8.** Exporting the identity from the login keychain by another program
  (`security export`) asks the person first.

### Not verified

No Mac was run for this record. Everything in M1 to M8 is read in Apple's
documentation or expected, not seen.

## Corrections

- 2026-12-07: under "The server's certificate", the call that gives the trust
  named the policy `ipsec`. `security` compares a policy's name byte for byte
  and names this one `IPSec`; on macOS 27.2.1 it refused the call with its
  usage text, so no trust was given. The check before it, `verify-cert`, takes
  the same name, and also `-l`, without which it fails a CA's certificate.
  Both are read in Apple's published source of `security` and its manual page;
  the corrected calls have not run on a Mac. The decision is unchanged.
