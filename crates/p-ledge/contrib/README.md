# Examples

The one-time code of the onboarding examples is **`TEST-CODE-ONLY-2345`**. It
is a test value, public and of no use anywhere else. The keys in these
examples are throwaways whose private halves were deleted; their `tls_root` is
`testdata/tls_root.pem`.

- `config.json`: a configuration of pledge.
- `kim-harbor.pledge`: a site bundle for the person `kim` of the site `harbor`
  (`doc/approval-formats.md`, section 10). Its `expires` is 2099-01-01.
- `kim-harbor.enrolment`: the enrolment request that answers it (section 12).
- `eva-lab.pledge`, `eva-lab.enrolment`: the same for the person `eva` of the
  site `lab`, with a VPN: the bundle's `vpn`, the request's `vpn_request` and a
  P-256 key for confirmed approvals. `openssl` made the VPN's CA and the
  signing request; the other anchors are those of the first pair. The VPN CA's
  private half was deleted too: it is a new CA each time the examples are made.
- `noa-lab.pledge`: a site bundle for the person `noa` of the site `lab` with a
  backup target (the bundle's `backup`), and eva's anchors and VPN. The
  provider's host key is a throwaway whose private half was deleted.
  `noa-lab.enrolment` answers it: a `vpn_request` and a `backup_key`.
- `eva-lab.vpn`: the VPN certificate that answers `eva-lab.enrolment`
  (section 14), with the identities of the segments `admins` and `users`, the
  person's mail and a DNS name. Its certificate runs from 2026-12-01 to
  2027-01-30.
- `vpn-refused/`: certificates to refuse (below).
- `service-entry.json`: the entry of the service `player` on `player.example`
  (section 13). Its host certificate is issued by the bundle's `ssh_ca`; the
  service's certificate is inside the signature. Both end in 2099.

## The refused VPN certificates

All are judged as `eva-lab.vpn` is: by pledge set up with `eva-lab.pledge` for
`eva` at `lab`, holding the key of `eva-lab.enrolment`'s request, at
2026-12-10T00:00:00Z. Each has one fault.

| File in `vpn-refused/` | Fault |
|---|---|
| `other-person.vpn` | the document is for `kim` |
| `other-key.vpn` | the certificate is over another key than the request's |
| `another-login.vpn` | an identity of `kim` beside eva's |
| `two-labels.vpn` | `eva@db.admins.vpn.lab.example` |
| `upper-case.vpn` | `eva@Admins.vpn.lab.example` |
| `the-domain-itself.vpn` | `eva@vpn.lab.example` |
| `identity-twice.vpn` | one identity twice |
| `no-identity.vpn` | no name under `vpn.lab.example` |
| `older.vpn` | starts 2026-11-30, before `eva-lab.vpn`: refused where pledge holds that one, good where it holds none |
| `signed-by-the-root.vpn` | the root signed the person's certificate and stands as the intermediate |
| `root-in-the-chain.vpn` | a chain of three, the root included |
| `without-intermediate.vpn` | a chain of one |
| `intermediate-no-ca.vpn` | the intermediate's basic constraints say no CA |
| `intermediate-of-another-root.vpn` | the intermediate is under another root than `vpn.client_ca` |
| `signed-by-another.vpn` | the person's certificate is not signed by the intermediate beside it |
| `persons-certificate-a-ca.vpn` | the person's certificate says it is a CA's |

## Making them

`make-examples.py` makes all of them again, with new throwaway keys each
time, from `ssh-keygen`, `openssl` (3.4 or later) and Python; with `vpn` only
those of `eva`, `noa` and `lab`, with `backup` only `noa-lab.pledge` and
`noa-lab.enrolment`. It keeps the approvals CA that is there and
`testdata/tls_root.pem`. Not made with pledge. `tests/onboarding_examples.rs`
and `tests/vpn_certificate.rs` read them; section 11 gives the four tags as
worked examples. A change to a file changes both.
