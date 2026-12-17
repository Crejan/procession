# porter - specification

The general command service of the approval system: compiled catalogues of
rated commands, offered to agents, each run under its own account. Crate
`p-orter`, binary `porter`. The first catalogue is the city mail, the mailbox
`human` of one city.

The design and the operator's decisions are the ADR draft
[`city-mail-as-a-procession-service`](../../doc/adr/city-mail-as-a-procession-service.md);
how a call is approved is [`doc/approvals.md`](../../doc/approvals.md).

## The service

- `porter serve` is a service of the shared layer (`p_act::service`) in its
  broker form: MCP over HTTPS, requests to the site's broker, the used
  identifiers, the entry in the broker's list. It runs under an account of
  its own and refuses to run as root.
- It performs only for one person, the settings' `person`, checked at
  perform, where the caller is verified. Another person's approved call is
  `refused/not-allowed` and nothing is run.
- It reaches a catalogue's account only as
  `<sudo> -n -u <account> -- <runner> run <catalogue> <verb> [parameter...]`.

## A catalogue

A module of the crate: its tools with a pattern for each position, the
positions a delegation may narrow, a rating per call, the argument vector,
the parser of the command's output and the account it runs as. The settings
switch a compiled catalogue on and give its site values. A new command is a
change of the crate and a release. An action is `<catalogue> <words>`, the
runner's verb the words joined by `-`.

## The runner

`porter run <catalogue> <verb> [parameter...]`, under the catalogue's account.

- Every word after the verb is a parameter. `--config <file>` is read only
  before `run`, which the sudo rule does not allow
  (`contrib/porter.sudoers`).
- It refuses to run as root or as another account than the catalogue's, and
  holds the parameters to the catalogue itself (number, length, pattern, no
  control or bidirectional character). It does not rely on the service.
- It starts a command from an argument vector, never through a shell, with
  an environment it builds itself, for at most 45 s a run.
- stdout is the answer, one JSON record per line, through the rule for
  strings from outside, at most 1 MiB. It writes it only when it exits 0.

| Exit | Meaning | The agent hears |
|---|---|---|
| 0 | done | `done` |
| 3 | certainly nothing was changed: the command was not started, or what comes before it failed | `unavailable` |
| 64 | a rule of the runner refuses; nothing was changed | `refused/not-allowed` |
| 70 | the verb's command was started and there is no good result | `failed` |

sudo's own exit 1 is `unavailable`; anything else is `failed`. `porter serve`,
`check` and `setup` exit 3 on a fault and 64 on a usage error.

## The catalogue `mail`

| Tool | Parameters | Narrowable | Exposure | Damage | Disruption | Result can carry others' text |
|---|---|---|---|---|---|---|
| `mail_inbox` | none | none | `internal` | `none` | `none` | yes |
| `mail_peek` | id | id | `internal` | `none` | `none` | yes |
| `mail_read` | id | id | `internal` | `recoverable` | `none` | yes |
| `mail_mark_read` | id | id | `open` | `recoverable` | `none` | no |
| `mail_send` | to, subject, body | to, subject | `open` | `recoverable` | `brief` | no |
| `mail_reply` | id, to, subject, body | id, to, subject | `open` | `recoverable` | `brief` | no |

The body is the trailing optional positions (`body`, `body_2`, ...), one
paragraph each, joined with a blank line.

| Position | Holds | At most |
|---|---|---|
| id | a prefix and further parts joined by `-`, numbered children after `.`; gc gives no grammar, the store assigns it | 64 bytes |
| to | one address in gc's grammar for an alias: segments of `[A-Za-z0-9_.-]` that begin with a letter or digit, joined by `/` | 64 bytes |
| subject | one line that begins with neither white space nor `-` | 500 bytes, the store's bound for a title |
| body | one line that holds more than white space and `-` | 512 bytes |

**The pattern of the subject keeps the command safe.** gc 1.5.1 hands a
subject to `bd create` as a word of its own, so bd reads one that begins
with `-` as a flag: `--title=...` replaces the subject, `--` turns gc's own
flags into words. A body that is `-` alone is read by bd as "from stdin".

gc runs as `<gc> --city <city> mail ...` with `--json`, in the city's
directory, with `HOME`, `PATH` and `GC_DISABLE_USAGE_METRICS=1` and no other
variable, so that gc takes `human` as the sender of a reply. The runner's
checks:

- The mailbox is always `human`.
- Before `read`, `mark-read` and `reply`, and on the result of `peek`: the
  message is the one asked for and is to `human`.
- `send` passes `--from=human`.
- `reply`: `to` is the sender of the mail replied to. After the reply the new
  message is read back; if its sender is not `human` the call has failed
  (the mail is out).
- gc's `--json` result must be schema version 1, `ok`, without a repeated key
  and of the expected shape; else the call has no result.

An answer is records: `message` (id, from, to, subject, created_at, read,
thread_id, reply_to, body as lines), `summary` after the inbox,
`marked-read`, `sent` (the new message's id).

gc resolves an address when it sends: what is signed, shown and narrowed is
the address as the call gives it, and gc may deliver it under the
recipient's canonical name.

## Settings

`/etc/porter.json` (`contrib/porter.json`), read by the service and the runner;
no secret in it. The shared layer's members and its `broker` block, `url` and
`host_cert` (the entry), and:

| Member | Meaning | Default |
|---|---|---|
| `person` | the one person the service performs for | required |
| `host_key` | the host key `setup` certifies the service's key with | `/etc/ssh/ssh_host_ed25519_key` |
| `sudo` | sudo | `/usr/bin/sudo` |
| `runner` | this program as the sudo rules name it | `/usr/local/bin/porter` |
| `catalogues.mail.account` | the city's account, not root | required |
| `catalogues.mail.home` | its home directory | required |
| `catalogues.mail.city` | the city's directory | required |
| `catalogues.mail.gc` | gc | `/usr/local/bin/gc` |

`listen` defaults to `127.0.0.1:8445`.

## Commands

- `porter serve`, `porter check` (reads what `serve` reads, runs nothing),
  `porter setup [--if-due]` (the service's key and certificate from the host
  key), `porter --version`; each takes `--config <file>` before it.
- Units: `contrib/porter.service`, `contrib/porter-setup.service`,
  `contrib/porter-setup.timer`.

## What a host needs

The binary; the service's account `porter-svc`; `/etc/porter.json`; the sudo rule
of `contrib/porter.sudoers`; the units; the TLS pair from the site's CA; the
approvals CA's public key; the used-identifier directory owned by the service; a
port for agents; outbound TLS to the broker. The unit must not set
`NoNewPrivileges`, which would stop sudo.

sudo logs the command line, so the text of a mail sent or replied stands in
the host's sudo log, and the process list shows it while the command runs.

## Check

`tests/city.rs` drives the service's perform through a `sudo` that is a shell
script to the built runner and real `gc mail` on a throwaway city with a
store of bd and dolt. `PORTER_TESTS_STRICT=1` makes a skip a failure; the sweep
sets it on Linux. It does not run sudo itself or a second account.

## Not built

- A process per catalogue; chosen when a second catalogue comes to a host.
- Narrowing by a delegation: pledge's, not this service's.
