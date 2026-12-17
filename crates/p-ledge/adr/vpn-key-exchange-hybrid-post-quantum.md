---
id: vpn-key-exchange-hybrid-post-quantum
title: The VPN's IKEv2 key exchange is hybrid with ML-KEM-768 where client and responder take it, and otherwise X25519; strongSwan's default set goes
date: 2026-12-17
status: proposed
---

# The VPN's IKEv2 key exchange is hybrid with ML-KEM-768 where client and responder take it, and otherwise X25519; strongSwan's default set goes

## Context

The operator's direction of 2026-12-09: the VPN's key exchange gets a
hybrid post-quantum exchange wherever the clients take it, and the classical
group is no weaker than now and preferably elliptic. Traffic recorded today
can be opened later by whoever breaks its key exchange; a hybrid exchange
(a classical group plus ML-KEM, RFC 9370) holds while either half holds.

This record concerns two repositories. fundament renders the responders;
procession's pledge writes the profile on a Mac. In procession it concerns
p-ledge only, so it lies here. It decides what each side offers; the build
in fundament is fundament's.

Each statement below is marked: **measured** (run or read from a package
here), **read** (a vendor's page or source, with the date 2026-12-17 of
reading), **source** (a repository at `agent/main`: fundament `4a2f620e`,
procession `0d7519d`), or **assumed**. What is said of RFC 7296, RFC 9370
and WireGuard's protocol is from their published texts as known, not
re-read for this record.

### What the responders offer now

- **The Linux responder** (`fundament.network.ikev2_responder`, strongSwan
  with swanctl) offers IKE `aes256-sha256-modp2048,default` and ESP
  `aes256-sha256-modp2048-modpnone,default` (source: fundament
  `collections/ansible_collections/fundament/network/roles/ikev2_responder/defaults/main.yml:6-7`,
  `templates/swanctl.conf.j2:12` and `:37`; `doc/network.md:1180-1188`).
  The first proposal is what strongSwan's page says macOS offers without a
  profile naming any.
- **The `default` tail is the real floor.** strongSwan's default IKE and ESP
  sets held 3DES and SHA-1 until 6.2.0, which removed them (read: strongSwan
  `NEWS`, 6.2.0, github.com/strongswan/strongswan). So a responder on 6.0.x
  admits today, through `default`, ciphers weaker than its first proposal.
  Which key exchange groups `default` holds in 6.0.1 is not verified.
- **The appliance** (`opnsense_converge`, area `ipsec`) sets no proposals:
  the connection and its child carry OPNsense's `default` (source: fundament
  `doc/network.md:918-924`; read: OPNsense core `Swanctl.xml`, default
  `default` for `proposals` and `esp_proposals`, on `master` and
  `stable/26.1`).
- **The profile pledge writes names no proposal**, so macOS sends its own
  defaults (source: `crates/p-ledge/adr/vpn-profiles-on-a-mac.md:143-146`).
  Apple's defaults for an IKEv2 payload: `AES-256`, `SHA2-256`,
  `DiffieHellmanGroup` 14 (MODP 2048) (read: Apple,
  `device-management/mdm/profiles/com.apple.vpn.managed.yaml`, branch
  `release`). That M4 holds (the gateway accepts them) is not yet recorded on
  a Mac.

### What the sites run

