# The service's side of the broker: what a service on the shared code does and says

**Who reads this.** The author of a service that is set up for the site's broker (probe now, place later). It says what the
shared code (`p_act::service`) does so that the service writes none of it, and where each rule is implemented. **It makes no
decision**: every rule here was settled by the designer (the questions Q1 to Q9 of the transport, the answer on dates, the
rules of the file) and is written down in `doc/approval-connections.md` (sections 3, 4 and 6), `doc/approval-formats.md`
(sections 6 and 7) and the module docs named below. Where this page and those disagree, those win, and the page is wrong.

Not here: the broker's side (`crates/p-age/SPEC.md`), pledge's side (`crates/p-ledge`), what a service tells its agent in its
own words (the service's own document).

## 1. What a service gives, and what it gets

A service is given by the trait `service::Actions` (its name, catalogue, `rate`, `perform`, ...). Everything about the broker is
configuration of `Service::open(&Settings, actions, log)`: a service is set up for **exactly one** approver, never inferred from
what is present (`Approver::Local` or `Approver::Broker`, `service/settings.rs`).

What a service in the broker form must put in its own file:

| What | Where it is implemented |
|---|---|
| the common members `host`, `service_key`, `used_dir`, `listen`, `tls_cert`, `tls_key`, `max_waiting` (`COMMON_MEMBERS`) | `service/settings.rs`; `listen`, `tls_cert`, `tls_key` are the listener's (`service/http.rs`, `http_tls.rs`) |
| one member `broker`, an object with exactly `address`, `server_name`, `tls_root`, `site_ca` (`BROKER_MEMBERS`) | `BrokerBlock` (serde, `deny_unknown_fields`), `service/settings.rs` |

A service reads its file into its own struct with `broker: Option<BrokerBlock>`, refuses a file that names both the broker and one
person on this machine (and one that names neither), and calls `BrokerBlock::settings(CommonParts { host, service_key,
used_dir, max_waiting })`, which returns `Settings` for `Service::open`.

**The block.** `tls_root` and `site_ca` are absolute **paths**, read once at the start under the settings rules
(`p_ermit::settings::read_checked`: a regular file, the running user's or root's, not writable by group or others, at most
64 KiB, UTF-8; they are not secrets). `tls_root` holds exactly one certificate in PEM; `site_ca` exactly one public-key line.
**A change needs a restart.** Then `Settings::broker` checks what was read (`service/settings.rs`): `address` is `host:port` with
a port; `server_name` (the host part of `address` if absent) has no whitespace or control character; the root is PEM certificates
and nothing else; the CA key is Ed25519 or ECDSA P-256; **and the two anchors are never the same key material**
(`broker_tls::anchors_distinct`, `src/anchors.rs`: the CA's raw key bytes are looked for inside the root's DER). An error names the
member as the file has it (`broker.address`, `broker.server_name`, `broker.tls_root`, `broker.site_ca`) and never what a file
holds.

**Two anchors, each for one purpose** (`doc/approval-connections.md` section 8): the TLS root is only for *reaching* the broker
(it keeps a stranger from standing in the broker's place on the network and decides nothing that is signed); the site CA's key
says *who signed what* (a person's approval key, the broker's clearance). Neither stands in for the other.

## 2. The connection

Implemented in `service/broker_link.rs` (`BrokerLink`; its module doc is the list of rules, kept in step with the code) over
`broker_tls.rs` (`TlsLines`: blocking `rustls`, no runtime).

- **TLS 1.3 only**, the `ring` provider, the site's root as the only trust (no operating-system roots), the name checked is
  `server_name`, **no client certificate and no sign-in**: the signature on the request is what identifies the service
  (`doc/approval-connections.md` section 4, "Connection"). `broker_tls::client_config`.
- **One request per connection.** The first line is the `submit` (`FromService::Exchange(Message::Submit)`), sent within 10 s of
  connecting (the handshake and each write are bounded by 10 s). The service never opens a connection to say anything else.
- **Keeping it.** While it waits the service sends `{"schema_version":1,"type":"ping"}` every 30 s; every line it receives, a
  `pong` included, counts as hearing from the broker; **90 s of nothing** closes the connection and the service submits **the same
  bytes** again (never a recomposed request). The deadline and the cancel are looked at every tick (50 ms).
  `Timing` (`ping`, `silence`, `tick`, `io`, `pause`, `window`) is fixed in production and has scaled values only for tests.
- **A broken connection does not cancel.** A connection that ends, or breaks, or a broker that restarts: the same bytes are submitted
  again, after a fixed pause of 1 s before **every** new attempt (never immediately).
- **Before anything was accepted** (the connect, the handshake or the first `submit` does not go through): the same, for 10 s from
  the first attempt (`window`), then the call ends `unavailable`, exact `no-route:broker-connect:<why>` (`<why>` is
  `connect:<kind>`, `tls:certificate` for a refused certificate, `tls:<kind>`, `submit:<kind>`). **Once a `submit` has gone out
  whole, on any connection:** the service tries again until the deadline; at the deadline with no answer the call ends `expired`,
  exact `deadline` (the call's deadline, by the service's own clock; the tolerated clock difference of 60 s never extends it).
- **Cancel.** If a connection is up, `cancel` is sent and the connection closed; if none is up, nothing is sent and the broker's
  own deadline ends it (a connection is never opened to cancel).
- **Limits** of the broker (`doc/approval-connections.md` section 4) are the broker's: a line is at most 96 KiB on every
  transport (`exchange::LineBuffer`).

## 3. What the broker says back, and what the service does with each

| A line from the broker | The service |
|---|---|
| `pong` | counts as hearing from the broker |
| `answer` for this request's hash, a `result` it knows (`approved`, `declined`, `refused`, `expired`) | sends `{"type":"ack","request":"<hash>"}` **before anything is verified** (best effort: a failed `ack` changes nothing), closes, then acts on the answer (section 4) |
| `answer` with a `result` it does not know | is no answer (3.6): **no `ack`**, the service goes on waiting |
| `answer` or `cancel` for another hash | ignored and logged (the hash and the time) |
| `error` `timeout` | closes, pauses, submits the same bytes again |
| `error` `busy` on the **first attempt** of the call | ends `refused`/`try-later`, exact `broker-busy`, at once; on a later attempt: a pause and another attempt, until the deadline |
| `error` `superseded` | someone else submitted these bytes (a call has one thread and closes its connection before opening the next), or a bug: **no new submit**, `unavailable`, exact `no-route:broker-error-superseded`, noted in the log as a line that wants an operator's eye |
| any other `error` (`malformed-line`, `line-too-long`, `unsupported-version`, `unknown-type`, `too-many-open`, `signin`, `blocked`, an unknown code as `unknown`, never echoed) | `unavailable`, exact `no-route:broker-error-<code>`, no retry |
| a line that does not parse, or a kind a broker never sends a service (`submit`, `hello`) | sends `error` `malformed-line`, closes, `unavailable`, exact `no-route:broker-line`, no retry |
| an `approved` without both clearance members, or with a clearance that does not parse | `unavailable`, exact `approval-invalid:clearance-missing` / `approval-invalid:clearance-malformed`, no retry (the `ack` is sent first) |

## 4. What the answer means to the call

The `result` of an answer is information only (3.6): **a service never acts on it, only on what it verifies itself.**

- `declined`: the call ends `declined` (exact `declined`). `expired` (by pledge or by the broker): `expired`, exact
  `expired-by-pledge` / `expired-by-broker`.
- `refused`: the class the agent is told comes from `service/outcome.rs` (`outcome::refusal`), the exact code (`broker:<reason>` or
  `pledge:<reason>`) goes to the service's log:
  `not-entitled`, `person`, `delegation`, unknown reasons → `refused`/`not-allowed`; `bad-request`, `deadline` →
  `refused`/`invalid`; `too-many-waiting`, `busy` → `refused`/`try-later`; `not-ready`, `directory-stale` → `unavailable` (the
  service does not send the same request again in a loop). pledge's reasons are as in stage 1 (`outcome::pledge`).
- `approved`: the service verifies, in `Service::verify` (`service/core.rs`, `Verifier::Site`):
  1. **the approval** under the site CA (`sign::verify_approval` with `ApprovalTrust::SiteCa`): signed over exactly this request by a
     key the site CA certified as `<person>:confirmed` or `<person>:automatic`, **the person the call's certificate names** (the
     `Caller`'s person, from then on verified); the certificate has no option or extension; an automatic key is not accepted
     where the rating needs a confirmed one (`approval-invalid:automatic-at-the-top`). Other faults:
     `approval-invalid:<what>` (`person-mismatch` among them).
  2. **the clearance** (`approval-formats.md` section 6), by the broker's key as certified by the site CA under the name `broker`,
     namespace `clearance-v1@procession` (`sign::verify_clearance`): it names **exactly this approval** (the hash of the
     armoured signature the service holds) and **exactly this request**, and is fresh.
     Exact codes: `approval-invalid:clearance:<error>` (signature or named approval wrong),
     `approval-invalid:clearance-for-another-request`, `approval-invalid:clearance-stale`, `approval-invalid:clearance-ahead`.
  3. **Freshness, exactly:** accepted while `-60 s <= now - at <= 60 s` (`CLEARANCE_VALID_SECONDS` and the tolerated clock
     difference `CLOCK_TOLERANCE_SECONDS`, both 60), `now` read once at the verification from the service's clock; 60 s ahead is the
     tolerated difference, 61 s is `clearance-ahead`; 61 s old is `clearance-stale`. There is no retry after any of these.
  4. The deadline has not passed (`approval-after-deadline`), the call was not cancelled, and nothing was run for this identifier.
  A broker's clearance is also the only thing that makes a certificate's groups true membership (stage 3, R10: the broker checks
  that every group the delegation names is a group the person is in); **a service must still not grant anything by them**
  (`Caller` doc, `service/core.rs`).

An `approved` from a broker is **never** accepted without a clearance, and never one from a service set up for the local form:
the policy is configuration (`ClearancePolicy::Required` in `broker_link.rs`, `Refused` in the local form's `pledge.rs`).

## 5. Rules of the core that the broker form shares with the local one

- **The caller** (`Caller { person, groups }`) is read from the agent's certificate inside the call's signature by `sign.rs`'s own
  reader; unreadable ends the call before anyone is asked (`refused`/`invalid`, exact `agent-certificate:<why>`).
- **Everything a service does for a call happens inside a slot** (`max_waiting`: calls being rated, waiting or performed at once),
  taken before the first `rate`; past it the answer is busy, nothing rated. `find` and `arguments_ok` do no I/O at all.
- **Re-rate before `perform`**: the same `Caller`; a rating no longer within the approved one, or a rejection, is
  `refused`/`try-later` (`rating-rose` or the rejection's code).
- `rate` waits on nothing outside the process (metadata of the local file system allowed).

## 6. The exact codes this form can put in the log, in one place

`no-route:broker-connect:<why>` · `no-route:broker-line` · `no-route:broker-error-<code>` (and `…-superseded`) · `broker-busy` ·
`deadline` · `declined` · `expired-by-pledge` / `expired-by-broker` · `broker:<reason>` / `pledge:<reason>` ·
`approval-invalid:` followed by one of `automatic-at-the-top`, `person-mismatch`, `clearance-missing`, `clearance-malformed`,
`clearance:<error>`, `clearance-for-another-request`, `clearance-stale`, `clearance-ahead`, or the signature error ·
`approval-after-deadline` · `rating-rose` · `agent-certificate:<why>`.

## 7. Tests, and what runs where

- **A scripted broker for a service's own tests** (feature `broker-test-support`, `p_act::service::broker_testkit`, `doc(hidden)`,
  not for a release): `ScriptedBroker` (a TLS 1.3 server on a Unix socket running a script per connection; `connector()` for
  `BrokerLink::with_connector`), `Conn` (`submit()`, `read`, `send`, `pong_for`, `wait_for`, `binding`), `Site` (the site CA, the
  person's two approval keys, the broker's key, an uncertified key, **one frozen clock** that the broker dates a clearance by and the
  service reads through `Service::with_clock`: boundaries are exact on any machine), `Offer` (an `approved` answer with a good
  clearance, one thing changeable), `raw_answer`, `error_line`, `TestTls`. It needs `ssh-keygen` and a directory for Unix sockets;
  every directory it makes is new and removed on drop. `p-act`'s own 20 broker tests (`src/service/tests/broker.rs`) use the same
  code.
- **The real broker** is exercised from `p-age` (`crates/p-age/tests/service_side.rs`), because `p-act` cannot depend on `p-age`.
- **Only a container with TCP** can run `the_real_tcp_path_resolves_connects_and_verifies_the_name` (name resolution,
  `connect_timeout`, a real listener): it is skipped where no port can be bound, and fails instead under `PACT_REQUIRE_TCP=1`.

## 8. Not built, owed, or someone else's

- pledge and p-age taking `broker_tls` over (`TlsLines::export_binding`, `anchors_distinct` are exported for pledge; p-ledge adopted
  them).
- A per-service pin of the TLS anchor is not built and not to be built toward (the one anchor per bundle is a frozen form).
- CRL checking (`tls_crl`) is not built.
