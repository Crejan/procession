# Hand checks for keys in the Secure Enclave

A throwaway program, `sechecks.swift`, and the steps for a person to run on
a Mac with Touch ID. It answers the checks of `../stage2-mac.md`, section
1.5: checks 1 to 5, which decide the design, and those others that cost
little once the program exists (6, 7, 10, 11, 12, 14, 15, 16). Checks 8, 9
and 13 need an SSH agent socket or a CA and are not here.

The program is not part of pledge. Nothing is built on it. Delete this
directory's products when done (section 5).

## 1. What was and was not done by its author

- **Never run.** No key was made, no Touch ID was asked for.
- **Type-checked: see section 6.** Type-checking reads the SDK's interface
  files and touches no key.
- So every *name* the program uses exists with the types it expects, if
  section 6 says the check passed. What each call *does* is not verified:
  that is what the checks are for. Each such call is marked `API:` in the
  source with what is expected of it.

## 2. Language, and why

Swift, one file, compiled with `swiftc`. CryptoKit's `SecureEnclave` and
LocalAuthentication are Swift and Objective-C interfaces; Atticus uses the
same calls (`Sources/Engine/SEPKey.swift` there); a later key holder for
pledge would be Swift as well. One file needs no Xcode project: the Command
Line Tools are enough.

The binary is ad-hoc signed by the linker, as every local build on Apple
silicon is. It has no entitlements and is not in a bundle. Making and using
a Secure Enclave key through CryptoKit, with the key kept as a blob in a
file, is expected to need neither. If `make` fails with an error about a
missing entitlement, that is itself a finding: write the error down, and
the checks then need a signed app (section 7).

## 3. Build

In this directory:

```
make
```

It builds `sechecks` and `sechecks-other` and prints their code signatures.
It runs exactly these lines, which also work by hand:

```
swiftc -Onone sechecks.swift -o sechecks
swiftc -Onone -D OTHER sechecks.swift -o sechecks-other
codesign -dv ./sechecks 2>&1 | grep -E 'Identifier|Signature|TeamIdentifier'
codesign -dv ./sechecks-other 2>&1 | grep -E 'Identifier|Signature|TeamIdentifier'
```

**The first compile takes minutes and prints nothing; later ones take
seconds. The source is not the cause, and it was not changed.** Reported
on 2026-11-18: on the owner's Mac the build finished after a long wait; in
the designer's session `swiftc -typecheck` did not finish within four
minutes. What I measured, on this Mac (Apple Swift 6.3.3, Command Line
Tools, SDK 26.5), without running the program:

| What | Module cache | Wall time |
|---|---|---|
| `swiftc -typecheck` of a **five-line file** with the same four imports and `print(1)` | empty | **330 s**; for the first 254 s the cache directory held only a lock for the standard library's module |
| `swiftc -typecheck sechecks.swift`, my first one (the one reported as "exit 0") | empty | more than 5 minutes: it outran a two-minute limit and went on in the background; I did not time it to the second |
| `swiftc -typecheck sechecks.swift` | built | 2.4 s |
| `swiftc -Onone sechecks.swift -o …` (full build with linking) | built | 3.0 s |
| `swiftc -O sechecks.swift -o …` (full build with linking) | built | 19 s |

The two full builds wrote binaries into a temporary directory. They were
not run.

- **The cause is the toolchain's module cache.** These Command Line Tools
  ship no prebuilt modules
  (`/Library/Developer/CommandLineTools/usr/lib/swift/macosx/prebuilt-modules/`
  is empty here), so the first Swift compile of any file builds the
  modules of the standard library, Foundation, CryptoKit and what they
  import from their interface files: about 20 modules, 120 MB, five to six
  minutes, silent. The five-line file shows that it is paid whatever the
  source is. It is paid once per cache directory.
- **No expression in the source is slow.** With `-Xfrontend
  -warn-long-expression-type-checking=50 -Xfrontend
  -warn-long-function-bodies=50` (both flags exist in this toolchain) the
  compiler names nothing: no expression and no function body takes 50 ms.
  There is no large literal, no nested ternary; the longest expression is
  a sum of five `Data` values.
- **So nothing was split, and `sechecks.swift` is byte for byte what the
  owner built.** His results for checks 0 and 3 stand for this source;
  nothing needs running again.
- **For the owner** the cache is built now: a rebuild takes seconds.
- **For a session that cannot write the default cache** (a sandbox: here
  the default one under `/var/folders/…/C/clang/ModuleCache` was refused
  with "Operation not permitted"), give the compiler a directory that
  lasts: `swiftc -module-cache-path <dir> …`. The first compile there
  takes the five to six minutes; a limit of four cuts it off each time and
  it starts again from nothing, which is what "did not finish" looks like.

Build with `-Onone`, as above: it is the faster of the two and loses
nothing (below). To see a first compile working, in a second terminal:

```
du -sh "$(getconf DARWIN_USER_CACHE_DIR)clang/ModuleCache"
```

The number stays small for about four minutes (the standard library's
module is built in memory first) and then grows to about 120 MB. Adding
`-v` to the `swiftc` line prints the compiler's steps.

**`-Onone` is a sound substitute for these checks.** They observe what the
frameworks and the Secure Enclave do: whether a prompt appears, which error
comes back, whether a signature verifies. The same framework calls are made
with the same arguments either way; optimisation changes only the speed of
this program's own few lines. The seconds the program prints are waits for
a person, not measurements.

`sechecks-other` is the same program built as "another program" for check
3: other name, other bytes. The two `codesign` lines should show
`Signature=adhoc`, no team, and two different identifiers. Write down what
they show.

**If it does not compile:** an error at a line marked `API:` means that
this name or signature is not what I remembered, and the matching sentence
in `../stage2-mac.md` (marked [D] there) is wrong as written. Do not work
around it silently: note the line and the compiler's message in the table.
The likely places, and what an error there would mean:

| Line marked | If it does not compile |
|---|---|
| `PrivateKey(accessControl:)`, `PrivateKey(dataRepresentation:authenticationContext:)` | CryptoKit's initialisers differ. Without a context at load there is no way to give the prompt its words or to end it: sections 2.2 and 4.3 of the proposal need another route (the Security framework's `SecKey` calls) |
| `.biometryAny`, `.biometryCurrentSet`, `.userPresence` | the flag names differ; question 1 is about the same choices under other names |
| `localizedReason`, `touchIDAuthenticationAllowableReuseDuration`, `invalidate()` | the prompt's text, the rule "no reuse" or closing a prompt at the deadline has no such call on macOS; section 2.2 changes |

## 4. The checks

Run from a normal Terminal window in your own session, except where a step
says otherwise. Every line the program prints starts with its name; the
ones to copy into the table are `MADE`, `SIGNED`, `NOT SIGNED` (with the
`error domain=… code=…` after it) and `LOAD FAILED`.

Make the keys first: `make keys` runs the five lines below and then
`cp -R sechecks-keys copy-keys` (the copy check 3a needs). It stops without
making anything if `sechecks-keys` or `copy-keys` is there already, so it
never overwrites a key. Each line prints an OpenSSH public key line; keep
them. No target of the Makefile signs anything or raises Touch ID.

```
./sechecks make plain    none     after-first-unlock
./sechecks make locked   none     unlocked
./sechecks make touch    biometry unlocked
./sechecks make touchpw  presence unlocked
./sechecks make touchset biometry-set unlocked
```

