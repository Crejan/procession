# The VPN profiles on a Mac: the hand checks M1 to M8

*Runbook.*

A hand check for the owner, on a Mac, in a Terminal window of the logged-in
session (not over `ssh`), with the signed package of a release installed
([`package-on-a-mac.md`](package-on-a-mac.md)) and a site that has a VPN. It is the
list of hand checks M1 to M8 at the end of
[`vpn-profiles-on-a-mac`](../adr/vpn-profiles-on-a-mac.md), run as one script with
one record: a person is set up from a site bundle, enrolled by the administrator,
takes the VPN certificate, and the profile `pledge serve` writes is installed,
connected, replaced by one with a segment fewer, removed; then the script retires
all of it. It is **built, not run**: nothing of this page has run on a Mac.
Everything it says of macOS and of the gateway is read in Apple's and the
gateway's documentation, or expected, and the record is what shows it.

Of the property list, the PKCS#12 and the order of what pledge writes, the
tests of the crate are the check (`../SPEC.md`, section 7). What only a Mac
shows is in this page: whether `open` lists the profile and where, whether the
PKCS#12 with its password installs without a prompt, whether macOS trusts the
site's root for the VPN and refuses it before, whether the services connect, what
the gateway sees, what a replaced and a removed profile leave in the login
keychain, and whether a program of its own can export the identity unasked.

## What it needs

- **A site with a VPN and a throwaway person** in the members of two segments. The
  script calls them `A` and `B` after the certificate: `A` is the first it names.
  The person has a Mac, and no profile of the site installed.
- **A bundle and its one-time code** for that person, which the administrator makes
  and sends by other channels
  ([`../../../doc/a-persons-approval-keys.md`](../../../doc/a-persons-approval-keys.md),
  section 1), saved to Downloads. A **second bundle** for the same person, made
  before the run and saved there too, is for M5; without it M5 is not run. The
  second code is typed in step 23.
- **The administrator, during the run**, who enrols the person's request
  (`<person>-<site>.enrolment`, which step 11 names) and gives you the file
  `<person>-<site>.vpn` the signer made; for M5 first removes the person from the
  members of segment `B`, and then does the same for the second request. That is
  the site's side and is fundament's: its network page (`network.md` there), "A person's VPN
  certificate at enrolment". It sends nothing of the person's secret.
- **The gateway**, which this page sees through what the person reads there. The
  first site's (dai) is a Linux host with strongSwan, not the appliance, so each
  check that names what the gateway shows says it for both: strongSwan's
  `swanctl --list-sas` and the log of `charon` (`journalctl -u strongswan`), the
  appliance's VPN, IPsec, Status Overview and its IPsec log. The identities are
  `<login>@<segment>.<VPN domain>`, lower case.