| Site | Responder | Where it stands | ML-KEM |
|---|---|---|---|
| dai | the hub, Linux, `ikev2_responder` | `os: debian-13-proxmox` (source: dai `main/hosts/hub.yml:7`) | **no**: Debian 13's strongSwan is 6.0.1-6+deb13u9 with OpenSSL 3.5. Its `libstrongswan` knows the names `ML_KEM_768` and `mlkem768`, but its only crypto plugin that could provide them, `openssl`, holds no ML-KEM code, and no `ml`, `botan` or `wolfssl` plugin is in any of the four library packages (measured: the packages' contents, `strings` of `libstrongswan-openssl.so`). This fits strongSwan's `NEWS`: in 6.0.0 the openssl plugin provides ML-KEM "only via AWS-LC"; "ML-KEM is supported via OpenSSL 3.5+" from 6.0.2 (read). Not run as a daemon |
| tum | the appliance, OPNsense (`os: freebsd-15`; 26.1 per the comment in tum `lab/hosts/opnsense.yml:64`) | OPNsense 26.1.x ships strongSwan 6.0.4 to 6.0.7 and OpenSSL 3.0.x (read: OPNsense release notes `CE_26.1.html`, 26.1.4, 26.1.7, 26.1.10) | **no**: OpenSSL 3.0 has no ML-KEM, and the proposal list of `stable/26.1` names none (read: OPNsense core, `stable/26.1`, `IPsecProposalField.php`). OPNsense's `master` offers hybrid entries in its fixed list, among them `aes256gcm16-sha256-x25519-ke1_mlkem768` (DH 31 and ML-KEM-768) and ML-KEM-1024 variants, never ML-KEM alone (read: OPNsense core `master`, `IPsecProposalField.php`, `postQuantumCiphers()`). Which release first ships that is not verified |

So no responder of a site takes a hybrid exchange today.

Other distributions, for a Linux responder or client (read:
packages.debian.org and packages.ubuntu.com, 2026-12-17): Debian 13
`trixie` 6.0.1, no `trixie-backports`; Debian `forky` 6.2.0; Ubuntu 24.04
5.9.13 (before RFC 9370 was built, so no additional key exchange at all);
Ubuntu 26.04 6.0.4 (that its OpenSSL is 3.5 or later is not verified).

### What the clients take

- **macOS** takes a hybrid exchange from macOS 26.0: the IKEv2 payload's
  `IKESecurityAssociationParameters` and `ChildSecurityAssociationParameters`
  have `PostQuantumKeyExchangeMethods`, an array of up to seven integers for
  ADDKE1 to ADDKE7 of RFC 9370, values 0, 36 and 37; and the payload has
  `AllowPostQuantumKeyExchangeFallback`, 0 or 1, default 0: with 0 the VPN
  does not connect where the server refuses the post-quantum exchange; the
  key is ignored without `PostQuantumKeyExchangeMethods` (read: Apple, same
  file). 36 is ML-KEM-768 and 37 ML-KEM-1024, 31 is Curve25519 (read: IANA,
  IKEv2 Transform Type 4). `DiffieHellmanGroup` takes 1, 2, 5, 14 to 21, 31
  and 32; `EncryptionAlgorithm` takes `AES-256-GCM`; `IntegrityAlgorithm`
  `SHA2-256` (read: Apple, same file). macOS sends one proposal only, so it
  must match one the server holds (read: strongSwan, "Apple IKEv2 profile").
- **The Macs that run pledge**: pledge's apps state macOS 13 or later
  (source: `mac/apps/README.md:61`). The operator's Mac runs macOS 27.2.1,
  build 26B131 (source: `crates/p-ledge/SPEC.md:1629`). What a Mac before
  macOS 26 does with a profile that holds `PostQuantumKeyExchangeMethods` is
  not read: **assumed** that it ignores an unknown key, which is why the
  record does not rely on it (below).
- **Linux clients**: neither project makes one. fundament renders no
  client (searched: `network-manager-strongswan`, `charon-nm` and "VPN
  client" in fundament `agent/main`; not found), and pledge writes a profile
  on a Mac only (source: `crates/p-ledge/adr/vpn-profiles-on-a-mac.md:119-123`).
  A person's own Linux client takes what its distribution's strongSwan
  takes (above): on Debian 13 and Ubuntu 24.04 no hybrid, with
  NetworkManager's plugin (`network-manager-strongswan` 1.6.2 on Debian 13,
  measured: `apt-cache policy`) as with swanctl, since both run the same
  library. That `charon-nm` takes a `ke1_` proposal in NetworkManager's
  proposal field is assumed, not read.

### The key exchange carries over to the child SAs

