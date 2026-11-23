---
id: changes-need-a-json-content-type
title: Every request that changes something carries a JSON content type
date: 2026-11-20
status: proposed
---
# Every request that changes something carries a JSON content type

## Context

place takes the person from the auth proxy, and the proxy authenticates a
browser by its cookie. A page on another site can make that browser send a
cross-site `POST` with a simple content type (`text/plain`, a form), and
the proxy would add the person's identity to it. A cross-site request with
`application/json` needs a CORS preflight first.

## Decision

Every request other than `GET` carries `Content-Type: application/json`
(a body of `{}` will do), else 415. place never answers a preflight.

## Consequences

- A cross-site page cannot change the register in a person's name; no
  token or cookie of place's own is needed for that.
- The web UI's changes are API calls that send JSON
  (`pages-on-htmx-with-an-own-json-extension`); without JavaScript the
  pages read but change nothing.
- Scripts and `curl` must send the header even with an empty body.
