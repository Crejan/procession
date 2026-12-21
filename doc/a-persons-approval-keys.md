# A person's approval keys and pledge's configuration

*Runbook.*

How a person sets `pledge` up for a site: with `pledge setup` from what an
administrator sends (section 1), or by hand (sections 2 to 5), what
each of the four keys is for, what a hosting site has to be given, and the whole
`config.json` of `pledge` for a site with a broker. The terms are those of
[`approvals.md`](approvals.md); the formats are in
[`approval-formats.md`](approval-formats.md); the paths and modes of the
guests are in [`mvp-install.md`](mvp-install.md). It is written from the code
and from those documents; section 8 says what that means.

## 1. With `pledge setup`

The administrator sends two things: a file `<person>-<site>.pledge` (the site
bundle) and, by another channel, a one-time code of four groups of four
characters. Section 2 says where `pledge` comes from and what it needs.

In one terminal, left open:

```
pledge serve
```

In a second one, with the bundle where it was saved:

```
pledge setup ~/Downloads/kim-harbor.pledge
```

It asks for the code:

```
One-time code (it is not shown):
pledge: a question is asked in the terminal of pledge serve: answer it there, within 60 seconds
```

Nothing appears while the code is typed. Upper or lower case, with hyphens,
with spaces or without: all the same. The terminal of `pledge serve` then
shows (the values of the example bundle):

```
pledge: presence check
  set up pledge for kim at the site harbor: make the keys confirmed, automatic, delegation and connection
    site: harbor
    person: kim
    broker: page.example:8443 (TLS name page.example)
    TLS root: CC:D6:71:97:64:67:5F:AB:F9:13:8F:C6:46:95:F4:2C:07:21:FF:D6:B5:C4:5A:BC:C7:74:A3:29:8E:D0:96:5F
    approvals CA: SHA256:9yZrV32hcySsDjcxxPflrjN+dSVFdX4OJY4BRi1xCXM
    SSH CA: SHA256:y1054pQV/92oJHyxC0+CV/lY6ubjfeAiSN0ItuUgNtQ
Allow? [y/N]
```

Read the site, the person and the broker, and answer `y`. If any of it is not
what was expected, answer nothing and ask the administrator. Where
`config.json` names a key holder (section 5, "On a Mac"), the system's prompt
follows the `y`, with the first line of the question as its words, and the
touch or the login password is needed too; the four keys are then made by the
key holder, as P-256 keys. The second terminal then says:

```
pledge is set up for kim at the site harbor.
Send this file to the administrator: /Users/kim/Downloads/kim-harbor.enrolment
The site has pinned the release release-2026-12-01; this is pledge 0.0.0 (no release, built from 0123456789ab). Ask the administrator which to install.
To have SSH ask pledge for its keys, put this line into ~/.ssh/config, under the hosts pledge is for (pledge writes nothing there): IdentityAgent "/var/folders/ab/cdef0123456789/T/pledge/agent.sock"
Registering pact with Claude Code, running: /opt/homebrew/bin/claude mcp add --scope user approvals -- pact stdio --socket /Users/kim/.pact/work.sock
```

The third line comes only if the pinned release is another one than this
pledge. Where no program `claude` is on the `PATH`, the last line gives the
command instead. Send the enrolment file back to the administrator; it holds
public keys and no secret. `pledge serve` goes on running: it connects to the
broker by itself, about once a minute, and is refused there until the
administrator has entered the keys. What the administrator relies on in taking
them: a setup or a passed-on key is as safe as the person's account at that
moment, since a program of that account can put keys of its own in their
place, and neither the one-time code's tag nor a comparison in person shows it
(`crates/p-ledge/SPEC.md`, section 7, "Who answers on `control.sock`").

The line about SSH is for a person who has login keys in pledge, the `shared`
and `bound` ones of section 3: no others are on that socket, and nothing else on
this page uses it. The path is that of the socket `pledge serve` has.

```
pledge status
```

shows the person, the site, the four keys, whether pledge is connected, and the
path of the SSH agent socket.

**Hosts and services come by themselves.** Once pledge is signed in, the broker
carries to it what each service of the site says and signs of itself: its host,
its name, its URL. pledge verifies that against the site's SSH CA from the
bundle and keeps it. `pledge status` lists it:

```
services of the site:
  player@player.example  https://player.example:8444/mcp  entered 2026-11-30T12:00:00Z  the host's certificate is good until 2027-11-30T12:00:00Z
```

An agent is started for all of them, or for those named:

```
pledge agents start --output <bundle file>
pledge agents start --service player@player.example --output <bundle file>
```

At most 256 services go into one start; with more known ones, name those the
task needs. `config.json` needs neither `hosts` nor `services` nor the top-level
`tls_root` for this. What is there by hand stays in force: with `services` in
the file an agent gets those and no entry unless it is named, and a host that
`hosts` names with another key than the site's entry has its requests refused,
which `pledge status` and the terminal of `pledge serve` say. Then ask the
administrator which key is right; if the site's, stop `pledge serve`, take the
host out of `hosts`, start it again.

**When the site pins another release**, the terminal of `pledge serve` says it
once for each release, in the words of the third line above, and `pledge status`
goes on showing it. It stops nothing.

**What `pledge setup` does not do.** It replaces no key and overwrites no
setting of another person, site, broker or anchor; the person's own members of
`config.json` (`hosts`, `services`, `tls_root`, `deadline_seconds`,
`max_waiting`, `service_group`) stay. Each refusal says what to do. The order
of what it does, and what a failure leaves, is `crates/p-ledge/SPEC.md`,
section 7.

**One account, one site.** The state directory is the account's
(`~/Library/Application Support/pledge` on a Mac, `crates/p-ledge/src/paths.rs`),
and with it `config.json`, `own-keys.json` and the record; `pledge serve` takes
one configuration, with one person and one broker. So a person with a second
site cannot add it by running `pledge setup` with that site's bundle in the same
account: it is refused with `config.json is of another site` (or another
person's, another broker, another anchor), and nothing is made. What can be
done at this commit: stop `pledge serve`, move `config.json` away, start it and
run the command again, which makes the account serve the new site and ends the
approvals of the old one (the old site is served again only by a setup from its
bundle and an enrolment by its administrator, which is refused in turn while
`config.json` names the new site). Where the account's pledge made keys in the
key holder for the old site already, that is not enough: its four keys are
there, and the setup is refused with `there are keys already` until they are
retired, which deletes them. Not built: two sites in one state, or a pledge
that serves the one site or the other as the person chooses. A `pledge serve`
started by hand on a state directory of its own is not a form this page offers;
it has not been run for a second site, and that preserve (which asks pledge's
Mach service `de.c-it-work.procession.pledge.target`, declared by the package's
launch agent, `crates/p-ledge/mac/service/serve.plist.in`) would reach such a
pledge was not shown. The steps for a Mac, with what
the move loses and keeps and the read-only checks before it, are in
`ci/hand-test/README.md`, "A Mac whose site backup is new", the note under
step 10 and the checks before step 1.

**The form: one site per macOS account.** A person who is a person at two sites
on one Mac gives each site an account of its own: the daily account (an
administrator) serves one, and a new standard account serves the other. The
Mac side is one script, `crates/p-ledge/mac/person/site-account.sh`, and its
page `crates/p-ledge/doc/a-site-per-account-on-a-mac.md`, which has the order
and the one step that cannot be undone (the converge of the first site's broker
after the enrolment from the new account). Its cost is that everything a person
uses pledge for at a site serves only work done in the account that holds that
site's pledge: the approvals that need the person (asked in that account's
session, with nothing that tells the other account), the agents and pact, the
SSH agent and the person's own logins, the VPN profile, and preserve's backup of
that account's home. A terminal in the other account reaches no host of that site
through pledge. Against a program of the other account that has no `sudo` the
separation is real; against that account's administrator it is organisational (an
administrator is root, and on a Mac where it holds the team's identity it can sign
a pledge that reaches the other account's keys). What was never observed on a Mac,
among it what the key holder does in a session that is not in front, the page lists.