The first child SA's keys come from the IKE SA's `SK_d`, and with RFC 9370
`SK_d` derives from every key exchange of the IKE SA; a rekey of a child SA
without PFS takes its keys from `SK_d` too, and a rekey of the IKE SA feeds
the old `SK_d` into the new one. So the ESP traffic of an IKE SA made with a
hybrid exchange is covered by the hybrid without a `ke1_` in the ESP
proposals (RFC 7296, sections 2.17 and 2.18; RFC 9370, section 2.2).
That strongSwan accepts a `ke1_` in an ESP proposal is not read.

### A downgrade

IKE_SA_INIT is not authenticated when it is sent, but each side's AUTH
signs the IKE_SA_INIT message it sent, so a proposal stripped on the way is
found at AUTH and the exchange fails (RFC 7296, section 2.15). What
AUTH does not cover is an answer `NO_PROPOSAL_CHOSEN` forged towards the
Mac: a Mac with `AllowPostQuantumKeyExchangeFallback` 1 then tries again
without the hybrid, and the attacker records a classical exchange. With 0
it does not connect.

### The other tunnels

The WireGuard star and the node tunnel are WireGuard: its handshake is
X25519 only and negotiates nothing, and its one post-quantum measure is a
pre-shared symmetric key per pair of peers (WireGuard's protocol, the
optional pre-shared key). That is a secret per pair that someone
makes, places and rotates, not a proposal: it belongs to a record of its
own in fundament, not to this one.

### The options

#### Q1. What a client that cannot take the hybrid gets

**A. Hybrid preferred, the classical X25519 exchange accepted; a site may
state that it requires the hybrid.** The responder lists the hybrid first and
the classical X25519 proposal after it; a site's model word refuses the
classical one where the site wants that.

- Costs: a client that takes no hybrid (a Mac before macOS 26, a Linux
  client on Debian 13 or Ubuntu 24.04) has traffic that a future break of
  X25519 opens. That is a risk the site accepts by not stating the word.
- Protects: every client of today connects; a Mac on macOS 26 or later gets
  the hybrid as soon as its responder takes it.

**B. Hybrid required everywhere.**

- Costs: today no site connects at all (no responder takes it); later every
  Mac before macOS 26 and every Linux client on Debian 13 or Ubuntu 24.04
  is shut out.
- Protects: no recorded traffic of any person relies on a classical group
  alone.

**C. Hybrid preferred, no site word.** As A without the word.

- Costs: a site that wants to refuse classical clients cannot.
- Protects: one model word fewer.

#### Q2. The Linux responder on Debian 13 (dai)

**A. Wait for Debian.** The responder offers the classical X25519 exchange
now (below) and the hybrid from the strongSwan release that provides it
(Debian 14, or a `trixie-backports` package if one comes).

- Costs: dai's persons' traffic stays classical (X25519) until then: likely
  until Debian 14, mid 2027 by Debian's usual cycle (assumed).
- Protects: the hub runs Debian's signed packages only, with Debian's
  security support.