| # | Check of section 1.5 | Do | Observe | Result |
|---|---|---|---|---|
| 0 | | The five `make` lines above | Whether any `make` shows a prompt (expected: none), and whether all five print `MADE` | **Owner, 2026-11-18:** all five printed `MADE`, each with an `ecdsa-sha2-nistp256` public key line and a blob under `sechecks-keys/`. No prompt during `make`. No entitlement error |
| 1a | 1 | `./sechecks sign plain` | `SIGNED`, no prompt | **Owner, 2026-11-18:** signed, no prompt |
| 1b | 1 | `./sechecks sign touch` and touch | A Touch ID prompt; `SIGNED` only after the touch. Copy the prompt's whole text, with the program name it shows | **Owner, 2026-11-18:** a prompt "sechecks trying to sign ..."; signed after the touch. Later the same day: the prompt's text was as expected (not pasted) |
| 1c | 1 | `./sechecks sign touchpw` and touch | The same. Whether the prompt offers "Use Password" | **Owner, 2026-11-18:** signed; and, reported later the same day, the prompt did offer "Use Password" |
| 2a | 2 | `./sechecks sign touch`, press Cancel | `NOT SIGNED`; the `domain` and `code` | **Owner, 2026-11-18:** `NOT SIGNED touch after 12.0 s: error domain=com.apple.LocalAuthentication code=-2 ... Canceled by user.` |
| 2b | 2 | `./sechecks sign touch`, do nothing | How many seconds until it ends by itself, if it does (wait 5 minutes at most); `domain` and `code` | **Owner, 2026-11-20:** his words: "dialog bleibt ewig offen". He ended it by hand: `NOT SIGNED touch after 815.4 s: error domain=com.apple.LocalAuthentication code=-2 ... "Canceled by user."` No end of its own within 13.5 minutes |
| 2c | 2 | `./sechecks sign touch --invalidate-after 10`, do nothing | The prompt closes after 10 s; `NOT SIGNED`; `domain` and `code`. If the prompt stays: a dialog cannot be closed at a deadline this way | **Owner, 2026-11-18,** run with `--invalidate-after 2`: `invalidating the context now`, then `NOT SIGNED touch after 2.1 s: error domain=com.apple.LocalAuthentication code=-9 ... Invalidated by client.` |
| 2d | 2 | `./sechecks sign touch`, use a wrong finger three times | What the prompt does; `domain` and `code` | **Owner, 2026-11-20:** `NOT SIGNED touch after 3.8 s: error domain=com.apple.LocalAuthentication code=-1 text=Authentication failure. ... "Application retry limit exceeded."`; his words: "3x falscher finger, dialog verweigert" |
| 3a | 3 | `cp -R sechecks-keys copy-keys` then `./sechecks-other --dir copy-keys sign plain` | `SIGNED` means: any program of yours can use a copied key that has no presence check. `LOAD FAILED` or `NOT SIGNED` means it cannot: copy the error | **Owner, 2026-11-18:** `sechecks-other: SIGNED plain after 0.0 s`. No prompt |
| 3b | 3 | `./sechecks-other --dir copy-keys sign touch` and touch | Whether a prompt appears, **which program name it shows**, and whether it signs | **Owner, 2026-11-18:** a Touch ID prompt appeared and named the other program (his words: "eine touch id anfrage von sechecks other (trying to sign 32 bytes)"); after the touch, `sechecks-other: SIGNED touch after 2.6 s` |
| 3c | 3 | `./sechecks-other --dir sechecks-keys sign plain` (the original files, the other program) | The same as 3a; tells a copied file from another program | **Owner, 2026-11-20:** `sechecks-other: SIGNED plain after 0.0 s` |
| 4a | 4 | `./sechecks twice touch fresh`, touch each time asked | Two prompts, two `SIGNED` | **Owner, 2026-11-18:** two prompts; `SIGNED first after 3.0 s`, `second after 1.4 s` |
| 4b | 4 | `./sechecks twice touch shared`, touch each time asked | One prompt or two. One means: a context that is kept signs again without the person | **Owner, 2026-11-18:** **one** prompt; `SIGNED first, shared context after 1.4 s`, `SIGNED second, shared context after 0.0 s` |
| 5a | 5 | `./sechecks reason touch 60`, look, then touch or cancel | Whether the prompt shows the text up to `END` | **Owner, 2026-11-18:** shown whole |
| 5b | 5 | `./sechecks reason touch 200` | The same; if cut, the last word shown | **Owner, 2026-11-18:** shown through `END` |
| 5c | 5 | `./sechecks reason touch 600` | The same; whether the prompt grows, scrolls or cuts | **Owner, 2026-11-18:** cut inside `word67` (characters 511 to 516 of the text) |
| 6 | 6 | `./sechecks pub touch > touch.pub; ssh-keygen -l -f touch.pub` | No prompt for `pub`; a fingerprint, `(ECDSA)`, 256 | **Owner, 2026-11-20:** `256 SHA256:T96KIL0X8TJboXIFaW2esQjMzaXP2UqmdLEz2fX/7Yw sechecks-touch (ECDSA)`; no prompt reported |
| 7a | 7 | `echo hello > msg; ./sechecks sshsig touch approval-v1@procession msg`, touch; then `echo "jan:confirmed namespaces=\"approval-v1@procession\" $(cat touch.pub)" > allowed; ssh-keygen -Y verify -f allowed -I jan:confirmed -n approval-v1@procession -s msg.sig < msg` | `Good "approval-v1@procession" signature for jan:confirmed` | **Owner, 2026-11-20:** `SIGNED touch after 1.7 s`, `WROTE msg.sig`. Signed; the result of `ssh-keygen -Y verify` was not reported at first. **The owner's answer, through the designer, 2026-11-20:** "good". The encoding is shown correct |
| 7b | 7 | `echo hellp > msg2; ssh-keygen -Y verify -f allowed -I jan:confirmed -n approval-v1@procession -s msg.sig < msg2` | Refused | **Owner, 2026-11-20:** `Signature verification failed: error in libcrypto` / `Could not verify signature.` Refused. With 7a's "good" the pair is complete; the designer reads "error in libcrypto" as `ssh-keygen`'s wording for an ECDSA signature that does not verify |
| 7c | 7 | Repeat 7a twenty times with the key `plain` (no touch needed): `./sechecks pub plain > plain.pub`, an `allowed` line for it, then a loop over `sshsig plain …` and `ssh-keygen -Y verify` | Twenty times `Good`. One failure means the number encoding is wrong for some signatures | not run; not mentioned; open, of low weight |
| 10a | 10 | `./sechecks sign plain --delay 15`, lock the screen within the 15 s (Ctrl-Cmd-Q), unlock after 30 s and read | `SIGNED`: a key "after first unlock" works behind the lock | **Owner, 2026-11-20:** `SIGNED plain after 0.0 s`. **The owner's answer, through the designer, 2026-11-20:** yes, the screen was locked |
| 10b | 10 | The same with `locked` | `SIGNED` or `NOT SIGNED`: whether "when unlocked" means the screen lock on a Mac at all | **Owner, 2026-11-20:** `SIGNED locked after 0.0 s`. **The owner's answer, through the designer, 2026-11-20:** yes, the screen was locked |
| 10c | 10 | The same with `touch`; do not touch while locked | Whether it failed at once (seconds in the line), waited for the unlock and then prompted, or showed a prompt on the lock screen | **Owner, 2026-11-20:** `NOT SIGNED touch after 0.0 s: error domain=com.apple.LocalAuthentication code=-4 ... "System authentication is running."` The owner's answer about the lock was given for 10a and 10b, the same run |
| 11 | 11 | From another machine: `ssh <this Mac>`, `cd` here, `./sechecks sign plain`, then `./sechecks sign touch` | For `plain`: `SIGNED` or not. For `touch`: whether a prompt appears on the Mac's screen, or `NOT SIGNED` with which `code` | not run. The owner asks whether `ssh localhost` is enough: see below the table |
| 12 | 12 | Lid closed, external display and a keyboard without Touch ID: `./sechecks sign touch`, then `./sechecks sign touchpw` | `touch`: `NOT SIGNED`, which `code`, at once or after a wait. `touchpw`: a password prompt | **Owner, 2026-11-20:** `SIGNED touchpw after 8.4 s`; his words: "fragt nach passwort". **The owner's answer, through the designer, 2026-11-20:** the lid was closed; the password was asked and it signed. The line for `touch` in that setup is still not given |
| 14 | 14 | `rm sechecks-keys/plain.blob; ./sechecks --dir copy-keys sign plain` | `SIGNED` means: deleting a key file does not end the key while a copy exists | **Owner, 2026-11-20:** `SIGNED plain after 0.0 s` |
| 15 | 15 | Add a finger in System Settings, then `./sechecks sign touch` and `./sechecks sign touchset` | `touch` signs; `touchset` does not: its `code` | **Owner, 2026-11-20:** `NOT SIGNED touchset after 0.0 s: error domain=CryptoTokenKit code=-3 ... "<sepk:p256(u) kid=...>: unable to sign digest" ... AKSError=-536362999`. **The owner's answer, through the designer, 2026-11-20:** yes, he had added a finger. No line for `touch` |
| 16 | 16 | Restart, log in with the password, then `./sechecks sign plain` and `./sechecks sign touch` | Whether each signs, and whether `touch` asks for the password before it accepts a finger | not possible now (no restart) |

