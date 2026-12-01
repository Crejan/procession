---
id: pages-on-htmx-with-an-own-json-extension
title: The pages use htmx and its SSE extension, with a small extension of place's own that sends typed JSON
date: 2026-11-20
status: superseded
superseded-by: pages-refresh-at-every-change-and-keep-what-is-typed
---
# The pages use htmx and its SSE extension, with a small extension of place's own that sends typed JSON

## Context

SPEC 11.2 names htmx and its SSE extension. A first version of the pages
used a small script of place's own instead, while the vendored files were
missing. Every change must be sent as JSON
(`changes-need-a-json-content-type`), with typed members (times, lists,
numbers), and the pages run under a strict Content-Security-Policy: no
inline script or style, no eval, no external origin. htmx's `json-enc`
extension sends every member as a string.

## Decision

- The owner wants a library for the pages: htmx with its SSE extension,
  vendored and embedded, with their SHA-256 in `assets/vendor/MANIFEST`.
- htmx is configured without eval and without inline styles, so the page
  policy stays as it is.
- A small extension of place's own (`place-json` in `assets/app.js`)
  sends a change as JSON with typed members; `json-enc` is not used.
- A page refreshes its content on the server's events and after a change
  it made itself, and holds back while someone is typing.

## Consequences

- An htmx upgrade is a vendored-file change checked against the page
  policy in a real browser.
- Without JavaScript the pages read but change nothing.
