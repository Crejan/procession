# Examples

The one-time code of the onboarding examples is **`TEST-CODE-ONLY-2345`**. It
is a test value, public and of no use anywhere else. The keys in these
examples are throwaways whose private halves were deleted; their `tls_root` is
`testdata/tls_root.pem`.

- `config.json`: a configuration of pledge.
- `jan-home.pledge`: a site bundle for the person `jan` of the site `home`
  (`doc/approval-formats.md`, section 10). Its `expires` is 2026-12-07.
- `jan-home.enrolment`: the enrolment request that answers it (section 12).
- `eva-lab.pledge`, `eva-lab.enrolment`: the same for the person `eva` of the
  site `lab`, with a VPN: the bundle's `vpn`, the request's `vpn_request` and a
  P-256 key for confirmed approvals. `openssl` made the VPN's CA and the
  signing request; the other anchors are those of the first pair.
- `service-entry.json`: the entry of the service `player` on `player.example`
  (section 13). Its host certificate is issued by the bundle's `ssh_ca`; the
  service's certificate is inside the signature. Both end in 2099.

All but `config.json` were made on 2026-11-30 with `ssh-keygen` (OpenSSH 10.5)
and Python, not with pledge. `tests/onboarding_examples.rs` reads them; section 11
gives the four tags as worked examples. A change to a file changes both.
