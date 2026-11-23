---
id: preserve-jobs-outlive-their-connection
title: Long operations are the daemon's jobs; closing a connection cancels only what was bound to it
date: 2026-11-18
status: proposed
---

# Long operations are the daemon's jobs; closing a connection cancels only what was bound to it

## Context

preserve's front ends (the command line, the desktop app, a later web view)
are clients of one daemon over a socket. A window is closed, a laptop
sleeps, a second front end opens while the first still runs. If a backup or
a restore were bound to the connection that asked for it, closing a window
would end it halfway, and half a restore is worse than one nobody watches.
A front end built on Atticus's views requires long work to carry an
identifier, progress and a cancel, with closing a connection cancelling only
what was asked as bound to it (`mac-apps-from-atticus-behind-the-sockets`,
requirement 6). A cancel that arrives while the engine stores the snapshot
cannot undo it.

## Decision

- `backup`, `prune`, `check`, `verify`, `reprovision` and `restore` are jobs
  the daemon owns. A job has an identifier, goes on when the connection that
  started it closes, and ends by finishing or by an explicit `cancel {job}`,
  from any connection. A front end that connects later lists the jobs and
  attaches to one.
- Reads (status, listings, browsing, previews) and subscriptions are bound to
  their connection and end with it.
- `cancelled` means no snapshot was written, and it never touches the ledger.
  A cancel that comes after the snapshot is stored ends the job with its real
  outcome and says the cancel came too late; a stored snapshot always updates
  the ledger.
- The job list is kept in memory. One thing about a job is persisted: that it
  began (a start marker), so that a run the daemon did not see end becomes a
  `failed` entry with the cause `interrupted` at the next start.
- When the schedule comes due for a pair while a job for that pair runs, the
  running job counts as that run; it is neither queued nor a failure.

## Consequences

- The daemon quitting stops its jobs, and a restart lists none of them as
  running; what a job completed is in the repository and the ledger.
- Several front ends see the same jobs; a second writing job on a repository
  is answered `busy` and names the job that holds it.
- Data a cancelled run already uploaded stays in the repository for the next
  run or prune.
- The one-shot command line writes the same start marker, so an interrupted
  run is found whichever program ran it.
