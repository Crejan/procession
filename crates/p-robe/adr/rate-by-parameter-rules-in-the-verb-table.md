---
id: rate-by-parameter-rules-in-the-verb-table
title: A call is rated lower only by typed parameter rules in the verb table
date: 2026-11-11
status: proposed
---
# A call is rated lower only by typed parameter rules in the verb table

## Context

`doc/approvals.md` R4 rates each request for the worst that can happen and
makes rating the service's responsibility. A verb that reads a path is
harmless for `/proc/sys/` and secret for `/etc/shadow`; rating every call at
the verb's worst case asks the person about calls that reveal nothing. R4
allows a lower rating only by a rule that stands beside the action as data.

A path is the hard case. A name checked and then opened can be swapped in
between, a link can lead from an open place to a secret one, and a
directory that others can write lets them plant such a link. Rules kept in
a configuration file could be edited by whoever can edit the host, and the
ratings are the service's word, not the site's.

## Decision

- A row of the verb table may carry a `floor` and a list of typed
  parameters (`path`, `choice`, `number`, `plain`), found by position or by
  `key=`. The rows are Rust constants in `src/table.rs`; there is no
  configuration file for them.
- One generic function, `rate` (`src/rate.rs`), is the only code that reads
  a row's rules. The rating of a call is the worst, on each scale, of the
  floor and every parameter's contribution. A parameter the row does not
  list is not accepted. What cannot be rated is rated at the row's worst.
- A path is matched after it is resolved, by whole components, the longest
  entry winning. The file is opened once and the verb reads that open file.
- Nothing is rated lower under a directory that anyone but its owner or
  root can write: from the directory an entry names down to the file, such
  a directory keeps the call at the row's worst rating.
- Tests over the whole table assert that a row's declared worst rating
  equals the worst derived from its floor and parameters.

## Consequences

- Adding a rule for a verb is a change to the table and its tests, never
  to `rate`.
- The catalogue prints each row's worst rating and its parameter entries,
  so a person reads what an agent may be asked about.
- A link is rated by where it leads, so a link from an open place to a
  secret file is rated secret, and one the other way is rated by the open
  place whose content is read.
- Access lists and mount options are not looked at by the writable-directory
  rule.
- The resolved path of an open file comes from `/proc/self/fd` on Linux and
  from `F_GETPATH` on macOS, where the crate is only built and tested; the
  Linux form is what a host runs.
- The service rates as an unprivileged account and the dispatcher reads as
  root, so the open file cannot be shared between them; how that is closed
  is `dispatcher-rerates-within-the-approved-rating`.
- The lines between `open`, `internal` and `secret` for the first real path
  verbs, and parameter types such as a process id, are still to be set.
