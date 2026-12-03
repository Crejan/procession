# pledge on a Mac: where the keys are, and what protects them

*Explanation.*

What this text says about the keychain rests on Apple's
documentation and is not yet shown on a Mac: every such statement carries the
hand check that must show it, as (K1) to (K8)
(`../proposals/stage2-mac-checks/`), or says that no check exists yet. What
the first hand checks already showed is marked (shown, with the check's
number). The key holder that keeps the keys this way is built
([`holder-for-a-mac.md`](holder-for-a-mac.md)); what its first signed run
showed is marked (seen 2026-12-01). `pledge serve` starts it where
`config.json` names it, as two processes, one for the keys that ask and one
for the others (`../SPEC.md` section 8). Wherever the keychain or the enclave
is touched below, "pledge" is that key holder: no other part of pledge
touches either.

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
  in the person's login keychain, with an access list that names pledge's
  code signature and nothing else. It is never in a file, a log or a
  program's output.
- The access list keeps another program from reading an item, not from
  deleting it or putting its own in its place. So pledge's key holder keeps
  one secret of its own beside the handles, and every item it makes for a
  key carries a tag made with that secret. An item without a good tag is no
  key: it is not listed and never used.
- Three keys ask for the person at every signature (Touch ID or the login
  password). Three sign without asking; for those, the access list is the
  only thing between another program and a signature.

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
    subgraph keychain["Login keychain, encrypted under the login password"]
      handles["one handle per key, one item each, access list: pledge's signature"]
      secret["the key holder's own secret, one item, the same access list"]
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

  pledge -- "reads a handle, no dialog" --> handles
  pledge -- "handle and data in, signature out" --> enclave
  finger --> bio
  password --> keychain
  devid -. "signs the program" .-> pledge
  pub -. "handed to an administrator" .-> project
```

| What | Where | Who can use it | Secret? |
|---|---|---|---|
| a private key | only inside the enclave, while it signs | the enclave | yes; never leaves |
| the wrapping secret | in the enclave's hardware | the enclave | yes; cannot be read out |
| a handle (one per key; a bound key exists per program and login, so their number is not fixed) | an item in the login keychain | a program whose code signature the access list names (K1, K2) | yes, on this Mac; worthless on another |
| the key holder's own secret (32 random bytes, made with the first key, gone with the last) | an item in the login keychain, beside the handles | the key holder, to tag the items it makes for a key and to check a tag at every list and every use; in memory only for that | yes; whoever has it can make items the key holder takes for its own |
| the login password | the person's head | the person | yes; it opens the keychain and stands in for a finger |
| fingerprint templates | the enclave | the enclave | yes |
| the developer identity | for now the login keychain of the owner's own Mac, on which the owner also runs pledge (the ADR `mac-key-handles-and-the-identity-on-the-same-mac`) | the owner, and a program running as the owner that the key's own prompt lets use it | yes; it decides what counts as pledge |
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
  participant K as login keychain

  P->>L: pledge keys create
  L->>P: presence check by pledge's own code
  P-->>L: finger or password
  L->>E: make a key, with or without user presence
  E-->>L: handle and public key
  L->>K: add item, access list names pledge's signature only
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
  participant K as login keychain
  participant E as Secure Enclave

  S->>L: request, signed by the service
  L->>L: its checks: delegation, service, ceilings, showable
  L->>K: read the handle of the confirmed key
  K-->>L: handle, no dialog because the signature matches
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

That last part holds for the handle, and for the holder's answers only as far
as attack 16 says: only the key holder can read the handle, and it looks at
who connected, by the audit token of the connection, before it answers
([`mac-holder-answers-only-an-allowed-caller`](../adr/mac-holder-answers-only-an-allowed-caller.md)).
That check is built, not shown, and by the kernel's published source a
program that runs pledge's binary in a child of its own gets past it. The
operator decided on 2026-12-03 what is to close that: the key holder becomes
a `launchd` service reached over XPC, which checks each message against
pledge's code signing requirement by the token the kernel stamped on it when
it was sent. The draft
[`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md)
(proposed) works it out; it is not built.

### 3.4 Another program tries

```mermaid
sequenceDiagram
  participant X as another program, same account
  participant K as login keychain
  participant P as person
  participant E as Secure Enclave

  X->>K: read the handle
  K->>P: system dialog: X wants to use an item, asks the keychain password
  P-->>K: Deny
  K-->>X: refused
  Note over X,E: without a handle there is nothing to present to the enclave
```