Check 15 changes your enrolled fingers; do it last or leave it out. Check
16 costs a restart.

### Check 11 with `ssh localhost`

`ssh localhost` is enough for what check 11 asks first, and does not show
one thing.

- **It shows:** what a program started in an SSH session can do with the
  keys while the same user is logged in at the Mac's screen. The SSH
  session is not the window session: it has no window server of its own.
  So it answers whether `plain` signs from there, and whether `touch`
  raises a prompt on the Mac's screen or fails, and with which code.
  Coming from another machine changes nothing in that: the Mac does not
  treat the two differently once the SSH session exists. Run it twice:
  once with the screen unlocked, once after locking it (`--delay 15` gives
  the time).
- **It does not show:** a Mac at which nobody is logged in at the screen,
  for example after a restart and before the first login. With `ssh
  localhost` there is always a console session of the same user, unlocked
  at least once. Whether the keys can be used at all without one needs
  another machine to log in from, after a restart: that is check 16's
  ground, and waits with it.

To run: `ssh localhost`, `cd` to this directory, `./sechecks sign plain`,
then `./sechecks sign touch`; write down for each whether a prompt
appeared on the screen and the line printed.

### Results so far

Run by the owner on his Mac on 2026-11-18 and 2026-11-20, from this source
as it is on `integration` (on the second day built with `make`); relayed
by the designer. They are his observations, not the author's. Not yet run:
7c, 11, 16, and 8, 9, 13, which this program does not cover. Four things
first left unsaid were answered by the owner on 2026-11-20 and are in the
table. Still not given: a line for `touch` with the lid closed (check 12).

- **Check 0.** An ad-hoc signed command line program without a bundle and
  without entitlements can make and use Secure Enclave keys through
  CryptoKit, in all five protections tried. Making a key raises no prompt.
- **Check 3a.** Another program of the same user, with another ad-hoc
  signature, loads a copied blob of a key without a presence check and
  signs with it, at once and unasked. The blob file is the key.
- **Check 3b.** The same other program can use a copied blob of a key with
  Touch ID. The system then asks for the touch **in that program's name
  and with that program's words**, and signs after it. The presence check
  holds (no signature without the touch); who is asking is told only by
  the prompt.

- **Checks 1a, 1b.** Keys with and without a presence check exist side by
  side and each behaves as made.
- **Check 1c.** A key made with `.userPresence` offers "Use Password": it
  falls back to the account password.
- **Check 2.** The person's cancel is code -2, the program's own closing
  of the prompt is code -9 (`com.apple.LocalAuthentication`). A prompt
  can be closed at a deadline.
