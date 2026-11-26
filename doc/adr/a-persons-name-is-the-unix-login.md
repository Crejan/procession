---
id: a-persons-name-is-the-unix-login
title: A person's name is the login of their Unix account, in one syntax for every crate
date: 2026-11-24
status: proposed
---

# A person's name is the login of their Unix account, in one syntax for every crate

## Context

The operator's rule of 2026-11-24: the name a person has in the site project
is the name of their Unix account on every host. Nothing stated it, and the
crates checked a person's name by different rules:

- The approval formats, p-act (`text::is_name`), pledge (`config::is_name`)
  and the broker (`site::valid_name`) took 1 to 64 characters of
  `[A-Za-z0-9._-]`, the same rule as for a host's name. `-x`, `..` and
  `Alice` were persons. The rule was written for one use: a name that can
  stand as a principal in an allowed-signers line.
- place took 1 to 64 characters of `[A-Za-z0-9._@-]`, not starting with `-`,
  neither `.` nor `..` (`a-login-is-a-posix-like-name`). The `@` came with
  the option the operator chose for place on 2026-11-23; no reason for it is
  recorded. It fits a name an auth proxy asserts in mail form.
- player will run an approved act as the account the approval names.

A person's name is used as: the principal of a certificate and of an
allowed-signers line, alone and before `:confirmed` and `:automatic`; an
argument of a command (`ssh ... --user <login>`); a part of a path; a word in
a log line and a dialog; the key of a lookup in the host's user database; and,
on the site's side, a word in a sudoers rule.

The site project already has a grammar for a login, confirmed by fundament
on 2026-11-24: its login check is `[a-z_][a-z0-9_-]{0,31}` as a full match,
lower case only, and it is its only definition (`doc/model/people.md`,
"Logins"). A person row has no second name. At its load fundament refuses
every person row whose key is `root`, a distribution's system account
(prefixes `systemd-` and `_`), an account of the product's catalogue, or a
user its roles create under a fixed name. It does not cover users that
distribution packages create, and its uid floor guards uids, not names.

## Decision

- **A person's name is the login of that person's Unix account on every host
  of the site.** A program that needs the account looks the name up in the
  host's user database as it is, with no mapping and no change of case. A name
  that has no account on a host is nobody there.
- **The syntax**: 1 to 32 characters; the first is a lower-case letter or
  `_`; every other is a lower-case letter, a digit, `_` or `-`
  (`[a-z_][a-z0-9_-]{0,31}`, ASCII only). It is the site project's grammar,
  so procession admits exactly the names a site can have.
- **One definition in code**, in p-ermit beside the rule for shown text, used
  by every crate. **One definition in the documents**:
  `doc/approval-formats.md`, section 2; every other document refers to it.
- **Where a name admits a person, it is checked against this syntax**: the
  principal of an agent's certificate and of an approval certificate, the
  person of a sign-in and of a standing, a person of the site file, the
  `person` setting of pledge and of a service in the local form, every login
  that enters place, and the name player resolves to a uid.
- **Where a name only restricts or is read back, the older, wider check
  stays**: blocking and unblocking a person at the broker, the broker's
  register read from disk, the names of `directory.json`, removing a sharee
  in place. A name stored before the rule is never rewritten.
- **`@` is not in the syntax.** A proxy that asserts a name in mail form is
  set to assert the login.
- **Not changed**: a host's name (`[A-Za-z0-9._-]`, 1 to 64), a service's
  name, an action, a group's name (each party's present check), a
  delegation's label, the user of an SSH login that pledge's SSH agent
  shows. The names `broker` and `hosts` are not reserved, because the formats keep a
  person apart by the endings `:confirmed` and `:automatic` (decided 2026-11-26).

## Consequences

- No value that passes can be read as an option, a path step, a pattern, a
  separator or a second principal: no leading `-`, no `.`, no `/`, no `@`,
  `:`, `,`, `*`, `?`, `!`, no quote, no space. `.` and `..` cannot occur.
- No two names differ only in case, so a host whose user database ignores
  case cannot give two persons one account.
- A name is never all digits, so no tool reads it as a uid.
- A site whose logins hold a dot, an upper-case letter or more than 32
  characters cannot name those persons until the syntax is widened. The site
  project refuses such a login at load already.
- The agent's certificate narrows: a principal outside the syntax makes the
  call malformed. No member is added and no reader takes a document in a new
  meaning, so `v` stays 1.
- Rows and files written under the wider rules: place names stored logins
  that do not fit once at start and changes none
  (`a-login-is-a-posix-like-name`); the broker refuses a site file with such a
  person whole and keeps the one it holds; pledge refuses to start with such
  a `person` setting and says which member.
- This replaces the syntax of `a-login-is-a-posix-like-name`. Its other
  parts stand: every entrance checks, and old rows are named and can be
  removed.
- What the site project must guarantee is its own: that each person's login
  in the model is the account's name on every host, and that the name it
  writes into the broker's site file and certifies for the person's approval
  keys is that login.
- procession refuses no name for being `root` or a system account (operator's
  decision of 2026-11-26). For p-layer the group named by `user_group` alone
  says who may have changes made; a site that puts `root` into that group lets
  an approved call for the login `root` retune any thread whose four uids are
  0, within that thread's limits.