Why the handle is not in a file is
[`mac-key-handles-and-the-identity-on-the-same-mac`](../adr/mac-key-handles-and-the-identity-on-the-same-mac.md).

### 3.5 Retiring a key

```mermaid
sequenceDiagram
  participant P as person
  participant L as pledge
  participant E as Secure Enclave
  participant K as login keychain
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
copy of the handle exists. The access list is what makes a copy unlikely
(K2, K6); attacks 1 and 7 below are how one could still exist. For the four
lower keys the administrator's block is what ends a key, whatever happened
on the Mac.

## 4. Attacks, and what stands against each

"Another program" always means: running under the person's account, without
the person's password.

| # | Attack | What stands against it | What is left |
|---|---|---|---|
| 1 | Another program reads a handle and signs with a key that does not ask | the item's access list: the system asks the person for the keychain password before giving the item to a program with another signature (K2, K4) | the person types the password into that dialog, or presses "Always Allow" if the dialog offers it (K3). pledge's documentation says: pledge never causes this dialog; if it appears, deny |
| 2 | Another program reads a handle of an asking key and shows its own Touch ID prompt | as 1: it does not get the handle, so it has no prompt for pledge's keys (K7) | a prompt of its own for something else. pledge's prompt always comes with pledge's dialog showing the call; a prompt alone is not pledge's |
| 3 | A handle is copied, then the key is retired | as 1: nothing but pledge could copy it; pledge never writes a handle to a file, a log or its output | a copy made before the keychain was used (keys from before this design are retired through the administrator, not trusted) |
| 4 | Code is put into the running pledge: a library, a debugger | pledge is built with the hardened runtime, without the entitlements that allow library loading or debugging; the system refuses both for such a program (Apple's documentation; no hand check yet, see section 5) | a fault in pledge itself |
| 5 | pledge's file is replaced by another program | the access list names the signature, not the path: a program with another signature is case 1 (K5 shows the other half: a new build with the same identity still reads) | none on the keys. The person is deceived by a false pledge that shows dialogs; it cannot sign |
| 6 | The developer identity is stolen, or a program that runs as the owner signs with it: a program signed as pledge | `codesign` asks the owner for the keychain password before it uses the key, as long as "Always Allow" was not pressed for it and no partition list lets it pass; Apple can end the identity's validity | if that prompt is passed, such a program is pledge to the keychain, on every Mac that runs pledge. This is the root of trust of the Mac side |
| 7 | The attacker knows the login password | nothing in pledge: the password opens the keychain and stands in for the finger | everything the person can do. Bounded only outside the Mac: the administrator's block, the broker's checks, the services' logs |
| 8 | Administrator rights or root on the Mac | nothing in this design. `../../../doc/approvals.md` section 4 trusts the key hardware, not the machine, and lists malware in the session as a threat: the enclave still asks for the person for the asking keys | as 7, and the asking keys once the person next gives a finger or the password |
| 9 | The Mac is stolen, switched off | the disk's encryption; keys are expected to be unusable before the first login after a start (check 16, not run) | as 7 if the password is known |
| 10 | The Mac is stolen, running, screen locked | the lock screen. pledge still runs, and the keys that do not ask still sign for pledge, but only for requests that pass pledge's checks; nothing new can be started at the lock screen | automatic approvals for agents already running, until the delegation ends (24 h at most) or the administrator blocks the person: the reason to report a lost Mac at once |
| 11 | A backup, a disk image or a migration carries the keychain to another Mac | a handle is encrypted for one enclave | nothing: on the new machine the keys do not exist; new keys, and the administrator enters them (`../SPEC.md`, "a lost or replaced machine") |
| 12 | A program asks pledge itself to sign, through its sockets | not the key mechanism: `agent.sock` offers a key only for its purpose and refuses every `@procession` namespace; `control.sock` and `service.sock` have their own peer rules (`../SPEC.md` section 3 for the keys on `agent.sock`, section 7 for the sockets' peers) | what those rules allow |
| 13 | The `ssh-keygen` child that issues a delegation leaks the delegation key | it never has the handle: pledge signs for it over a private socket, one signature, after the presence check | none |
| 14 | An agent is misled and asks for something harmful | not the key mechanism: the dialog shows the call in the service's words, the rating decides whether it is asked, the record keeps it | what the person approves |
| 15 | Another program deletes a key's item, or puts its own in its place: a handle, a description, or a whole key of its own making that the key holder can read | nothing against the delete: the keychain lets a program of the account delete an item it cannot read, and add one, without a prompt (seen 2026-12-01). Against what is put there: every item the key holder makes for a key carries a tag (HMAC-SHA-256) made with the key holder's own secret, over the key's description and, for the handle's item, the handle. The secret is in an item only the key holder can read, so no other program can make a good tag. The tag is checked at every list and again at every use. An item without a good tag is no key: a whole planted key is not listed and never used. A key of the key holder's own whose handle or description was replaced is listed as ended and signs nothing (decided by the operator on 2026-12-01; not yet seen on a Mac) | a delete still ends keys: new keys and a new enrolment. Deleting the secret ends every key at once. A program that puts a secret of its own making where the key holder has none yet, before the first key, or in the place of the key holder's (which ends every key the key holder had), knows that secret and can make items the key holder takes for its own: nothing in the keychain tells such a secret from the key holder's. What stands against that is in pledge, not in the keychain: pledge writes down the public half of every key when the key holder's `create` returns it (`own-keys.json` in pledge's directory; `../SPEC.md` section 2, "Which keys are pledge's"). An enrolment names exactly the keys made in that setup, a later one takes them from that file, and a key the key holder merely lists is shown as `not-own`, never used and never named to a site. The file is the person's own: against a program that also writes pledge's directory it does nothing |
| 16 | Another program starts the key holder itself, or connects to one, and has the keys that do not ask sign | built, not shown: the holder serves a connection only if the process its audit token names passes as pledge, never by its parent, which an `exec` can make pledge ([`mac-holder-answers-only-an-allowed-caller`](../adr/mac-holder-answers-only-an-allowed-caller.md); [`holder-for-a-mac.md`](holder-for-a-mac.md), "Who it answers"). No other program can be added. A program that needs a key goes through pledge's sockets (12). Before it was built, the holder answered whoever started it (seen 2026-12-01, `holder-for-a-mac.md` step 14) | by the kernel's published source the token is that of the process that last used the connecting socket when the holder asks, so a program that arranges this with an `exec` is expected to get every key that does not ask, without pledge's ceilings; the operator decided on 2026-12-03 that the holder becomes a `launchd` service reached over XPC, which checks each message against pledge's requirement; [`mac-holder-binds-each-request-to-pledge`](../adr/mac-holder-binds-each-request-to-pledge.md) (proposed) works it out, with the hand test that shows it; not built. Beside that: a fault in pledge itself (4) and the developer identity (6) |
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
  (attacks 1, 6, 7) is not in it, and the service's log and the broker's are
  where it shows.

## 5. What must hold for this to be true

1. pledge on a Mac is signed with the developer identity and built with the
   hardened runtime; a build without them refuses to make or use keys.
2. An item's access list names pledge's designated requirement (the
   identity), not the hash of one build (K5). No public call hands the
   keychain a requirement text: the system takes it from the program's
   signature, so this holds only through how pledge is signed.
3. Another program gets the system's dialog and, denied, no handle (K2, K4);
   whether that dialog offers "Always Allow" is written into the person's
   instructions (K3).
4. After pledge deletes an item, nothing on the machine finds it (K6).
5. pledge holds a handle in memory only while it signs with it, stores it or
   checks its tag for a list, and never writes it anywhere else. The same
   holds for the key holder's own secret.
6. A permanent enclave key in the data-protection keychain (the other way to
   do this) is expected to be refused for a command-line program without an
   entitlement (K8); if it works, it is looked at again, because the system
   would then keep the handle itself.

7. The hardened runtime refuses a loaded library and an attached debugger
   for the signed program. No hand check exists for this yet; one is owed
   (an injected library and a debugger against the signed check program,
   both expected to be refused).

A known weakness of the way itself: the two calls that make an access list
have been deprecated since macOS 10.10. They still ship, and this design
rests on them. Way B (K8, and in a bundle with the entitlement) is the way
to move to if they are ever removed.

If K2, K4, K5 or K6 fail, this text is wrong and is rewritten before
anything is built on it.