- **Check 4.** With a fresh context each, two signatures need two touches.
  **With one kept context, the second signature needs none.**
- **Check 5.** The prompt showed between 510 and 515 characters of the
  program's text.

- **Check 2b.** The prompt has no end of its own within 13.5 minutes.
- **Check 2d.** Three wrong fingers end the prompt with code -1,
  "Application retry limit exceeded".
- **Checks 3c, 14.** The other program signs with the original files too;
  a copy of a blob still signs after the original file is deleted.
- **Check 6.** `pub` raised no reported prompt; `ssh-keygen` reads the key
  as ECDSA, 256 bits.
- **Check 7.** A signature made with a Secure Enclave key verifies with
  `ssh-keygen -Y verify` ("good"), and a changed message is refused.
- **Checks 10a, 10b.** Keys without a presence check sign behind a locked
  screen, whether made "after first unlock" or "when unlocked".
- **Check 10c.** A key with Touch ID failed at once with code -4, "System
  authentication is running", in the same run.
- **Check 12, in part.** With the lid closed, a `.userPresence` key asks
  for the password and signs.
- **Check 15.** The `.biometryCurrentSet` key failed with an error from
  another domain (`CryptoTokenKit`, code -3), after a finger had been
  added.

What follows from them is in `../stage2-mac.md`: section 1.6 (the results),
section 2.2 (the rule that no context is kept, the four endings, the
budget for the prompt's words) and section 6.5 (what must be tested).

### The checks K1 to K11

Where a key's handle is kept so that only pledge's own signature can use
it: section 8, with its own program, table and clean-up.

## 5. What it leaves on the machine, and how to remove it

| Step | Creates |
|---|---|
| build | the files `sechecks` and `sechecks-other` in this directory |
| `make` | one Secure Enclave key per call, and one file `sechecks-keys/<name>.blob` (mode 0600, directory 0700) that holds it in wrapped form |
| check 3a | `copy-keys/`, a copy of those files |
| checks 6 and 7 | `touch.pub`, `plain.pub`, `msg`, `msg2`, `msg.sig`, `allowed` |
| check 15 | a finger in System Settings, which you remove there |

The program writes nothing else: no keychain item, no settings, no file
outside the directory it is run in (or the one given with `--dir`). That
the wrapped blob is all there is of a key, and that no keychain item
exists, is what I expect of CryptoKit and could not verify. To see for
yourself after `make`: open Keychain Access and search for "sechecks"; or
`security find-key -l sechecks 2>&1 | head` (expected: nothing found).

To remove the binaries and the small files, and keep the keys:

```
make clean
```

To remove the keys (they are gone for good; no other target does this):

```
make clean-keys
```

Both together are this line:

```
rm -rf sechecks-keys copy-keys sechecks sechecks-other touch.pub plain.pub msg msg2 msg.sig allowed
```

With the blobs gone the keys cannot be used again by anyone; the Secure
Enclave keeps nothing that could be listed or would need deleting, as far
as I know. The public keys printed were entered nowhere.

Git: none of these products belongs in the repository, and the
`.gitignore` here keeps every one of them out. `git status` in this
directory should show nothing but what was there before.

## 6. Type-check

Done on 2026-11-18, on the owner's Mac, by the author's tooling:

```
swiftc -typecheck sechecks.swift
swiftc -typecheck -D OTHER sechecks.swift
```

Both ended with exit 0 and no message, with Apple Swift 6.3.3, target
`arm64-apple-macosx26.0`, SDK 26.5. (The compiler's module cache was put in
a temporary directory with `-module-cache-path`, because the default one
was not writable from where this ran; that changes nothing in the result.)

`-typecheck` parses the file and checks every name and type against the
SDK. It writes no binary, links nothing and runs nothing. So: every `API:`
name in the source exists with the argument labels and types used. 

Later the same day, to look into the slow build (section 3), two object
files were also written into a temporary directory (`swiftc -Onone
-emit-object` and `swiftc -O -emit-object`): both ended with exit 0.
Nothing was linked and nothing was run, so the linking step of section 3's
build lines is still untried; a failure there would be a linker matter, not
an API one.

## 7. Check 3 and the keychain with an access group

Check 3 as written needs no bundle and no signing: it asks whether a key
kept as a blob in a file can be used by another ad-hoc signed program of
the same user. That is the question that decides (question 2 of the
proposal).

The other side, a key that only pledge's own signed programs can use,
cannot be tried with this program. It means a key made through the
Security framework's `SecKey` calls and stored in the data protection
keychain under an access group, and that needs:

1. an app bundle (a command line tool alone cannot carry the entitlement in
   a way the system accepts);
2. the entitlements `keychain-access-groups` and an application identifier
   with the team's prefix;
3. a signature with a Developer ID (or development) certificate of that
   team, and a provisioning profile that grants those entitlements,
   embedded in the bundle.

Atticus's signing (`Makefile`, `CODESIGN_FLAGS`; `Resources/Atticus.entitlements`)
has the certificate and the hardened runtime but no `keychain-access-groups`
entry, and I did not find a provisioning profile there. So this is new
work with an Apple developer account, not a variation of Atticus's build.
It is worth doing only if check 3a comes out as expected (`SIGNED`), and
then as its own check with its own small app, after the designer has
decided question 2.

## 8. The checks K1 to K11: where a key's handle is kept

Checks 3a, 3c and 14 showed that a handle in a plain file can be used by
any program of the person, and that a copy outlives the file. The owner
decided on 2026-11-20: handles live in the keychain, and pledge on a Mac is
signed with his developer identity (`../stage2-mac.md`, section 1.7, M7).
These checks show which of two ways it is to be.

In both ways the private key never leaves the Secure Enclave. What a
program can hold is the **handle** the enclave returns when it makes a key.
The enclave stores no keys itself; the handle is usable only by this Mac's
enclave, and by whoever on this Mac can read it.

- **Way A.** The handle is the secret of a generic password item in the
  login keychain, with an access list that names only the program that
  made it.
- **Way B.** The key is made as a permanent key of the data protection
  keychain, in the Secure Enclave, under an access group. The program
  holds no handle.

**What decides:** way A is taken if K1, K2, K4, K5 and K6 come out as
expected. K3 and K8 are findings that shape the text.

The program is `kcchecks.swift`, beside `sechecks.swift` (which is
unchanged byte for byte). **Nothing of it is part of pledge.** Everything
it makes carries the fixed test prefix `procession-kcchecks-test`, and its
last command removes all of it and says what it removed. It was
type-checked only (section 8.5); it was never built, signed or run by its
author. The whole list is meant for one sitting: about fifteen minutes
once the two programs are built.

### 8.1 Build: two programs from one source

First look up your code signing identities. This only lists them:

```
security find-identity -v -p codesigning
```

It prints lines like `1) 0123…ABCD "Developer ID Application: Your Name
(TEAMID)"`. Pick the Developer ID Application line. Put the text between
the quotes of that line into a variable, once:

```
SIGN_ID='the text between the quotes of the line you picked'
```

Then, in this directory:

```
swiftc -Onone kcchecks.swift -o kcchecks
swiftc -Onone -D OTHER kcchecks.swift -o kcchecks-other
codesign --force --options runtime --sign "$SIGN_ID" --identifier de.procession.kcchecks kcchecks
codesign --force --sign - --identifier de.procession.kcchecks-other kcchecks-other
```

The first `codesign` line is the one that uses your identity; the second
signs ad hoc. There is no default and nothing guesses an identity. (`make
kc SIGN_ID="$SIGN_ID"` runs the same four lines.) Each `swiftc` prints two
warnings that `SecTrustedApplicationCreateFromPath` and `SecAccessCreate`
are deprecated. They are expected: section 8.5.

Both programs print their own code signature at every start: identifier,
team, and the designated requirement, which is the rule by which a later
build counts as the same program. `kcchecks` should show your team and a
requirement that names the identifier and your team; `kcchecks-other`
should show no team.

### 8.2 The table

Lines to copy start with `MADE`, `HANDLE READ`, `HANDLE NOT READ`,
`SIGNED`, `NOT SIGNED`, `DELETED`, `MAKE B REFUSED`, `KEY NOT FOUND`,
`REMOVED`. A failure prints `error domain=… code=… text=…`.

**In every keychain dialog: press Deny. Never press "Always Allow".**

**Way A.** K1 to K6 use a Secure Enclave key **without** a presence check:
the case that matters, because nothing else stands between a program and
such a key. Every dialog in K1 to K6 is the keychain's; none is Touch ID.

| # | Do | Expected | What happened |
|---|---|---|---|
| K1 | `./kcchecks a-make none` then `./kcchecks a-sign none` | `MADE A …`; `HANDLE READ … after 0.0 s`; `SIGNED A …`. **No dialog at all** | |
| K2 | `./kcchecks-other a-sign none`; press **Deny** | A dialog of the system that asks for the keychain password. After Deny: `HANDLE NOT READ`, with the error's domain and code. **Write down the dialog's exact text and its buttons** | |
| K3 | `./kcchecks-other a-sign none` again; only look, then **Deny** | Is there an "Always Allow" button? Yes or no. (If yes: do not press it. It goes into the design as a limit: the person can let another program in for good) | |
| K4 | `security find-generic-password -s procession-kcchecks-test -a procession-kcchecks-test-none -w`; press **Deny** | The same dialog, now naming `security`. After Deny: an error, and no line of letters printed | |
| K5 | Build again after a one-line change and sign with the same identity: `swiftc -Onone -D REBUILT kcchecks.swift -o kcchecks` and `codesign --force --options runtime --sign "$SIGN_ID" --identifier de.procession.kcchecks kcchecks`; then `./kcchecks a-sign none` | The start line says `build: rebuilt` and the same designated requirement as before. `HANDLE READ … after 0.0 s`, `SIGNED A …`, **no dialog**. If a dialog appears, the access list is bound to the hash of the first build and not to the identity: write down the requirement both builds printed | |
| K6 | `./kcchecks a-delete none`; then `./kcchecks a-sign none`, `./kcchecks-other a-sign none`, and K4's command | `DELETED A …` and the line that the handle was never written to a file or to standard output. Then **"not found" three times** (code -25300 from the two programs; "could not be found" from `security`), no dialog | |
| K7 | The same for a key **with** user presence: `./kcchecks a-make presence`; `./kcchecks a-sign presence` and touch; then `./kcchecks-other a-sign presence` and **Deny** | For `kcchecks`: no keychain dialog, **one** presence prompt for the signature, `SIGNED A …`. For `kcchecks-other`: the keychain dialog comes **before** any presence prompt; after Deny, `HANDLE NOT READ` and no presence prompt | |

**Way B.** If K8 is refused, way B would need an entitlement for the access
group; for a command line program that means a bundle and a provisioning
profile that you make in your developer account. That is information, not
a step: K8's refusal alone is the finding, and K9 to K11 are then left
out.

| # | Do | Expected | What happened |
|---|---|---|---|
| K8 | `./kcchecks b-make none` | `MAKE B REFUSED …` with `code=-34018` and words about a missing entitlement. **That alone is the finding.** Copy status and message | |
| K9 | Only if K8 printed `MADE B`: `./kcchecks b-sign none` | `SIGNED B …`, no prompt | |
| K10 | Only then: `./kcchecks-other b-sign none` | `KEY NOT FOUND`, **no dialog** | |
| K11 | Only then: `./kcchecks b-delete none`, then `./kcchecks b-sign none` | `DELETED B …`, then `KEY NOT FOUND` | |

### 8.3 Clean-up

```
./kcchecks remove-all
rm -f kcchecks kcchecks-other
```

`remove-all` removes every keychain item and key with the test prefix and
prints one `REMOVED …` line for each, then how many in all. Run it before
the `rm`. After K6 and K7 it should find one item left (the key with
presence) and remove it. If it should ask in a keychain dialog (it can if
K5 came out wrong), this does the same from Terminal:

```
security delete-generic-password -s procession-kcchecks-test -a procession-kcchecks-test-presence
security delete-generic-password -s procession-kcchecks-test -a procession-kcchecks-test-none
```

What the checks leave if you stop half way:

| Step | Leaves | Removed by |
|---|---|---|
| build | the files `kcchecks`, `kcchecks-other` here | the `rm` line; `make kc-clean` |
| `a-make` | a Secure Enclave key, and one generic password item in your **login keychain**: service `procession-kcchecks-test`, account `procession-kcchecks-test-none` or `-presence`. Visible in Keychain Access | `remove-all` |
| a dialog answered with "Always Allow" (the table says never) | an entry for the other program in that item's access list | deleting the item |
| `b-make`, only if K8 was not refused | a Secure Enclave key listed in the data protection keychain under the access group `<team>.procession-kcchecks-test` | `remove-all` |

Nothing else is made: no file, no setting. With an item removed, its
handle is gone and the Secure Enclave key behind it cannot be used again.

### 8.4 The commands in order

```
cd crates/p-ledge/proposals/stage2-mac-checks

# build
security find-identity -v -p codesigning
SIGN_ID='the text between the quotes of the line you picked'
swiftc -Onone kcchecks.swift -o kcchecks
swiftc -Onone -D OTHER kcchecks.swift -o kcchecks-other
codesign --force --options runtime --sign "$SIGN_ID" --identifier de.procession.kcchecks kcchecks
codesign --force --sign - --identifier de.procession.kcchecks-other kcchecks-other

# K1   expected: no dialog
./kcchecks a-make none
./kcchecks a-sign none
# K2   expected: a keychain dialog; press Deny; note its text and buttons
./kcchecks-other a-sign none
# K3   look for "Always Allow"; press Deny
./kcchecks-other a-sign none
# K4   expected: the same dialog; press Deny
security find-generic-password -s procession-kcchecks-test -a procession-kcchecks-test-none -w
# K5   expected: no dialog
swiftc -Onone -D REBUILT kcchecks.swift -o kcchecks
codesign --force --options runtime --sign "$SIGN_ID" --identifier de.procession.kcchecks kcchecks
./kcchecks a-sign none
# K6   expected: deleted, then "not found" three times
./kcchecks a-delete none
./kcchecks a-sign none
./kcchecks-other a-sign none
security find-generic-password -s procession-kcchecks-test -a procession-kcchecks-test-none -w
# K7   expected: one presence prompt for kcchecks; for the other, the keychain dialog first (Deny)
./kcchecks a-make presence
./kcchecks a-sign presence
./kcchecks-other a-sign presence
# K8   expected: refused, code -34018. If refused, skip K9 to K11
./kcchecks b-make none
# K9
./kcchecks b-sign none
# K10
./kcchecks-other b-sign none
# K11
./kcchecks b-delete none
./kcchecks b-sign none

# clean-up
./kcchecks remove-all
rm -f kcchecks kcchecks-other
```

### 8.5 What was done by the author, and what is not verified

- **Type-checked:** `swiftc -typecheck kcchecks.swift`, and with `-D
  OTHER`, `-D SAMETEAM`, `-D REBUILT`: exit 0 each time, with exactly two
  warnings each, both that a call is deprecated since macOS 10.10 "with
  SecKeychain": `SecTrustedApplicationCreateFromPath` and `SecAccessCreate`.
  Never built into a binary, never signed, never run.
- **The two deprecated calls are a finding in themselves.** An access list
  that names a program is made with the old keychain interface, which
  Apple has marked as deprecated for years and still ships. Way A as the
  list describes it rests on that interface. (Without those two calls a new
  item gets the system's default access list, which I believe is the same
  one entry; the program sets it explicitly so that nothing rests on a
  default.)
- **The designated requirement is printed, not set, by the program.** A
  program cannot hand the keychain a requirement text through a public
  call that I know of; the access list takes "this program" and the system
  records the program's designated requirement. That requirement comes from
  the signature. For code signed with a Developer ID it names the
  identifier and the team, not the build, which is why K5 is expected to
  pass. If you want it stated at signing time and not left to `codesign`'s
  default, the `codesign` line takes `-r='designated => …'`; I did not put
  that in, because the text needs your team identifier and the default is
  expected to be the same.
- **Not verified**, from memory and not looked up: everything in the
  "Expected" column; the numbers -25300 (not found) and -34018 (missing
  entitlement); that a bare signed command line program is refused in K8.
  If a row comes out otherwise, the row is right and this text is wrong.

### 8.6 Optional, after K11

Not in the designer's list. Nothing depends on them; leave them out if the
sitting is over.

| # | Do | What it would tell | What happened |
|---|---|---|---|
| X1 | `make kc-sameteam SIGN_ID="$SIGN_ID"`, then with a key made as in K1: `./kcchecks-sameteam a-sign none` (Deny if asked) | Whether another program signed with **your own identity** under another identifier is asked or let in. "Let in" would mean every program of yours can use pledge's keys | |
| X2 | With a key made as in K1: `./kcchecks-other a-sign none` and press **Allow** (once, not "Always Allow"); then the same line again | Whether "Allow" holds for one reading only | |
| X3 | Way B with the entitlement, only if K8 was refused and you want to see it work: an App ID `de.procession.kcchecks` and a macOS provisioning profile for it in your developer account (Developer ID type), then `make kc-bundle SIGN_ID="$SIGN_ID" TEAM_ID=<ten characters> PROFILE=<the .provisionprofile file>` and K8 to K11 with `./KCChecks.app/Contents/MacOS/kcchecks` in the place of `./kcchecks` | Whether way B can be had at all for a program like pledge's key holder, and at what price. Untried in every part: the bundle's layout, the three entitlements the Makefile writes, and whether a bundle's program started from a Terminal counts as the bundle. Remove with `./KCChecks.app/Contents/MacOS/kcchecks remove-all` **before** `make kc-clean`; the App ID and the profile stay in your account until you delete them there | |
| X4 | The hardened runtime, which `../../doc/keys-on-a-mac.md` (section 5, point 7) counts on and no other check covers. Uses the two programs as built in 8.1; no key is made or used (without a verb the program prints its signature and its usage, and stops). **A library by environment variable:** `printf '#include <unistd.h>\n__attribute__((constructor)) static void injected(void) { write(2, "INJECTED\\n", 9); }\n' > inject.c`, then `clang -dynamiclib inject.c -o inject.dylib`, then `DYLD_INSERT_LIBRARIES="$PWD/inject.dylib" ./kcchecks-other` and `DYLD_INSERT_LIBRARIES="$PWD/inject.dylib" ./kcchecks`. **A debugger:** `lldb --batch -o "process launch" ./kcchecks-other` and `lldb --batch -o "process launch" ./kcchecks` (the system may first ask once for permission to use developer tools; that is not the finding). Afterwards `rm -f inject.c inject.dylib` | For `kcchecks-other` (ad hoc, no hardened runtime), the control: the line `INJECTED` appears before the program's own lines, and `lldb` runs it to its usage text. For `kcchecks` (your identity, `--options runtime`): **no** `INJECTED` line, and `lldb` reports that it could not launch or attach. If `kcchecks` shows `INJECTED` or runs under `lldb`, the hardened runtime does not protect a program signed this way, and attack 4 of that document stands open. Untried: I did not compile the library or run either line | |
