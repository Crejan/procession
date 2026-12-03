---
id: pages-refresh-at-every-change-and-keep-what-is-typed
title: The pages use htmx with place's own JSON extension, refresh at every change, and keep what the person has typed
date: 2026-11-30
status: superseded
superseded-by: pages-refresh-at-every-change-and-keep-the-focus
supersedes: pages-on-htmx-with-an-own-json-extension
---
# The pages use htmx with place's own JSON extension, refresh at every change, and keep what the person has typed

## Context

SPEC 11.2 names htmx and its SSE extension. Every change must be sent as
JSON (`changes-need-a-json-content-type`), with typed members (times, lists,
numbers), and the pages run under a strict Content-Security-Policy: no
inline script or style, no eval, no external origin. htmx's `json-enc`
extension sends every member as a string.

[pages-on-htmx-with-an-own-json-extension](pages-on-htmx-with-an-own-json-extension.md)
decided the library and that a page "holds back while someone is typing".
The first run of the pages in a real browser (the owner, 2026-11-30, Chrome
158, commit 5e2d797) showed what that means. While any field of a page holds
unsent text or has the focus, the page shows nothing of what changes, the
person's own release included, and what was held back was never made up:
only a reload showed the state. The owner's answer: "die seite sollte sich
trotzdem aktualisieren auch wenn etwas in einem feld steht. den inhalt eines
aktiven feldes halt uebernehmen?"

This ADR is a full successor: it restates every decision of
pages-on-htmx-with-an-own-json-extension that still holds, and replaces only
when a page refreshes, because once this ADR is accepted the old one is
superseded as a whole.

## Decision

Decided by the owner on 2026-11-20:

- The owner wants a library for the pages: htmx with its SSE extension,
  vendored and embedded, with their SHA-256 in `assets/vendor/MANIFEST`.
- htmx is configured without eval and without inline styles, so the page
  policy stays as it is.
- A small extension of place's own (`place-json` in `assets/app.js`)
  sends a change as JSON with typed members; `json-enc` is not used.

Decided by the owner on 2026-12-01, after their direction of 2026-11-30:

- **A page refreshes its content at every change**, the person's own and
  another's, whatever stands in a field. Nothing is held back.
- **What the person has on the page and the server does not is carried over
  into the refreshed content:** the unsent content of every field; the focus,
  and the cursor or the selection in the field that has it; a secret that is
  shown once; the line of the last refusal. A field is the same field when it
  has the same name in the same form of the same thing.
- **A field that the change removed takes its unsent content with it**,
  without a word: the page shows what happened. The focus then goes nowhere.
- A field keeps its unsent content until its form is sent with success or the
  person leaves the page. From then on it shows what the server has.

## Consequences

- An htmx upgrade is a vendored-file change checked against the page
  policy in a real browser.
- Without JavaScript the pages read but change nothing.
- A person who types sees the page change around the field. Text typed for a
  reservation that someone else ends in that moment is lost.
- A field that starts from the server's value (the note) can hold the
  person's text while the page beside it shows another person's newer one.
  Sending it overwrites, as before.
- The carrying over is script of place's own under the page policy. Its
  tests run under node against stand-ins, which are no browser: after a
  change to it the pages are looked at once in a real browser.
- A token's secret, shown once, no longer goes when someone else changes
  something while it is on the screen.
