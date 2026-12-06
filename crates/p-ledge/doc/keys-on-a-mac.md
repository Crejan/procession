# pledge on a Mac: where the keys are, and what protects them

*Explanation.*

The keys are kept by the key holder
([`holder-for-a-mac.md`](holder-for-a-mac.md); the ADR
[`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md)),
a `launchd` service in two processes, one for the keys that ask and one for
the others. It is **built, not shown**: it has not run on a Mac. What this
text says of the data protection keychain and of XPC rests on the spike and the
experiment on the operator's Mac of 2026-12-04, with other programs than this
build (the experiment's steps are E1 to E13 of that ADR). What hand checks of
the enclave already showed is marked (shown, with the check's number); what the
earlier build's first signed run showed is marked (seen 2026-12-01). Wherever
the keychain or the enclave is touched below, "pledge" is that key holder: no
other part of pledge touches either.

It complements `../SPEC.md` section 2 (which keys there are) and
`../../../doc/approvals.md` section 4 (the threat model of the whole system). It
covers only the person's machine.

## 1. The short version

- A private key is made inside the Secure Enclave and is never outside it.
- The enclave keeps no keys. It returns a **handle**: the private key,
  encrypted with a secret only this Mac's enclave has. Whoever presents the
  handle to this enclave gets a signature, under the rule the key was made
  with. The enclave does not ask which program presents it (shown: 3a, 3c).
- So the handle is what must be guarded. pledge keeps each handle as an item
  of the data protection keychain, in an access group of its key holder: the
  system lets in a program that the team's identity signed with that group
  among its entitlements and with a profile that authorizes it, and no other.
  A handle is never in a file, a log or a program's output.
- The group keeps another program from reading, changing, deleting and adding
  an item (E7). The key holder also keeps one secret of its own beside the
  handles, and every item it makes for a key carries a tag made with that
  secret. An item without a good tag is no key: it is not listed and never
  used.
- Three keys ask for the person at every signature (Touch ID or the login
  password). Three sign without asking; for those, the group and the check of
  who asks the key holder are what stands between another program and a
  signature.

## 2. What lies where

```mermaid
flowchart TB
  subgraph person["The person"]
    finger["finger"]
    password["login password"]
  end

  subgraph mac["The person's Mac"]
    subgraph enclave["Secure Enclave"]
      uid["wrapping secret of this Mac"]
      bio["fingerprint templates"]
    end
    subgraph keychain["Data protection keychain, the key holder's access group"]
      handles["one handle per key, one item each"]
      secret["the key holder's own secret, one item"]
    end
    subgraph files["pledge's directory, mode 0700"]
      pub["public keys"]
      record["the record, each entry chained to the one before"]
      state["delegations, answers, programs"]
    end
    pledge["pledge, signed with the developer identity, hardened runtime"]
  end

  subgraph site["The site"]
    project["site project: the four lower public keys"]
    broker["broker: blocks, standing"]
  end

  subgraph build["The owner's Mac, where pledge is signed, for now"]
    devid["developer identity, private signing key"]
  end

  pledge -- "reads a handle" --> handles
  pledge -- "handle and data in, signature out" --> enclave
  finger --> bio
  password -- "first login after a start" --> keychain
  devid -. "signs the program" .-> pledge
  pub -. "handed to an administrator" .-> project
```

| What | Where | Who can use it | Secret? |
|---|---|---|---|
| a private key | only inside the enclave, while it signs | the enclave | yes; never leaves |
| the wrapping secret | in the enclave's hardware | the enclave | yes; cannot be read out |
| a handle (one per key; a bound key exists per program and login, so their number is not fixed) | an item in the data protection keychain, in the holder's group | the key holder, and any program the identity signs into the group (attack 6) | yes, on this Mac; worthless on another |
| the key holder's own secret (32 random bytes, made with the first key, gone with the last) | an item in the same group, beside the handles | the key holder, to tag the items it makes for a key and to check a tag at every list and every use; in memory only for that | yes; whoever has it can make items the key holder takes for its own |
| the login password | the person's head | the person | yes; it opens the keychain and stands in for a finger |
| fingerprint templates | the enclave | the enclave | yes |
| the developer identity | for now the login keychain of the owner's own Mac, on which the owner also runs pledge (the ADR `mac-holder-binds-each-request-to-pledge`, "What stays of the accepted ADR on key handles") | the owner, and a program running as the owner that the key's own prompt lets use it | yes; it decides what counts as pledge |
| public keys | the site project; pledge's directory, where `own-keys.json` lists the keys pledge made, each with its purpose and protection | anyone can read them; what the file says decides which keys pledge uses, so only the person's account may write it | no |
| the record | pledge's directory | the person's account | no; it protects against forgetting, not against the account |
| an agent's key and certificate | the agent's sandbox, for at most 24 h | the signer there (`pact`) | yes, but narrow: every use still needs an approval from this Mac |

The six keys of `../SPEC.md` section 2 (a bound key exists once per program
and login) and the rule each is made with. All are "after first unlock, this device only": never usable on another
machine, and expected to be unusable before the first login after a start
(check 16, not run). Behind a locked screen a key that does not ask still
signs (shown: 10a, 10b); a key that asks cannot be asked there (shown: 10c).

| Key | Asks for the person | What a signature without pledge would give |
|---|---|---|
| bound | no | one program's login to one server |
| shared | each signature | a login or signature as the person |
| confirmed approval | each signature | an approval the person was never shown |
| automatic approval | no | an approval in mode automatic for a call pledge's ceilings would not have let through: the ceilings are pledge's alone. What still applies is the broker's check of the delegation's groups and a service's rule that an automatic approval is never enough at the top of a scale |
| delegation | each signature | a certificate for an agent |
| connection | no | pledge's sign-in to the broker |

"Asks for the person" is user presence: Touch ID or the login password. The
password is always offered beside the sensor (shown: 1c); with the lid closed
the password was asked and it signed (shown). No key is tied to the enrolled set of fingers:
such a key ends with every added finger (shown: 15).

## 3. How it runs

### 3.1 Making a key

```mermaid
sequenceDiagram
  participant P as person
  participant L as pledge
  participant E as Secure Enclave
  participant K as data protection keychain

  P->>L: pledge keys create
  L->>P: presence check by pledge's own code
  P-->>L: finger or password
  L->>E: make a key, with or without user presence
  E-->>L: handle and public key
  L->>K: add item in the key holder's group
  L->>L: write the public key and a record entry
  Note over L: the handle is held in memory only for this step
  L-->>P: prints the public key
```

The private key never crosses the line between the enclave and pledge; the
handle does, once, on its way into the keychain. The presence check before
making a key is pledge's own: the enclave does not enforce it.

### 3.2 A confirmed approval

```mermaid
sequenceDiagram
  participant S as service or broker
  participant L as pledge
  participant P as person
  participant K as data protection keychain
  participant E as Secure Enclave

  S->>L: request, signed by the service
  L->>L: its checks: delegation, service, ceilings, showable
  L->>K: read the handle of the confirmed key
  K-->>L: handle, to a program in the group
  L->>P: pledge's dialog, the call in words
  L->>E: handle and the request's bytes
  E->>P: Touch ID or password, raised with the dialog
  P-->>E: finger, which is the yes
  E-->>L: signature
  L->>L: record entry
  L-->>S: approved, with the signature
```

- **One step.** The dialog and the system's prompt come together, and the
  touch is the yes: there is no approve button before it. (`../SPEC.md`
  section 4, step 6.)
- **No prompt without the dialog.** The prompt is raised once the dialog
  says that the request is on the screen, and stopped when the dialog ends,
  also when it dies or breaks: a touch never approves what pledge's dialog
  did not show.
- The prompt showed no time limit of its own within 13.5 minutes (shown: 2b). pledge ends it at the
  call's deadline by invalidating the context (shown: 2c).
- Screen locked: the prompt fails at once (shown: 10c). The request waits;
  pledge asks again at unlock, at the latest every 5 s, until the deadline.
- Finger not recognised three times (shown: 2d): dialog and prompt once
  more; a second failure refuses the request without storing the answer.
- Cancel at the system's prompt is the person's no.

### 3.3 An automatic approval

The same without the dialog and without the prompt: pledge's checks, the
handle from the keychain, the enclave signs at once, the record entry. What
makes this safe is everything before the enclave: pledge's ceilings decide
whether a call may be automatic at all, and only pledge can read the handle.

Only the key holder can read the handle, short of a program the identity
signs into its group (attack 6), and it acts only on connections whose
messages XPC checked against pledge's requirement by the token they were sent
with
([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md);
attack 16).

### 3.4 Another program tries

```mermaid
sequenceDiagram
  participant X as another program, same account
  participant K as data protection keychain
  participant H as key holder
  participant E as Secure Enclave

  X->>K: read the handle
  K-->>X: refused or not found: it is not in the group (E7)
  X->>H: sign
  H-->>X: not delivered: it does not satisfy pledge's requirement
  Note over X,E: without a handle there is nothing to present to the enclave
```

No dialog comes: the person is not asked, so there is nothing to allow by
mistake. That a handle lies in the keychain and never in a file is kept from the
earlier decision
([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md),
"What stays of the accepted ADR on key handles").

### 3.5 Retiring a key

```mermaid
sequenceDiagram
  participant P as person
  participant L as pledge
  participant E as Secure Enclave
  participant K as data protection keychain
  participant A as administrator

  P->>L: pledge keys retire
  L->>P: presence check, 60 s
  P-->>L: finger or password
  L->>K: delete the item
  L->>L: record entry
  L-->>P: retired, and for a lower key: tell an administrator
  P->>A: this key is retired
  A->>A: page block, then the site project
```

The presence check is the key's own signature for a key that asks, and a
check by pledge's own code for one that does not; the enclave enforces only
the first.

The enclave has no list from which a key could be struck: a copy of a handle
would go on signing (shown: 14). Deleting the item ends the key only if no
copy of the handle exists. The group is what makes a copy unlikely; attack 6
below is how one could still exist. For the four
lower keys the administrator's block is what ends a key, whatever happened
on the Mac.

## 4. Attacks, and what stands against each

"Another program" always means: running under the person's account, without
the person's password.

| # | Attack | What stands against it | What is left |
|---|---|---|---|
| 1 | Another program reads a handle and signs with a key that does not ask | the access group: the system refuses a program that is not in it, without asking the person (E7) | attack 6 |
| 2 | Another program reads a handle of an asking key and shows its own Touch ID prompt | as 1: it does not get the handle, so it has no prompt for pledge's keys | a prompt of its own for something else. pledge's prompt always comes with pledge's dialog showing the call; a prompt alone is not pledge's |
| 3 | A handle is copied, then the key is retired | as 1: nothing outside the group could copy it; pledge never writes a handle to a file, a log or its output | a copy made while an earlier build kept the handle in the login keychain (retired through the administrator, not trusted) |
| 4 | Code is put into the running pledge: a library, a debugger | pledge is built with the hardened runtime, without the entitlements that allow library loading or debugging; the system refuses both for such a program (Apple's documentation; no hand check yet, see section 5) | a fault in pledge itself |
| 5 | pledge's file is replaced by another program | the key holder checks each message against pledge's requirement, which names the signature, not the path: a program with another signature is refused (16). A program in the holder's place without the team's identity is not let into the group (E8), and pledge checks the holder's signature the same way | none on the keys. The person is deceived by a false pledge that shows dialogs; it cannot sign |
| 6 | The developer identity is stolen, or a program that runs as the owner signs with it: a program signed as pledge, or signed into the key holder's group with the holder's profile, which lies readable in every installed bundle | `codesign` asks the owner for the keychain password before it uses the key, as long as "Always Allow" was not pressed for it and no partition list or other setting lets it pass; it did not ask on the owner's Mac on 2026-12-04. Apple can end the identity's validity | if the identity signs for it, such a program is pledge to the key holder, or the key holder to the keychain: it reads every handle and the secret. A program signed under another identifier with the holder's entitlements and profile reaches the group as well (E9). This is the root of trust of the Mac side |
| 7 | The attacker knows the login password | nothing in pledge: the password opens the keychain and stands in for the finger | everything the person can do. Bounded only outside the Mac: the administrator's block, the broker's checks, the services' logs |
| 8 | Administrator rights or root on the Mac | nothing in this design. `../../../doc/approvals.md` section 4 trusts the key hardware, not the machine, and lists malware in the session as a threat: the enclave still asks for the person for the asking keys | as 7, and the asking keys once the person next gives a finger or the password |
| 9 | The Mac is stolen, switched off | the disk's encryption; keys are expected to be unusable before the first login after a start (check 16, not run) | as 7 if the password is known |
| 10 | The Mac is stolen, running, screen locked | the lock screen. pledge still runs, and the keys that do not ask still sign for pledge, but only for requests that pass pledge's checks; nothing new can be started at the lock screen | automatic approvals for agents already running, until the delegation ends (24 h at most) or the administrator blocks the person: the reason to report a lost Mac at once |
| 11 | A backup, a disk image or a migration carries the keychain to another Mac | a handle is encrypted for one enclave | nothing: on the new machine the keys do not exist; new keys, and the administrator enters them (`../SPEC.md`, "a lost or replaced machine") |
| 12 | A program asks pledge itself to sign, through its sockets | not the key mechanism: `agent.sock` offers a key only for its purpose and refuses every `@procession` namespace; `control.sock` and `service.sock` have their own peer rules (`../SPEC.md` section 3 for the keys on `agent.sock`, section 7 for the sockets' peers) | what those rules allow |
| 13 | The `ssh-keygen` child that issues a delegation leaks the delegation key | it never has the handle: pledge signs for it over a private socket, one signature, after the presence check | none |
| 14 | An agent is misled and asks for something harmful | not the key mechanism: the dialog shows the call in the service's words, the rating decides whether it is asked, the record keeps it | what the person approves |
| 15 | Another program deletes a key's item, or puts its own in its place: a handle, a description, or a whole key of its own making that the key holder can read | the access group: a program that is not in it can neither delete, change nor add an item there (E7 and, for a bundle signed ad hoc, E8, with the experiment's programs). Behind it every item the key holder makes for a key carries a tag (HMAC-SHA-256) made with the key holder's own secret, over the key's description and, for the handle's item, the handle; an item without a good tag is no key. What `security` puts into the login keychain under the same names the key holder never reads | attack 6: a program in the group deletes what it likes, reads the secret and makes items the key holder takes for its own. What stands against such items is in pledge, not in the keychain: pledge writes down the public half of every key when the key holder's `create` returns it (`own-keys.json` in pledge's directory; `../SPEC.md` section 2, "Which keys are pledge's"). An enrolment names exactly the keys made in that setup, a later one takes them from that file, and a key the key holder merely lists is shown as `not-own`, never used and never named to a site. The file is the person's own: against a program that also writes pledge's directory it does nothing |
| 16 | Another program connects to the key holder, or puts its own service in its place, and has the keys that do not ask sign | built, not shown: XPC delivers to the key holder only what a sender satisfying pledge's requirement sent, judged by the token the kernel put on the message, so a program that becomes pledge by `exec` after sending is refused (spike step 5). The other way round, pledge is to take nothing from a service that does not satisfy its requirement on the holder (spike step 8; how far pledge's side is built is `../SPEC.md` section 8) ([`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md); [`holder-for-a-mac.md`](holder-for-a-mac.md), "Who it answers"). A program that needs a key goes through pledge's sockets (12) | a pledge of the team signed without the hardened runtime is answered, since the requirement has no term for it (spike step 7; the ADR, Q1 a); a program of the account can boot the agents out of its session, so that pledge does not start, and gains no signature; a fault in pledge itself (4) and the developer identity (6) |
| 17 | Another program writes pledge's `delegations.json`, to raise a delegation's ceilings, add a service or widen a narrowing | not the key mechanism: the digest of all of them is in the agent's certificate, which the delegation key signed after asking the person, and pledge refuses a request under an entry that differs from it (`../SPEC.md` section 4, "The grant is fixed in the certificate"; not yet seen on a Mac) | what the digest does not cover: a withdrawal removed before the broker stored it, the notes that the person was told, a deleted entry. The other files of pledge's directory are not covered by it |