**B. Build strongSwan 6.0.2 or later ourselves** (for example Ubuntu
26.04's 6.0.4 sources rebuilt for Debian 13), as a package of the project.

- Costs: a build, a signing and a release of ours; every strongSwan
  security fix becomes our work, on the host that is dai's VPN gateway.
- Protects: the hybrid on dai as soon as fundament's and pledge's parts are
  built.

#### Q3. How pledge learns whether the site's responder takes the hybrid

**A. A field in the site bundle**, `vpn.key_exchange`, which fundament
writes from the model; pledge writes the hybrid into the profile only where
it says so and the Mac runs macOS 26 or later, with
`AllowPostQuantumKeyExchangeFallback` 0.

- Costs: a format change of the bundle (`doc/approval-formats.md`, section
  10). The bundle reaches pledge at setup, so a responder that gains the
  hybrid later reaches a person's profile only at their next setup again.
  A responder that loses it (a rollback) leaves those Macs without a VPN
  until the bundle says so again: a loud failure, not a silent downgrade.
- Protects: no fallback, so a forged `NO_PROPOSAL_CHOSEN` cannot take a
  Mac down to the classical exchange.

**B. No field; pledge always writes the hybrid on macOS 26 or later, with
the fallback at 1.**

- Costs: an attacker on the path who forges one notify gets a classical
  exchange to record, without anyone seeing it.
- Protects: no format change; a responder that gains the hybrid serves it
  to every profile written since.

## Decision

Not decided: this is the designer's recommendation, for the mayor and,
for Q1 and Q2, the operator. Q1 **A**, Q2 **A**, Q3 **A**, and the rest as
follows.

### The responders' proposals

In this order, in strongSwan's syntax; the appliance takes the same entries
from OPNsense's fixed list where its release offers them:

| | IKE | Who sends it |
|---|---|---|
| 1, hybrid | `aes256gcm16-prfsha256-x25519-ke1_mlkem768` | a Mac on macOS 26 or later with the new profile; a strongSwan client of 6.0.2 or later configured so. Only on a responder that takes ML-KEM |
| 2, classical | `aes256gcm16-prfsha256-x25519` | a Mac before macOS 26 with the new profile; a client without ML-KEM. Left out where the site requires the hybrid |
| 3, now | `aes256-sha256-modp2048` | a Mac with a profile of today, until every person has installed one written after this record (below) |

ESP: `aes256gcm16-x25519-modpnone`, then `aes256-sha256-modpnone` for the
profiles of today. No `ke1_` in ESP: the hybrid of the IKE SA covers its
child SAs (Context). **No `default`** in either list: it is the floor of
today (3DES and SHA-1 on 6.0.x), and what the responder admits is then
written in fundament, not in strongSwan's release.

Why these choices, each the mayor's to confirm:

- **X25519 (group 31)** as the classical half: elliptic, as the direction
  prefers; Apple takes 31; OPNsense pairs its hybrid entries with it;
  strongSwan's openssl plugin provides it. Stronger than MODP 2048 (about
  128 against about 112 bits).
- **ML-KEM-768**, not 1024: the pairing TLS uses (X25519MLKEM768) and
  OPNsense's first entry; 1024 makes the IKE_INTERMEDIATE messages larger
  for a margin no one has asked for.
- **AES-256-GCM** with a SHA-256 PRF in place of CBC with HMAC: OPNsense's
  hybrid entries are GCM, and one suite for both responders keeps one
  profile for every site. Whether macOS takes `AES-256-GCM` with
  `SHA2-256` as its PRF in the IKE SA is read, not run (hand check V2).
- **Proposal 3 stays** until a later change removes it, at a site, once
  pledge with this record has run there for one certificate period (60
  days) and the responder's log shows no session with `MODP_2048` in that
  time. Keeping it is "no weaker than now"; removing it is stronger.

Where the responder's strongSwan cannot provide ML-KEM (Debian 13's 6.0.1,
OPNsense 26.1), proposal 1 is left out and the bundle says
`classical`. fundament's model states per OS (and per appliance release)
whether the responder takes ML-KEM; the build says how.

### The site's word

A word of the VPN in fundament's model, `required` or `preferred`
(default `preferred`): with `required` proposals 2 and 3 are left out, and
the load refuses `required` on a responder that cannot take ML-KEM. Its name
and place are fundament's.

### The profile on a Mac

Each VPN payload's `IKEv2` gains `IKESecurityAssociationParameters`:
`EncryptionAlgorithm` `AES-256-GCM`, `IntegrityAlgorithm` `SHA2-256`,
`DiffieHellmanGroup` 31, `LifeTimeInMinutes` 1440; and
`ChildSecurityAssociationParameters` the same. Where the bundle's
`vpn.key_exchange` is `hybrid` and the Mac runs macOS 26 or later (pledge
reads the version on the Mac it runs on), the IKE dictionary also gets
`PostQuantumKeyExchangeMethods` `[36]` (the child one none, as ESP above),
and the payload gets `AllowPostQuantumKeyExchangeFallback` 0. A Mac that is updated to
macOS 26 gets the hybrid with the next profile pledge writes (renewal,
change of segments, setup again). This replaces the point "No proposals" of
`vpn-profiles-on-a-mac` once it is accepted.

