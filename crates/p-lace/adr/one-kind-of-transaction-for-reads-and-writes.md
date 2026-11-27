---
id: one-kind-of-transaction-for-reads-and-writes
title: Reads take the same write transaction as changes
date: 2026-11-20
status: accepted
---
# Reads take the same write transaction as changes

## Context

Each operation is one SQLite transaction with `BEGIN IMMEDIATE` (SPEC
3.3). The store could offer a second, read-only kind of transaction for
`list`, `show`, `who`, the notice and `busy`; in WAL mode such readers do
not block a writer.

## Decision

The store has one kind of transaction. Every read takes SQLite's write
lock like a change and waits for a running write.

## Consequences

- One rule and one code path: a read never sees a state between two
  writes of one operation.
- At this register's size and call rates the wait is not noticeable. A
  long writer, such as an import of thousands of resources, makes reads
  wait; a deferred read-only transaction is the change if that matters.