Three things this design does not claim:

- It does not protect a key from the person's own account once the password
  is known (7). The asking keys add the dialog and the prompt; they do not
  add a second secret.
- Deleting is not blocking. What ends a key for the site is the
  administrator's block; the delete on the Mac is the person's own tidy step
  (3.5).
- The record is not evidence against the account's owner or whoever controls
  the account. It shows what pledge signed; a signature made outside pledge
  (attacks 6, 7) is not in it, and the service's log and the broker's are
  where it shows.

## 5. What must hold for this to be true

1. pledge and its key holder are signed with the developer identity and built
   with the hardened runtime; a build of the holder without them, or without
   exactly its three entitlements, refuses to make or use keys.
2. An item lies in the access group of the key holder, which is built from the
   team and the holder identifier: a new build of the same team, identifier
   and profile reaches it, a change of team or identifier does not (the ADR,
   "A new build of the holder"; in part read, not shown).
3. A program that is not in the group is refused every try on an item (E7), and
   no dialog offers the person to let it in.
4. XPC judges each message by the token it was sent with (spike step 5).
5. pledge holds a handle in memory only while it signs with it, stores it or
   checks its tag for a list, and never writes it anywhere else. The same
   holds for the key holder's own secret.
6. The hardened runtime refuses a loaded library and an attached debugger
   for the signed program. No hand check exists for this yet; one is owed
   (an injected library and a debugger against the signed check program,
   both expected to be refused).

Points 1 to 4 are not shown on this build until its hand test and first signed
run ([`holder-for-a-mac.md`](holder-for-a-mac.md)) are recorded. If one of
them fails there, this text is wrong and is rewritten.
