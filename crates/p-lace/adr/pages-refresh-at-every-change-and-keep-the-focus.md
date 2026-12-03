---
id: pages-refresh-at-every-change-and-keep-the-focus
title: The pages refresh at every change and keep what is typed and the focus, on a field, a button or a link
date: 2026-12-03
status: accepted
supersedes: pages-refresh-at-every-change-and-keep-what-is-typed
---
# The pages refresh at every change and keep what is typed and the focus, on a field, a button or a link

## Context

[pages-refresh-at-every-change-and-keep-what-is-typed](pages-refresh-at-every-change-and-keep-what-is-typed.md)
(accepted) carries over into the refreshed content "the focus, and the
cursor or the selection in the field that has it", and says when a field is
the same field (same name, same form, same thing). It does not say when a
button or a link is the same one. `SPEC.md` 11.2 says "the focus and the
cursor" without a limit.

As built, `assets/app.js` carries the focus of a field only (`take` and
`give`). A button or a link that has the focus loses it at every refresh,
and a page refreshes at every change, anyone's. The focus then goes to the
page: a person who moves by keyboard starts again from the top whenever
someone else reserves, releases or shares something.

Carrying it has a trap. Enter or Space presses what has the focus, and most
buttons of a page act at once: `Stop sharing`, `No end`, `Try again`,
`Bring back`, `Record ... as holder` have no confirmation (`templates/resource.html`).
A focus carried to the wrong button makes the next key do something the
person did not choose. The `Stop sharing` buttons of one reservation differ
only in `data-json`.

This ADR is a full successor: it restates every decision of the accepted
one and adds only the rule for a button and a link. Two of its statements
are made exact where the build showed a gap; both follow from the accepted
text and change nothing it decided (marked below).

### Options

| Option | A button or link with the focus | What it costs | What it protects |
|---|---|---|---|
| **A. Carry it, by an exact match** (recommended) | gets it back when exactly one element of the new content is the same (below); none or two: the focus goes nowhere | A key per button and link in `take` and `give`; a test of the `Stop sharing` case | A keyboard user keeps their place at every change. A key never presses another button than the one that had the focus: a match is exact or there is none |
| **B. Fields only, and say so** | goes nowhere at every change | Changing the text of the accepted ADR and `SPEC.md` 11.2 to "the focus of a field" | Nothing is ever pressed by a carried focus. A keyboard user loses their place at every change, anyone's |

A looser match (by position, by label) is no option: it is the trap above.

## Decision

Decided by the owner on 2026-11-20 (restated):

- The owner wants a library for the pages: htmx with its SSE extension,
  vendored and embedded, with their SHA-256 in `assets/vendor/MANIFEST`.
- htmx is configured without eval and without inline styles, so the page
  policy stays as it is.
- A small extension of place's own (`place-json` in `assets/app.js`)
  sends a change as JSON with typed members; `json-enc` is not used.

Decided by the owner on 2026-12-01 (restated):

- **A page refreshes its content at every change**, the person's own and
  another's, whatever stands in a field. Nothing is held back.
  Made exact: where the stream of changes breaks, the page says that it may
  be out of date, as for a failed refresh, and refreshes once when the
  stream is back.
- **What the person has on the page and the server does not is carried over
  into the refreshed content:** the unsent content of every field; the focus,
  and the cursor or the selection in the field that has it; a secret that is
  shown once; the line of the last refusal. A field is the same field when it
  has the same name in the same form of the same thing.
- **A field that the change removed takes its unsent content with it**,
  without a word: the page shows what happened. The focus then goes nowhere.
- A field keeps its unsent content until its form is sent with success or the
  person leaves the page. From then on it shows what the server has.
  Made exact: what is sent is what the form held when it was sent. What is
  typed into a field after that, while the answer is on its way, is unsent
  content.

Decided by the owner on 2026-12-03, option A ("a button or link keeps the
focus on an exact match"):

- **A button is the same button** when it makes the same request (its
  form's request, or its own: method and address), with the same
  `data-form` and the same `data-json`. **A link is the same link** when its
  `href` is the same.
- The focus goes back to the one element of the new content that is the
  same. Where none is, or more than one, the focus goes nowhere.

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
- A button that the change left as it was keeps the focus, so Enter presses
  it again as it would have without the change: the same request on the
  same thing. A button whose request or data the change altered (a drift
  now of another person, another sharee) is another button and does not
  get it.
- Two links to the same page (a name and a "details" link) are two matches:
  the focus goes nowhere.

### What it changes

- `SPEC.md` 11.2: the link to this ADR; after "the focus and the cursor":
  "(of a field, a button or a link)"; the failed-refresh sentence gains "or
  the stream of changes breaks".
- `assets/app.js`: `take` and `give` key buttons and links as above; the
  two statements made exact (they are defects of the accepted ADR as built
  and may be fixed before this ADR is decided).

### Not verified

- Nothing was run; the gaps were found by reading `assets/app.js`,
  `assets/vendor/sse.js` and `src/server.rs`.
- Whether a browser gives a button the focus on a click differs (Safari
  does not); the rule matters most for the keyboard.
- Whether a `details` element's open state or a `summary` with the focus
  occurs in the pages and should be carried: no template was found with
  one (`templates/*.html`).
