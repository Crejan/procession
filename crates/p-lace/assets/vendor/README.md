# Vendored files

Files here are not written by us. Each has a line in `MANIFEST` (`<file> <version> <sha256 of the file>`), and
`tests/ui.rs` fails if a file is here without a line, a line has no file, or the bytes embedded in the binary are not the
recorded ones.

Expected, from the owner (the SPEC names htmx and its SSE extension; no network where p-lace is built):

- `htmx.min.js`, htmx 2.x;
- `sse.js`, `htmx-ext-sse`.

Until they are here the pages work without them: `assets/app.js` sends the forms as JSON itself and reloads the page when
the event stream says something changed. When they are here the pages load them (`templates/base.html`, only if the
file is embedded). The API wants `Content-Type: application/json` on every request that changes something; htmx sends a
form as `application/x-www-form-urlencoded`. Two ways, both without a third vendored file:

1. keep `app.js` as the sender for forms and buttons, and use htmx only for what it is good at here (live updates through
   its SSE extension: `hx-ext="sse" sse-connect="/api/v1/events" hx-trigger="sse:change"`);
2. or register a small extension of our own in `app.js` (`htmx.defineExtension('place-json', { ... })`, whose
   `encodeParameters` writes the JSON and `onEvent('htmx:configRequest')` sets the header) instead of `json-enc`.

htmx must also be told not to write inline styles (`<meta name="htmx-config" content='{"includeIndicatorStyles":false}'>`,
already in the base template), because the Content-Security-Policy has no `'unsafe-inline'`.