- **For M6 only**: a certificate so short-lived that `pledge serve` renews it
  within the minutes given with `--renewal` (it renews at two thirds of the
  certificate's life, looking every five minutes). Where the site cannot issue one,
  M6 stays unrun, and the record says so.

The site's own first-VPN hand check is fundament's
("The first VPN of a site", in its network page) and is not copied here. The two
overlap by property: what this page shows on the person's Mac is the
profile pledge writes, not one made by hand.

| Hand check of the record | Steps | The property of fundament's first-VPN check it shares |
|---|---|---|
| M1 the profile is listed, installs with no password, the identity is in the login keychain | 17 | none: fundament made its profile by hand |
| M2 both services connect, each with its own local identifier, one certificate to one server | 14, 21, 22 | 1 (macOS sends the profile's local identifier) and 2 (the gateway selects the connection by it) |
| M3 the server is trusted with its root trusted for IPsec only, and refused before | 12, 16, 18, 19, 20 | none: fundament's setup trusts the site CA by hand |
| M4 the gateway accepts the proposal the profile names (X25519, AES-256-GCM, SHA2-256) | 21, 22 | 6 (the IKE proposals meet) |
| M5 a profile for a certificate with a segment fewer replaces the earlier one | 23, 24, 25 | none |
| M6 a renewed certificate in the keychain alone | 26, 27 | 5 (renews at the signer: the signer's side; this is the Mac's) |
| M7 removing the profile removes the identity | 29 | none |
| M8 exporting the identity by another program asks first | 28 | none |

The record of this run is for the commit the package was made for; where fundament's
properties 1, 2 and 6 are recorded in the site's decisions file from this run too,
say so there.

## The key exchange of the profile: V1 to V3

The profile names its key exchange (the draft record
[`vpn-key-exchange-hybrid-post-quantum`](../adr/vpn-key-exchange-hybrid-post-quantum.md)):
AES-256-GCM, SHA2-256 and group 31 (X25519) in the IKE SA and the child SAs, a lifetime of 1440
minutes, and no other proposal. Where the bundle's `vpn.key_exchange` is `hybrid` and the Mac runs
macOS 26 or later, the IKE SA's dictionary also holds `PostQuantumKeyExchangeMethods` `[36]`
(ML-KEM-768) and the payload `AllowPostQuantumKeyExchangeFallback` `0`: a responder that refuses
the hybrid leaves the VPN unconnected, and a forged refusal cannot take the Mac down to the
classical exchange. A bundle without the member says `classical`, as every bundle of before. On a Mac
before macOS 26 (or one whose version `sw_vers` does not give) a `hybrid` bundle writes the classical
profile, and `pledge vpn take` says why in its words.

**A profile made before this change keeps working until it is replaced:** macOS holds it as it is,
with no proposal named, and the responder keeps the classical proposal for it until a site removes it
(the record, "The responders' proposals", proposal 3). A person gets the new one with the next
certificate pledge takes, which writes the profile from the bundle's `vpn` that pledge keeps: the
renewal at 40 of 60 days, `pledge vpn take` of a new file, or a setup again from a new bundle (which
is also how a site that gains the hybrid reaches the person: the kept `vpn.key_exchange` changes only
by a setup again). Then `pledge vpn profile` hands it to System Settings, where it replaces the old
one.

What the run shows, on a Mac of macOS 26 or later, with the steps above (no second bundle and no
`--renewal` gives about 15 minutes; the hand check of M5 and M6 is not part of it):

| Check | Where | Shows |
|---|---|---|
| V1 | a bundle that says `classical` (or has no member) | step 14: group 31, `AES-256-GCM`, no post-quantum key in the profile; steps 21 and 22: the service connects and the gateway names `AES_GCM_16_256`, `PRF_HMAC_SHA2_256` and `CURVE_25519` for the IKE SA. This is also M4 for the new profile |
| V2 | a bundle that says `hybrid`, against a responder that takes ML-KEM | step 14: `36` first and fallback `0`; steps 21 and 22: the service connects and the gateway names `ML_KEM_768` as the additional key exchange |
| V3 | the profile of V2 against a responder without the hybrid | step 21: the service does not connect, and the gateway's log names no proposal chosen |

**What it cannot show yet:** no responder of a site takes ML-KEM (dai runs Debian 13's strongSwan
6.0.1, tum an OPNsense 26.1 appliance), so V2 and V3 wait for one, and only V1 can be run now. What
a Mac before macOS 26 does with a profile that holds `PostQuantumKeyExchangeMethods` is not shown
here at all: pledge writes none there. That group 31 and AES-256-GCM with SHA2-256 as the PRF
connect to the responder is a property of the responder's proposals (fundament's), so V1 needs a
responder that lists them. Nothing of this has run on a Mac.

## How to run it

One script runs the page and writes the record,
[`../mac/hand-test/vpn-run.sh`](../mac/hand-test/vpn-run.sh); this page says what each
step runs and shows. The steps that take `<person>-<site>.vpn` use the command a
person uses, `pledge vpn take FILE` (`../SPEC.md`, section 7). One small program of the
script's own remains, [`../mac/hand-test/chain-pem.pl`](../mac/hand-test/chain-pem.pl),
for what no command line of pledge's does: it prints the certificate pledge holds as PEM
(steps 26 and 27). It opens no socket. In Terminal of the logged-in session, on a
machine with nothing else asking for the keychain, from anywhere in the checkout
that is on the commit of the installed package's release:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/vpn-run.sh
```

With M6, waiting up to 60 minutes for the renewal:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/vpn-run.sh --renewal 60
```

If it stops, or says that something is left:

```sh
cd "$(git rev-parse --show-toplevel)"
sh crates/p-ledge/mac/hand-test/vpn-run.sh --undo
```

The script takes no value. The release is the tag `release-*` on the checkout's
commit, and it stops where tracked files differ from it. The bundle is the file
`*.pledge` in Downloads, and the second one for M5 another file there for the same
person and site; whom they are for, the site and the broker are what the bundle
says. The signer's files are the new files `*.vpn` in Downloads. Where there are
several of one, one question asks for its number; where there is none, it asks for
the file. Where the administrator cannot enrol you today, answer that question with
`none` or only return (a path that is no file is asked once more, then counts the same):
the run ends there as a stop, takes away what it made, and says that nothing is left at
the site. The session (`ci/hand-test/session.sh`) asks that before it starts anything, and
leaves this part not run, still owed, where the answer is no. **The one-time codes are no argument**: pledge asks for each at the
terminal and does not show it. The script prints, at each place where it needs
you, what to look at and what to do, and waits; the dialogs of macOS are yours.

**The dials are yours, and `scutil --nc` is not used.** On macOS 27.3 `scutil --nc list` lists no service
that a configuration profile installed, so the script neither starts nor stops a service nor asks one for
its status. In steps 18, 21, 22, 25 and 27 it names the service, you switch it on in System Settings, VPN,
and it reads `ifconfig` every 2 seconds, up to 120 seconds, for an interface `ipsecN` with an IPv4 address
(not link-local); the record keeps that interface and address. It asks you to switch the service off and waits
up to 60 seconds for the tunnel to end. A tunnel that is up before a dial (your own VPN) is to be switched off
first. Whether a profile is installed is read from `profiles list`, in steps 7, 17, 25 and 29.

The record goes to `~/procession-archives/hand-checks/`; the last line the script prints
is its path, to send back. It holds the person, the site, the identities, the
fingerprints, and what you typed. It holds no secret: the profile's password and the
key stay in the files of the state directory, which the script never prints, and the
second command of M8's row writes its file with a password that is no secret and
deletes it at once.

Where a step shows something else than it says, the script writes down the whole line
and goes on, unless the step says stop. A step marked **to see** has no known answer.

## The values and the state directory

```sh
PLEDGE=/usr/local/bin/pledge
HOLDER_ID=de.c-it-work.procession.pledge.holder
PEM=hand-test/chain-pem.pl
KEYCHAIN=$HOME/Library/Keychains/login.keychain-db
R=$(mktemp -d /tmp/pledge-vpn.XXXXXX)
mkdir -p $R/state $R/run
chmod 700 $R $R/state $R/run
```

The script runs this, in `crates/p-ledge/mac`; nobody types it. `$R` is the state
directory and the socket directory of this run: the person's own pledge is not
touched. In the rows, `$BUNDLE`, `$BUNDLE2`, `$FILE` and `$FILE2` are copies of the
two bundles and the signer's two files the script found, `$PERSON`, `$SITE` and
`$TAG` what it found, and `$SEGA` and `$SEGB` the segments the first certificate
names: `$SEGA` is the one the second certificate keeps and `$SEGB` the one it
leaves out. `$OLDHASH`, `$NEWHASH` and `$ROOTHASH` are read from what `openssl`
prints in steps 26, 27 and 34. `pledge setup` is run with
`PATH=/usr/bin:/bin:/usr/sbin:/sbin`, so that it does not find `claude` and does
not register `pact` with it.

**With `--app`** the same run shows pledge's app, the property `pledgeappvpn` of the hand session
(`ci/hand-test/session.sh`, about 15 minutes with M1): the installed `/Applications/pledge.app` is
started against this run's directories (step 37), takes the certificate file in the place of
`pledge vpn take` (step 38 for step 12) and retires the VPN key in the place of
`pledge keys retire vpn` (step 39 for step 31). Everything between is the same. The app is the
package's signed one, since a release's pledge lets in no other. The rows 37 to 39 stand where they
run, between 11 and 12 and between 30 and 31; a run without `--app` skips them, and one with it skips
12 and 31. What only this shows: that the open panel takes a real file, that macOS asks for the
root's trust while the app shows the call as running, that System Settings lists the profile, and
that the key holder's prompt names the retirement the app asked for.

## The steps

| | Command | What to see |
|---|---|---|
| 1 | `$PLEDGE --version` | `pledge ` and the version, then `(release` the tag, `built from` the commit's twelve characters. **Stop** if it is another release |
| 2 | `codesign --verify --strict --verbose=2 $PLEDGE` | `valid on disk` and `satisfies its Designated Requirement`. **Stop** if not |
| 3 | `launchctl print gui/$(id -u)/$HOLDER_ID.asking` | `program =` and the path of the program inside the holder bundle in `/usr/local/libexec/pledge`. **Stop** at `Could not find service`: the installer loads the service only for the person logged in at the console; log out and in again |
| 4 | `launchctl print gui/$(id -u)/$HOLDER_ID.automatic` | as step 3 |
| 5 | `cp $BUNDLE $R/bundle.pledge; chmod 600 $R/bundle.pledge`, and with a second bundle `mkdir $R/second; chmod 700 $R/second; cp $BUNDLE2 $R/second/bundle.pledge; chmod 600 $R/second/bundle.pledge` | no output: the bundles are copied, so that each request is written beside its copy (the second in a directory of its own, so that it does not meet the first's file) and the Downloads folder stays as it is |
| 6 | `$PLEDGE serve --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with no terminal to ask at: what it asks it asks in its window. Expect `pledge: use these directories with every command:`, `pledge: the keys are held by the key holder built into this release, and a presence check is its prompt.`, then `pledge: serving. SSH agent socket:`. **Stop** if it does not say that it serves |
| 7 | `security find-identity`, then `profiles list` | **To see**: the identities of the login keychain before the run: the script counts them, and every later count is against this one. **Stop** if a line of `profiles list` names `pledge.vpn.$SITE`, the identifier of the profile pledge writes for the site: installing this run's profile replaces the person's own with that identifier, so remove the profile `$SITE VPN` in System Settings first. **Stop** too if `profiles list` does not end with status 0: whether a profile would be replaced is then not known, and nothing is taken or installed. The record keeps the lines that name the identifier and no other profile. `scutil --nc list` is not used anywhere in this run: on macOS 27.3 it lists no service of a configuration profile |
| 8 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | `person: not set`: nothing is set up in this directory |
| 9 | `env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/bundle.pledge --state-dir $R/state --socket-dir $R/run` | the script runs it in the background, with the terminal as its input. Before that it says what to look at. The command prints `One-time code (it is not shown):`: type the code, then return. Then a window named `pledge` opens, which pledge closes by itself after 60 seconds. Its title is `set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection, and the VPN key`, with `, and preserve's backup key` behind it for a bundle with a backup. Its labels are `site, person, broker, TLS root, approvals CA, SSH CA, VPN client CA`, then `, preserve's backup key logs in as, backup host key` for one with a backup. Its buttons are `Go on to the touch` and `Decline`. While it is up the script asks two things, one at a time: the title (answered without a click anywhere) and the labels. After two `y` it says to press `Go on to the touch`, after anything else `Decline`, and nothing is made. An answer that arrives after the window ended is a difference. After the press the key holder's own prompt comes (touch, or the login password), which names `set up pledge for $PERSON at the site $SITE: make the keys confirmed, automatic, delegation and connection`, and after the setup the script asks whether it came. Nothing is asked on the terminal of `pledge serve`: no `Allow? [y/N]`. The command then says `pledge is set up for $PERSON at the site $SITE.`, `Send this file to the administrator: $R/$PERSON-$SITE.enrolment` (**this run sends it**) and `To register pact with Claude Code, run:`. **To see**: the fingerprints of the bundle's anchors, which the script reads from the bundle: **compare them with what the administrator published**, which no script can. **Stop** if the setup does not end with status 0 or does not say this |
| 10 | `ls -l $R/$PERSON-$SITE.enrolment` | one file, mode `-rw-------`: public keys and the signing request over the VPN key; no secret |
| 11 | `mkdir $R/in; chmod 700 $R/in; cp $FILE $R/in/$PERSON-$SITE.vpn; chmod 600 $R/in/$PERSON-$SITE.vpn` | the script names the request file; give it to the administrator, who enrols it for two segments and returns `<person>-<site>.vpn`. Save that file to Downloads and press return: the script takes the one there that is newer than the request (and asks for the file where there is none; `none` or return there ends the run, as above) and copies it. No output |
| 37 | `open -n /Applications/pledge.app --args --socket-dir $R/run` | with `--app` only, in the place of nothing: pledge's installed app (the app of the package, which a release's pledge lets in) is started against this run's pledge and not the person's own. No output. The script asks you to open its window and choose Keys, and whether the row `VPN` says `Waiting for the VPN certificate from an administrator.` and has a button `Take certificate file...` (the request went with the enrolment, which step 11 has sent). **Stop** if the app does not run |
| 38 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run`, then `security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q`, then `cp $R/state/vpn/tls-root.pem $R/tls-root.pem` | with `--app`, in the place of step 12: you press `Take certificate file...` in the app and choose the file the script names (in the open panel: Command-Shift-G, type the path, return, Open). The row shows the call as running while macOS may ask for your login password to trust the site's root for the VPN: **Cancel** it, as in step 12 (the window is not held, and pledge's answer closes the call). Then the script reads pledge's status: a line `vpn: $SITE: profile written` with two identities, from which it takes `$SEGA` and `$SEGB`; the root's trust is read as in step 16 (exit 0: the script asks whether you allowed a dialog, as step 12 does, and M3's refusal is not shown). The script asks you whether the row now says `Certificate until` a date and that the profile is written, with a button `Open profile`, and no sentence of pledge's own (no path, no command). **Stop** if the status shows no profile |
| 12 | `$PLEDGE vpn take $R/in/$PERSON-$SITE.vpn --state-dir $R/state --socket-dir $R/run` | pledge takes the certificate and writes the profile; the command ends with status 0 and prints what was taken, one `name: value` to a line, and what you are told, each line after `pledge: `. Expect `profile: written`, two lines of `identity: $PERSON@`, a segment's name and the VPN domain (the script takes the two segments from them, in the certificate's order, as `$SEGA` and `$SEGB`), and `waits in System Settings` among the words you are told. macOS may now ask for your login password to trust the site's root for the VPN: **Cancel** it, and the command says `trusted: no` (M3's refusal is then shown). With `trusted: yes` the script asks you whether you allowed a dialog just now, and says that M3's refusal is not shown. Then `cp $R/state/vpn/tls-root.pem $R/tls-root.pem`, kept for step 34. **Stop** if the command does not end with status 0 or writes no profile |
| 13 | `ls -l $R/state/vpn/$SITE.mobileconfig`, then `plutil -lint $R/state/vpn/$SITE.mobileconfig` | the profile, mode `-rw-------`, and `: OK`. M1's first condition |
| 14 | `plutil -extract PayloadIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig` and, of the profile's two VPN payloads, `plutil -extract PayloadContent.1.IKEv2.LocalIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.2.IKEv2.LocalIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.RemoteIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.2.IKEv2.RemoteIdentifier raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.RemoteAddress raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.2.IKEv2.RemoteAddress raw -o - $R/state/vpn/$SITE.mobileconfig`, and the identity's UUID with the one each service names: `plutil -extract PayloadContent.0.PayloadUUID raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.PayloadCertificateUUID raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.2.IKEv2.PayloadCertificateUUID raw -o - $R/state/vpn/$SITE.mobileconfig`, and the key exchange the profile asks for: `plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.DiffieHellmanGroup raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.ChildSecurityAssociationParameters.DiffieHellmanGroup raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.EncryptionAlgorithm raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.ChildSecurityAssociationParameters.PostQuantumKeyExchangeMethods raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.PostQuantumKeyExchangeMethods raw -o - $R/state/vpn/$SITE.mobileconfig`, `plutil -extract PayloadContent.1.IKEv2.IKESecurityAssociationParameters.PostQuantumKeyExchangeMethods.0 raw -o - $R/state/vpn/$SITE.mobileconfig` and `plutil -extract PayloadContent.1.IKEv2.AllowPostQuantumKeyExchangeFallback raw -o - $R/state/vpn/$SITE.mobileconfig` | the first prints `pledge.vpn.$SITE`. The two local identifiers are `$PERSON@$SEGA.` and `$PERSON@$SEGB.` and the VPN domain (one each), the two remote identifiers and the two addresses are equal (one server), and the three UUIDs are one (one identity for both services: M2's "one certificate to one server"). The IKE group and the child group are `31` (X25519), the cipher `AES-256-GCM`, and the child SAs name no post-quantum key exchange (the IKE SA's covers them). Where the bundle says `hybrid` and the Mac is macOS 26 or later, the IKE SA's `PostQuantumKeyExchangeMethods` holds `36` (ML-KEM-768) first and the fallback is `0`; in every other case both extracts fail, the profile names no post-quantum key exchange (V1, and a Mac before macOS 26 with a `hybrid` bundle). **To see**: the server's name, for the gateway. Nothing of the identity's password or contents is read |
| 15 | `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | a line `vpn: $SITE: profile written` with the time, the certificate's start and the two identities, and a line `vpn: renewal at` and when the certificate ends |
| 16 | `security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q` | exit non-zero: before the trust is given macOS does not trust the site's root for IPsec (M3). Exit 0 with `trusted: true` above: **to see** that this part is not shown |
| 17 | `profiles list`, then `security find-identity` | M1: System Settings lists the profile `$SITE VPN` (pledge opened it; the places on macOS 13 to 15 are in the words pledge printed in step 12). The script says to watch for one thing, whether a password is asked, and waits while you install it. Then it asks whether none was asked (**M1 expects none**; on macOS 27.3 one was asked on 2026-12-22) and which panes you went through. Then a line of `profiles list` names `pledge.vpn.$SITE`, the script asks whether System Settings, VPN, lists the services `"$SITE $SEGA"` and `"$SITE $SEGB"`, and the login keychain holds one identity more than in step 7 (the key and the person's certificate) |
| 18 | you switch `"$SITE $SEGA"` on in System Settings, VPN, and the script reads `ifconfig` | M3, before the trust: no tunnel comes up. The script first needs none up (a tunnel of your own: switch it off), asks you to switch the service on and to go on once System Settings shows that it failed, and reads for 10 seconds more. A tunnel is an interface `ipsecN` with an IPv4 address that is not link-local; the record keeps `ipsecN` and the address and nothing else of what `ifconfig` prints. **To see**: what System Settings says of the refusal (you type it). Then you switch the service off and the script waits up to 60 seconds for the tunnel to end. With the root trusted at step 12: not run |
| 19 | `$PLEDGE vpn profile --state-dir $R/state --socket-dir $R/run` | M3, giving the trust: macOS asks for the login password to trust the root for the VPN; **allow** it. The words do not say `not trusted yet`. With the root trusted at step 12: not run |
| 20 | `security verify-cert -c $R/state/vpn/tls-root.pem -l -p IPSec -q` | exit 0: the root is trusted for IPsec. If this run gave the trust, step 34 takes it away |
| 21 | you switch `"$SITE $SEGA"` on in System Settings, VPN, and the script reads `ifconfig` | M2 and M4: the script reads every 2 seconds, for up to 120 seconds, for a tunnel (as step 18 says); the record keeps its interface and address. On the gateway the script asks for what you read: the **remote identity** of the session, which has to be that of `$SEGA` (`$PERSON@$SEGA.` and the VPN domain), **to see** the name of the connection it stands on (swanctl: the connection before `ESTABLISHED`; the appliance: `IKEv2` and the segment) and the algorithms of the IKE SA, which the script asks you to type and expects to name `AES_GCM_16_256`, `PRF_HMAC_SHA2_256` and `CURVE_25519` (M4 and V1: the profile names AES-256-GCM, SHA2-256 and group 31, and the gateway holds that proposal). Where the bundle says `hybrid` on macOS 26 or later it also asks whether the gateway names `ML_KEM_768` as the additional key exchange (V2). Then you switch the service off and the script waits up to 60 seconds for the tunnel to end. No tunnel in 120 seconds: the gateway's log names the proposals it holds and macOS sent |
| 22 | you switch `"$SITE $SEGB"` on in System Settings, VPN, and the script reads `ifconfig` | as step 21 for `$SEGB`: the remote identity is that of `$SEGB`: the one certificate sends the identity of the profile's second service |
| 23 | `env PATH=/usr/bin:/bin:/usr/sbin:/sbin $PLEDGE setup $R/second/bundle.pledge --state-dir $R/state --socket-dir $R/run` | M5, with a second bundle: setup again, in the background like step 9. Type the second one-time code. The window, as in step 9: its title is `name the four existing keys of $PERSON to the site $SITE again: confirmed, automatic, delegation and connection; none is made; the VPN request is over the VPN key there is`, its labels are `site, person, broker, TLS root, approvals CA, SSH CA, VPN client CA, confirmed key, automatic key, delegation key, connection key`, then `, preserve's backup key logs in as, backup host key, backup key` for a bundle with a backup. The same two questions and the same press. The holder's prompt names `name the four existing keys of $PERSON to the site $SITE again: confirmed, automatic, delegation and connection; none is made`. The command says `already, and the request names the four keys there are.` and `Send this file to the administrator, who enrols you again: $R/second/$PERSON-$SITE.enrolment`. No key is made, and the VPN key is the one there is. Without a second bundle: not run |
| 24 | `mkdir $R/in2; chmod 700 $R/in2; cp $FILE2 $R/in2/$PERSON-$SITE.vpn; chmod 600 $R/in2/$PERSON-$SITE.vpn`, then `$PLEDGE vpn take $R/in2/$PERSON-$SITE.vpn --state-dir $R/state --socket-dir $R/run`, then `plutil -extract PayloadContent raw -o - $R/state/vpn/$SITE.mobileconfig` | the administrator has removed the person from `$SEGB` and enrolled the second request: its file names `$SEGA` alone, and starts later than the first. Save it to Downloads: the script takes the new one there, then pledge takes it: status 0, `profile: written`, `identity: $PERSON@$SEGA.` and no identity of `$SEGB`. The new profile holds two payloads: the identity and one VPN service (the command prints `2`). Without a second bundle: not run |
| 25 | `profiles list`, `security find-identity`, then you switch `"$SITE $SEGA"` on in System Settings, VPN, and the script reads `ifconfig` | M5: install the new profile, which replaces the earlier one (the script waits). A line of `profiles list` names `pledge.vpn.$SITE`; the script asks whether System Settings, VPN, lists `"$SITE $SEGA"` and no service of `$SEGB`; the login keychain holds one identity more than in step 7 (one identity for the key, not two); the service of `$SEGA` connects (a tunnel comes up as in step 21, then you switch it off). Without a second bundle: not run |
| 26 | `perl $PEM $R/state/vpn/certificate.json > $R/held.pem`, `openssl x509 -in $R/held.pem -noout -fingerprint -sha1`, then every 30 seconds `$PLEDGE status --state-dir $R/state --socket-dir $R/run` | M6, with `--renewal`: `pledge serve` renews the certificate it holds at two thirds of its life; the status line says `renewed, and waits for you to install it`, and the terminal of `pledge serve` that the renewed profile waits. A certificate that is not renewed in the minutes given: M6 is not shown. Without `--renewal`: not run |
| 27 | `perl $PEM $R/state/vpn/certificate.json > $R/renewed.pem`, `openssl x509 -in $R/renewed.pem -noout -fingerprint -sha1`, `security delete-certificate -Z $OLDHASH $KEYCHAIN`, `security import $R/renewed.pem -k $KEYCHAIN`, then you switch `"$SITE $SEGA"` on in System Settings, VPN, and the script reads `ifconfig` | M6: the renewed certificate is added to the keychain alone, with no new profile, and the old one is taken out first, since the service would otherwise connect with it and show nothing (the key stays). **Recorded for later**: whether the service connects with the renewed certificate alone says whether pledge need write a profile after a renewal; pledge writes it whatever the answer is. Not run where step 26 saw no renewal |
| 28 | `security export -k $KEYCHAIN -t identities -f pkcs12 -P deny-everything -o $R/export.p12`, then `rm -f $R/export.p12` | M8: macOS asks, naming the key, whether `security` may export it. The script says first what to watch for (whether a prompt comes before the command ends, and which key it names) and waits. **Deny every prompt**: nothing is to leave the keychain; the command exports every identity of the keychain it is let to (the person's others too), so the file is deleted at once. **To see**: whether the command wrote a file, and its exit status, which the script writes down itself. Then it asks, one at a time: that a prompt came before the command ended, that you denied every one, and which key it named. A command that exports with no prompt at all is a differ |
| 29 | `security find-identity`, `profiles list`, and where M6 left a certificate `security delete-identity -Z $NEWHASH $KEYCHAIN` | M7: remove the profile `$SITE VPN` in System Settings (the script waits). The login keychain holds the identities of step 7 again, and no line of `profiles list` names `pledge.vpn.$SITE`. Where M6 imported the renewed certificate, the identity of that import may remain and is taken out here: **to see** |
| 30 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run`, then for each key that is this run's own, one after the other, `$PLEDGE keys retire $FINGERPRINT --state-dir $R/state --socket-dir $R/run` | **To see** the keys the holder lists that are not this run's (`not-own`): the person's own pledge's, never touched. For each retire the script says what the prompt must name, `retire the key` and the fingerprint, `(it is deleted)`; the key holder asks a touch or the password with that prompt. Then no output and exit 0. Four keys are retired, five for a bundle with a backup |
| 39 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | with `--app`, in the place of step 31: in the app, the menu `More` of the row `VPN`, `Retire VPN key...`, `Retire` in the alert that comes first, then the key holder's prompt, which names `retire the VPN key for the site $SITE (it is deleted)`; give it only if it names that. The script waits until the key file is gone, and the list shows no `vpn` line. It asks whether the row now says that the key is retired, that the profile `$SITE VPN` is removed in System Settings and to ask an administrator for a new setup, and ends the app. The certificate stays good at the gateway until it ends or the site revokes it: **tell the administrator to revoke it** |
| 31 | `$PLEDGE keys retire vpn --state-dir $R/state --socket-dir $R/run` | the key holder's prompt names `retire the VPN key for the site $SITE (it is deleted)`; then `the VPN key is deleted` and `in System Settings` (the profile is removed already) and that an administrator is to be told. The certificate stays good at the gateway until it ends or the site revokes it: **tell the administrator to revoke it** |
| 32 | `$PLEDGE keys list --state-dir $R/state --socket-dir $R/run` | no key of this run is listed and no `vpn` line |
| 33 | `ls -A $R/state/vpn` | no output (the directory stays, empty) or `No such file or directory`. Any file named is something pledge kept for the VPN key and left, and the run stops with the directory kept |
| 34 | `security remove-trusted-cert $R/tls-root.pem`, `openssl x509 -in $R/tls-root.pem -noout -fingerprint -sha1`, then `security delete-certificate -Z $ROOTHASH $KEYCHAIN` | only where this run gave the trust (step 12 or 19): the trust for IPsec is taken away and the site's root certificate, which `add-trusted-cert` put into the login keychain, is deleted. Where the root was trusted before the run: nothing is touched |
| 35 | `sleep 2; pgrep -fl pledge-key-holder` (any holder of the account, the package's included, not only this run's) | the script has ended `pledge serve` first. Then no line: a holder ends when the last connection to it ends. **To see**: any line left; with the package installed its launch agent's `pledge serve` holds both holders' connections, so the two lines of `asking` and `automatic` are that one's |
| 36 | `rm -r $R` | no output |

## What it leaves

A Mac as it was, and a record. The keychain has no key of this run: the four are
retired in step 30, the VPN key's file is deleted in step 31, the profile is
removed by you in step 29, and the trust the run gave is taken away in step 34. A
run that stops after step 5 retires what it made, ends its `pledge serve`, takes
away the trust it gave and removes `$R` itself (it starts `pledge serve` again for
this, and the key holder asks for each key); `--undo` does the
same for a run that could not, and says `STILL THERE` where something is left: a key,
or the profile `$SITE VPN`, which only you remove in System Settings. A key that
is left is never taken away by hand in the keychain: `--undo` again.

What the run cannot take back is at the site: the person is enrolled, with a
certificate that stays good until it ends or the administrator revokes it, and the
membership of segment `B` was changed for M5. Both are the administrator's to
undo.

## What this page does not show

- **That the site's side holds**: that the gateway selects the connection by the
  identity (fundament's properties 1 and 2 beyond what the person reads), that a
  revoked person's tunnel ends (4), and that the signer renews as step-ca does
  (5): fundament's first-VPN check shows those at the site. M6 here is the Mac's
  half, after a renewal.
- **A second Mac**, or a person of one segment: the profile with one VPN payload
  is the one step 25 installs.
- **Everything about the window.** The run asks about its title and labels. The
  values below the labels, the sentence about the touch, the buttons' places and
  what each button does are the window's own run
  ([`dialog-for-a-mac.md`](dialog-for-a-mac.md), "The window with pledge's own
  code, one run").