**A site with a VPN.** `pledge setup` from a bundle with a VPN also makes the
VPN key, where pledge holds none, in `vpn/key.pk8` of its state directory under
every form of keys, and puts its signing request into the enrolment file; the
question and what the second terminal says name it. The same command later
sends a request over the same key. A first setup where a VPN key is there is
refused until `pledge keys retire vpn` has deleted it (a key kept across it
could be another person's). The VPN key lies in that file under every form of
keys, also where `config.json` names a key holder (as the release for a Mac
does): the holder makes the four approval keys and is never asked about the VPN
key. The administrator returns the certificate as `<person>-<site>.vpn`: run
`pledge vpn take FILE` with `pledge serve` running, and pledge checks it and keeps it. On a Mac it writes the
site's VPN profile then, and writes it again after each
renewal: at 40 of the certificate's 60 days `pledge serve` renews it at the
site's signer, and its terminal says that a renewed profile waits. Run `pledge
vpn profile` to open it in System Settings and install it there; `pledge status`
shows that it waits. A renewal the signer refuses is said once and not tried
again: enrol again, with a new bundle and one-time code, as after an expiry.

### After an expiry: the same command, the same keys

When what the site gave has expired, the administrator invites the person again
and sends what the first time was sent: a bundle and, by another channel, a
one-time code. Nothing is retired and nothing is made beforehand. The first
enrolment file is moved away if it still lies where the bundle is saved: the
new one has the same name, and no file is replaced. With `pledge serve` running:

```
pledge setup ~/Downloads/kim-harbor.pledge
```

Because pledge is set up for this person and this site already, the question in
the terminal of `pledge serve` is another one:

```
pledge: presence check
  name the four existing keys of kim to the site harbor again: confirmed, automatic, delegation and connection; none is made
    site: harbor
    person: kim
    broker: page.example:8443 (TLS name page.example)
    TLS root: CC:D6:71:97:64:67:5F:AB:F9:13:8F:C6:46:95:F4:2C:07:21:FF:D6:B5:C4:5A:BC:C7:74:A3:29:8E:D0:96:5F
    approvals CA: SHA256:9yZrV32hcySsDjcxxPflrjN+dSVFdX4OJY4BRi1xCXM
    SSH CA: SHA256:y1054pQV/92oJHyxC0+CV/lY6ubjfeAiSN0ItuUgNtQ
    confirmed key: SHA256:<43 characters>
    automatic key: SHA256:<43 characters>
    delegation key: SHA256:<43 characters>
    connection key: SHA256:<43 characters>
Allow? [y/N]
```

If it begins with `set up pledge for` instead, pledge has no keys (another
state directory, another machine): answer nothing and find out why. After `y`
the second terminal says:

```
Nothing was made: pledge is set up for kim at the site harbor already, and the request names the four keys there are.
Send this file to the administrator, who enrols you again: /Users/kim/Downloads/kim-harbor.enrolment
To have SSH ask pledge for its keys, put this line into ~/.ssh/config, under the hosts pledge is for (pledge writes nothing there): IdentityAgent "/var/folders/ab/cdef0123456789/T/pledge/agent.sock"
pact was not registered with Claude Code again. If it has to be, run: claude mcp add --scope user approvals -- pact stdio --socket ~/.pact/work.sock
```

Keys and `config.json` are what they were. The same way makes a **lost
enrolment file** again: the same bundle and code, as long as the bundle has not
expired and the administrator has not taken an enrolment for it.

It is refused, and nothing is asked, where pledge is not set up as the bundle
says:

| What it says | What to do |
|---|---|
| there are keys already, and this pledge is not one that is set up | one of the four is missing, or there are two of one, or `config.json` has no person or broker (a setup that could not be finished): retire each key it lists with `pledge keys retire`, with `pledge serve` running, and run the command again. New keys are made |
| `broker` in config.json has no `site` or no `ssh_ca` | a configuration written by hand: ask the administrator for both, stop `pledge serve`, add them (section 5), start it, run the command again |
| one of the four keys has ended or is blocked by the broker | `pledge status` shows which. Ask the administrator why; to begin anew, retire all four and run the command again |
| the keys changed while the question was open | look at them with `pledge status`, and run the command again |
| config.json is another person's, of another site, names another broker, an anchor is another one | as in a first setup: the words say what to do. Keys are not named to a site they were not made for |

**The fallback.** Hosts and services by hand, as in section 5, are for a site
without an SSH CA, for a service that does not enter itself at the broker, and
for a service on the person's own machine.

## 2. By hand: make the four keys

The way without a bundle, and the fallback. Sections 2 to 5 are one path: the
keys, the lines, the site, `config.json`.

On the person's own machine. A Mac takes `pledge` from the darwin archive of a
release (`mvp-install.md`, section 2, "The person's Mac"); elsewhere it is
built from a checkout of the repository:

```
cargo build --release -p p-ledge
```

The program is `target/release/pledge`. It needs `/usr/bin/ssh-keygen`, owned
by root and not writable by group or others; `pledge serve` refuses to start
without it (`crates/p-ledge/SPEC.md`, section 3).

State is under the state directory: on macOS
`~/Library/Application Support/pledge`, with `--state-dir` another one
(`crates/p-ledge/src/paths.rs`). The configuration is `config.json` in it; the
keys are in `keys/`.

**The keys come before the `broker` member.** With a `broker` member in
`config.json` and no key of the purpose `connection`, `pledge serve` runs without
the link to the broker and says so:

```
pledge: a broker is configured and no connection key counts: pledge runs without the link to the broker, and starts no agent. Run `pledge keys create connection`, give its public part to an administrator and start pledge serve again. Where none of the four purposes has a key, `pledge setup` makes them and connects without a new start
```

(`start_broker_link` in `crates/p-ledge/src/serve.rs`.) With a `broker` member
and no `person` it refuses to start: ``a broker is configured but no person is: set `person` in config.json``.
This page makes the keys with a `config.json` that has no `broker` member yet, or
none at all; section 5 is written after the keys.

Start pledge in one terminal and leave it open:

```
pledge serve
```

It prints on standard error a warning that the form is for development (the
keys are in files, nothing protects them against what runs as the same user,
a presence check is a question on this terminal), and then
`pledge: serving. SSH agent socket: <path>`.

In a second terminal, one command for each of the four purposes:

```
pledge keys create delegation
pledge keys create confirmed
pledge keys create automatic
pledge keys create connection
```

Each command waits for a presence check, which is asked in the terminal of
`pledge serve` as a question of the form `make the confirmed key, for
approvals the person was asked for (never offered on the SSH agent socket)`
(the words differ by purpose: `approvals in mode automatic`, `signing in to the
broker`, `an agent's certificate`). The person answers there. A refusal, or no
answer within 60 seconds, ends the command with `presence-denied`. When it is answered
yes, the command prints one line, the public key line:

```
ssh-ed25519 <base64> pledge confirmed
```

The comment is `pledge <purpose>`. The type is Ed25519 unless `--type
ecdsa-p256` is given. A second `create` of a purpose that already has a key
ends with `already-exists`: there is one key per purpose.

Each key is two files in `keys/`, `<id>.pk8` (the private key) and `<id>.meta`,
both mode 0600 in a directory of mode 0700; `<id>` is the fingerprint without
`SHA256:`, with `/` and `+` replaced by `_` (`crates/p-ledge/src/holder.rs`).
Nothing is copied, printed or moved of the `.pk8` files. pledge writes down
each key it makes in `own-keys.json` in the state directory, and uses and
names no other (`crates/p-ledge/SPEC.md`, section 2). That file is never made
again from the record: without it, no key that is there counts, and `pledge
keys list` shows each as `not-own`.

A state left by the builds `release-2026-12-01` and
`mac-unsigned-release-2026-12-01`, or older ones, has no `own-keys.json`, so
its keys are over: withdraw each with `pledge keys retire`, make new ones
(`pledge setup`, or the commands above), and have the administrator enter the
new ones and block the old. That is for a pledge that keeps keys in files. A
release's pledge for a Mac never reads `keys/`: it does not list those files,
cannot retire them, moves and removes none of them, and makes its keys in the
key holder (section 5, "On a Mac"); its `config.json` is read as it stands. If `config.json` names a broker, `pledge serve`
runs without the link to it: `pledge setup` connects on the running pledge;
whoever makes the keys with `pledge keys create` starts pledge again afterwards.

Where `config.json` names a key holder (section 5, "On a Mac"), there is no
`keys/` directory: the keys are made and kept by the key holder, the presence
check of each `create` is the system's prompt with the question as its words,
and the type is P-256, the only one such a holder makes (`--type ed25519` is
refused with `bad-arguments`).

With the keys in files the keys protect nothing against the user who runs
pledge: any program that runs as that user can read them and sign with them,
as `crates/p-ledge/SPEC.md` says of the development form.

### Read and check the four lines

```
pledge keys list
```

prints one line per key: the purpose, the fingerprint, the public line. Under
each stands a second, indented line: whether the key asks the person at every
signature (`presence`, or `none`, which every key in files is), and how it
stands. A key stands as `usable`; as `ended` when the key holder no longer
signs with it; or as `not-own` when the key holder lists it and pledge did
not make it. Only a `usable` key is offered, used or named to a site; a
`not-own` one is deleted with `pledge keys retire`. Exactly one line of each
of `confirmed`, `automatic`, `delegation` and `connection` belongs to the
block; a `shared` or `bound` key may be listed too and is not part of it. For
each line:

- Put the public line (type, base64, comment) into a file and run
  `ssh-keygen -l -f <file>`; the fingerprint must be the one `pledge keys list`
  printed for that purpose.
- The type is `ssh-ed25519` or `ecdsa-sha2-nistp256`. Nothing else is accepted
  by pledge, by the broker or by the shared checks (`SUPPORTED_KEYS` in
  `crates/p-act/src/sign.rs`; the broker reads the site file's keys with the
  same parser).
- The four are four different keys: the broker's reader refuses a person whose
  four keys are not (`crates/p-age/src/site.rs`).
- None of the four is equal to a key the person logs in with.

Public lines are not secret.

## 3. What the four are

One key for each purpose (`crates/p-ledge/SPEC.md`, section 2; the formats in
`approval-formats.md`):

| Purpose | What it signs or proves | Certified |
|---|---|---|
| `confirmed` | approvals the person was asked for | yes, principal `<person>:confirmed` |
| `automatic` | approvals in mode `automatic` | yes, principal `<person>:automatic` |
| `delegation` | the certificates pledge issues for an agent's key | no; the broker knows its bare public half |
| `connection` | pledge's sign-in to the broker | no; the broker knows its bare public half |

Only `confirmed` and `automatic` are certified, by the site's approvals CA, so
that a service tells a confirmed approval from an automatic one by the name in
the certificate. The principals are `<person>:confirmed` and
`<person>:automatic` and nothing else (`check_approval_certificate` in
`crates/p-act/src/sign.rs`).

pledge's SSH login keys, the `shared` and the `bound` ones, are not among the
four. They are offered on pledge's SSH agent socket and go wherever the person
logs in. The four are not offered on that socket.

## 4. What the hosting site needs

This section states what a site built on the deployment project fundament
does, as it was confirmed by the hosting site c-it-work; it is not procession's
contract, and the site's own README is the place that has the steps.

- It is given the four whole OpenSSH public lines of each person, one per
  purpose.
- The type is `ssh-ed25519` or `ecdsa-sha2-nistp256` only. A printable comment
  is accepted and dropped.
- It refuses two purposes with one key, and a key that is equal to a login key
  of a person or to another public half the site holds.
- At a converge of the broker, the site certifies the `confirmed` and the
  `automatic` key with its approvals CA, with the principals
  `<person>:confirmed` and `<person>:automatic`, valid for 90 days and renewed
  when fewer than 60 remain, and installs the certificates on the broker. All
  four lines go bare into the broker's site file.
- The lines are read at a converge of the broker only.
- The CA's public half must be committed before that converge, because the
  converge refuses a checkout with uncommitted files.

What the administrator relies on in taking the four lines: a setup or a
passed-on key is as safe as the person's account at that moment, since a
program of that account can put keys of its own in their place, and neither
the one-time code's tag nor a comparison in person shows it
(`crates/p-ledge/SPEC.md`, section 7, "Who answers on `control.sock`").

What procession itself fixes of this:

- The broker's site file has four members for each person, `confirmed`,
  `automatic`, `delegation` and `connection`, each `{"key": "<line>",
  "verified_on": "YYYY-MM-DD"}` with `verified_on` optional
  (`crates/p-age/src/site.rs`; `crates/p-age/contrib/site.json` is the example).
  A person with fewer, or with two equal, is refused.
- `page` reads the certificates from the directory named by the `certificates`
  setting of its settings file: the files whose names end in `-cert.pub`, in
  `mvp-install.md` the directory `/etc/page/certificates/` with files
  `<login>-<purpose>-cert.pub`. pledge reads no certificate file: the broker
  sends the person's current certificates, and pledge accepts one only when the
  signature of the approvals CA verifies, the certified key is its own key of
  that purpose, and the name is `<person>:confirmed` or `<person>:automatic`.

## 5. The whole `config.json`

After the four public lines are with the site, and the site has the broker
running, the person writes `config.json` in the state directory, with the
`broker` member, and starts `pledge serve` again: the file is read once, at
start. The example below has every member but the two of "On a Mac" below;
the shipped file `crates/p-ledge/contrib/config.json` is the same shape with
test values. The names are placeholders and `<...>` stands for what the site
gives.

```json
{
  "person": "kim",
  "hosts": [
    {"host": "player.example", "key": "ssh-ed25519 <base64> <comment>"}
  ],
  "services": [
    {"host": "player.example", "name": "player", "url": "https://player.example:8444/mcp"}
  ],
  "tls_root": "-----BEGIN CERTIFICATE-----\n ... \n-----END CERTIFICATE-----\n",
  "deadline_seconds": 120,
  "max_waiting": 5,
  "service_group": "rt-users",
  "broker": {
    "address": "broker.example:8443",
    "server_name": "broker.example",
    "tls_root": "-----BEGIN CERTIFICATE-----\n ... \n-----END CERTIFICATE-----\n",
    "site_ca": "ssh-ed25519 <base64> <comment>",
    "ssh_ca": "ssh-ed25519 <base64> <comment>",
    "site": "harbor"
  }
}
```

Every member is optional in the reader, and an unknown member is refused. What
each means and what is checked (`crates/p-ledge/src/config.rs`):

| Member | Meaning | Checked |
|---|---|---|
| `person` | who this pledge is for; without it no delegation can be issued, and with a `broker` member pledge does not start | a login: 1 to 32 characters `[a-z_][a-z0-9_-]` |
| `hosts` | the hosts the person tells pledge of by hand, a list of `{host, key}`: the fallback where the site's entries name none (section 1). Another key than an entry's for the same host refuses its requests | `host` a name of `[A-Za-z0-9._-]`, at most 64; `key` an OpenSSH public key line, text, of Ed25519 or ECDSA P-256 |
| `services` | the services an agent started here may reach, a list of `{host, name, url}`; with none, those the site's entries name | `host` as above; `name` not empty; `url` is `https` to a DNS name, or `http` to a loopback address literal, no credentials. The path is part of the URL: pact posts to it as given and a service answers only `/mcp` |
| `tls_root` | the TLS root for the `https` services named by hand, as PEM text, not a path; pact's bundle needs it if one is `https`. For services from entries it is `broker.tls_root` | none in the reader |
| `deadline_seconds` | the deadline an agent is told to give its calls; 120 if absent | 1 to 600 |
| `max_waiting` | requests of one agent that may wait at once; 5 if absent | at least 1 |
| `service_group` | an operating system group that may use `service.sock`; with it the socket directory is 0710 and the socket 0660, of that group | the group must exist, or `pledge serve` refuses to start |
| `broker` | the broker; without it pledge makes no connection | the members below |
| `broker.address` | `host:port` | a non-empty host and a port that is a number |
| `broker.server_name` | the name the broker's certificate must have; the host part of `address` if absent | a name without white space |
| `broker.tls_root` | the site's TLS root, PEM text, not a path: the only anchor for reaching the broker | one or more PEM certificates and nothing else; the key of `site_ca` must not be in any of them |
| `broker.site_ca` | the approvals CA's public key line, text, not a path: the anchor for who signed what | an Ed25519 or ECDSA P-256 key line; not the TLS root's key |
| `broker.ssh_ca` | the site's SSH CA's public key line, text; optional, but `pledge setup` after an expiry needs it and `site`. Without it pledge uses no service's entry | an Ed25519 or ECDSA P-256 key line; neither the TLS root's key nor `site_ca` |
| `broker.site` | the site's name; optional. Shown by `pledge status`, and compared by `pledge setup` | the site's name as a site bundle has it (`approval-formats.md`, section 10) |
| `key_holder` | the program that holds the keys ("On a Mac", below); without it the keys are in files | an absolute path; when `pledge serve` starts: a program owned by root that group and others cannot write, in directories of which the same holds, that starts and speaks the key holder protocol. Else pledge does not start |
| `dialog` | the program that shows a request in a window; without it a request is asked on the terminal | as `key_holder`, and only together with it |

The file is read by the shared settings reader: a regular file, owned by root
or the running user, with no write bit for group or others, one JSON object, no
member twice, no byte order mark, at most 1 MiB. Without a file the
configuration is empty.

### On a Mac

Two more members choose where the keys are and how a request is shown
(`crates/p-ledge/SPEC.md`, section 8, "What `config.json` chooses"):

```json
{
  "key_holder": "/usr/local/libexec/pledge/pledge-key-holder",
  "dialog": "/usr/local/libexec/pledge/pledge-dialog"
}
```

The paths are examples: where a release installs the two programs is not
fixed yet. `key_holder` names the key holder for a Mac
([`holder-for-a-mac.md`](../crates/p-ledge/doc/holder-for-a-mac.md)):
`pledge serve` starts it twice, the keys are made in the Secure Enclave and
kept in the keychain, and a presence check is the system's prompt for Touch
ID or the login password. `dialog` names the program whose window shows a
request beside that prompt
([`dialog-for-a-mac.md`](../crates/p-ledge/doc/dialog-for-a-mac.md)); the
window can only decline, and the touch is the yes. Every other question
(a setup, `pledge agents start`, an unknown program on the SSH agent socket)
is still asked in the terminal of `pledge serve`, and the prompt follows it.

Nothing else chooses this: no option, no variable of the environment, no
request. A program that is named and cannot be started stops `pledge serve`
with the reason; pledge never starts with keys in files instead. The keys of
the two forms are different keys: a pledge that had keys in files has none in
the key holder, and is set up anew, with a new enrolment. That setup is a
first setup only where `config.json` names no other person and no broker; where
it names another site it is refused (section 1, "One account, one site").

So the TLS root (twice) and the CA are values in the file, as text; the state
directory holds no path to a certificate. The `site_ca` is a key line and the
`tls_root` is PEM certificates, and pledge refuses a configuration in which
the key of `site_ca` is found in a certificate of the `broker.tls_root`
(`anchors_distinct` in `crates/p-act/src/anchors.rs`).

### A delegation for a task

A delegation is for the services it was started with and no other: pledge
refuses a request for any other service with `service-not-delegated` and asks
nobody, also for what would have passed unasked
([the ADR](adr/a-delegation-is-for-the-services-it-was-issued-with.md)). So
start the agent for a task with a delegation fitted to it: its services the
task's hosts (each `--service` replaces the `services` of `config.json` for
this delegation; `--service <name>@<host>` names one the site's entries have),
the automatic ceiling `internal,none,none`, so that reads
pass unasked and anything that changes something is asked, and a validity of
hours:

```
pledge agents start --service <host-a>/<service>=<url-a> --service <host-b>/<service>=<url-b> \
  --automatic internal,none,none --valid 2h --output <bundle file>
```

The question in the terminal of `pledge serve` lists the services grouped by
name (`probe on 2 hosts: <host-a>, <host-b>`), and `pledge agents list` shows
them for each delegation. A delegation started before pledge kept its
services is for none; `pledge agents list` says so, and the agent is started
again.

## 6. What the person sees when it works

`pledge status` says whether pledge is connected and since when. Otherwise
nothing is stated for the success of the sign-in: the code of `pledge serve` prints
nothing when the connection to the broker is made. It prints what goes wrong,
for example `pledge: cannot reach the broker: <error>` and `pledge: <reason>;
trying again in about N seconds`, and, for a sign-in the broker does not accept,
a line that asks the person to ask an administrator whether they are still
active and whether the connection key is the one the site holds
(`crates/p-ledge/src/broker_link.rs`). What a person
looks at to see the standing is not stated here; `mvp-install.md` (section 11)
says that pledge says it is connected and shows the standing, without the
words.

## 7. Where the sources differ

`approval-formats.md` and the SPEC of p-ledge speak of keys in the machine's
key hardware, which makes P-256 keys. The pledge that is built makes keys in
files, Ed25519 by default, unless `config.json` names a key holder (section 5,
"On a Mac"); that form has run against stand-ins only. How the Secure Enclave
keys are kept, and what protects them, is in
[`crates/p-ledge/doc/keys-on-a-mac.md`](../crates/p-ledge/doc/keys-on-a-mac.md).

## 8. Never run

This page is written from the code and the documents. No step of it has been
run on a real site. Section 1 was run by the tests of p-ledge alone, with a
bundle made for them, a broker that is not there and stand-ins for `claude`
and `pact`.