### The pieces to build, in order

1. **fundament, the Linux responder**: the proposals above in place of the
   defaults of today, `default` gone; proposal 1 only where the host's OS
   takes ML-KEM (none in the catalogue today). A guest test renders the
   configuration and connects a strongSwan initiator to it (classical on
   Debian 13).
2. **fundament, the appliance**: `opnsense_converge` sets the proposals 2
   and 3 (and 1 from a release that offers it), from OPNsense's list. Whether
   26.1's list holds `aes256gcm16-sha256-x25519` is not verified; the build
   reads it.
3. **fundament, the model and the bundle**: the site's word, the refusal
   of `required` on a responder without ML-KEM, and `vpn.key_exchange`
   (`hybrid` or `classical`) in the bundle.
4. **procession, the format**: `vpn.key_exchange` in
   `doc/approval-formats.md`, section 10, read by `site_bundle.rs`; absent
   reads as `classical`, so a bundle of today stays good.
5. **procession, the profile**: the dictionaries above, the macOS version
   read, and a line in the profile's words when the hybrid is not written
   and why (`classical at the site`, `macOS before 26`).
6. **The hand check below.** The hybrid part waits on a responder that
   takes ML-KEM (Q2, or an appliance release).
7. **Later, per site**: proposal 3 removed, as above.

1 to 3 land before 5 reaches a person: a profile that names group 31 needs
a responder that lists it.

### Decided by the mayor, 2026-12-17

As working out the operator's direction of 2026-12-09, and so that the operator can object: **Q1 A**
(hybrid preferred, classical X25519 accepted, a site may state `required`), **Q2 A** (no strongSwan
build of our own; a responder that cannot take ML-KEM stays on X25519), **Q3 A** (`vpn.key_exchange` in
the bundle, fallback 0, no silent downgrade). The record stays proposed. The field's form is in
`doc/approval-formats.md`, section 10: `"classical"` or `"hybrid"`, left out meaning `classical`, any other
value refusing the whole bundle.

## Consequences

The responders admit only suites fundament writes down. A Mac with a
profile written after this record needs a responder with proposal 2 (or
1); a Mac with a profile of today needs proposal 3 until its person installs
a new one. No site gets the hybrid exchange before its responder runs a
strongSwan that provides ML-KEM: dai not on Debian 13's packages, tum not
on OPNsense 26.1.

### The hand check only a Mac shows

On the operator's Mac (macOS 26 or later), after pieces 1 to 5, each with
what it shows; about 15 minutes with the steps of
`crates/p-ledge/doc/vpn-on-a-mac.md` around it:

- **V1.** With a bundle that says `classical`: the profile names group 31
  and no `PostQuantumKeyExchangeMethods`; the service connects, and the
  gateway (`swanctl --list-sas`) names `AES_GCM_16_256`, `PRF_HMAC_SHA2_256`
  and `CURVE_25519` for the IKE SA. This is also M4 for the new profile.
- **V2.** With a bundle that says `hybrid`, against a responder that takes
  ML-KEM: the profile names `PostQuantumKeyExchangeMethods` `[36]` and the
  fallback 0; the service connects, and the gateway names `ML_KEM_768` as
  the additional key exchange of the IKE SA.
- **V3.** The same profile against a responder without proposal 1: the
  service does not connect, and the gateway's log names no proposal chosen.

V2 and V3 wait on a responder that takes ML-KEM. What a Mac before macOS 26
does with the profile of a `hybrid` bundle is not shown by any check here:
pledge writes no post-quantum key there.

### Not verified

No responder, Mac or Linux client was run for this record. Debian 13's
strongSwan was measured by its packages' contents, not run. Everything of
macOS, OPNsense and Ubuntu is read in the vendor's pages and source on
2026-12-17.
