# Vendored files

Not written by us. Each has a line in `MANIFEST` (`<file> <version> <sha256>`); `tests/ui.rs` fails if a file is here without a
line, a line has no file, or the bytes embedded in the binary are not the recorded ones.

- `htmx.min.js`: htmx.org 2.0.4 (`dist/htmx.min.js`), from the owner.
- `sse.js`: htmx-ext-sse 2.2.2, from the owner.

Update by putting the new file here and changing its MANIFEST line (version and SHA-256); `build.rs` makes cargo rebuild.

## How the pages use them

- Every request a page makes is htmx (`hx-post`, `hx-put`, `hx-patch`, `hx-delete`, `hx-confirm`, `hx-swap="none"`); the page
  refreshes `#content` when the server says something changed (`hx-ext="sse"`, `sse-connect="/api/v1/events"`,
  `hx-trigger="sse:change, place:changed from:body"`, `hx-select="#content"`).
- The API wants `Content-Type: application/json` on everything that changes something. htmx sends forms url-encoded, and
  `json-enc` would not convert a time, a list or a number, so there is **no third vendored file**: `assets/app.js` registers a
  small extension of our own, `place-json` (`hx-ext` on `<body>`), whose `encodeParameters` writes the JSON from the form's
  fields (`data-type`) or a button's `data-json`, and whose `onEvent` sets the header. The rest of `app.js` shows a refusal,
  shows a token's secret once, localises times and holds a refresh back while someone is typing.
- No inline script or style (Content-Security-Policy has no `'unsafe-inline'` and no `'unsafe-eval'`). htmx is told so:
  `<meta name="htmx-config">` sets `allowEval: false`, `includeIndicatorStyles: false` (it would write a `<style>`),
  `historyEnabled: false`, `selfRequestsOnly: true` and `methodsThatUseUrlParams: ["get"]` (a DELETE carries its JSON body).
  The pages use none of htmx's features that need eval (`hx-on`, `hx-vals` with `js:`, trigger filters): a test checks.
