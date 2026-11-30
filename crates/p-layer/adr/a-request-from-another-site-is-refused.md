---
id: a-request-from-another-site-is-refused
title: A request from another site is refused by its Sec-Fetch-Site
date: 2026-11-30
status: accepted
---
# A request from another site is refused by its Sec-Fetch-Site

## Context

A browser reaches the daemon through a forwarded port of the client
machine, so any page open in that browser can send requests to it. The
`Host` rule serves nothing to a page whose own name was rebound, and the
`Origin` rule refuses the WebSocket of another site. A plain `GET` from
another site carries no `Origin`. The page cannot read the answer, but it
can time it: `GET /api/threads?text=<guess>` tells parts of command lines
by how long it takes. A browser says where such a request comes from in
`Sec-Fetch-Site` (`cross-site`, or `same-site` from another port of the
same machine); a page cannot set that header.

Options weighed: the `Host` and `Origin` rules alone; these and
`Sec-Fetch-Site`; these and an `Origin` required on `/ws`.

## Decision

A request whose `Sec-Fetch-Site` is present and is not exactly one
`same-origin` or `none` is refused with 403 and the check `fetch_site`, on
every route of the view socket and the TCP listener, `/ws` included. No
CORS header is sent and no preflight is answered. An `Origin` is not
required.

## Consequences

- A page of another site, or of another port of the same machine, cannot
  time a view.
- A link on another site that leads to a page of p-layer is refused; the
  address is typed or bookmarked.
- The CLI, the TUI and `curl` send neither header and are served as
  before. Requiring `Origin` on `/ws` would refuse the TUI and stop nothing
  more.
- It binds browsers only. An account of the client machine sends any
  header it likes; what a forwarded port may do is not decided here.
- Which requests carry the header, and with which value, was not observed
  in a browser.
