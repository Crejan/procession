# Golden files

Expected bytes of everything that another program, a script or a person depends on, on fixed inputs. They exist so that the
service core can move (into `p_act`, behind the features `service` and `service-http`) with **no change to any stage-1 form**:
after the move these tests pass unchanged, with only their imports edited. A difference is either a bug or a change of a
form; if it is the second, `GOLDEN_UPDATE=1 cargo test -p p-robe ... golden` rewrites the files and **the diff is the review**.

Two builds: files with `.test-verbs` in the name are for `--features test-verbs` (they include the test verbs); the others are
for the production build. Both are checked by the tests under the matching build.

The tests are `src/service_tests/golden.rs` (the service, the MCP layer, the stream; they use the fake pledge of
`service_tests.rs`) and `tests/golden_cli.rs` (the program as others run it, the constants, the settings, the audit line, `probe setup`).

## What is fixed, and what is masked

Fixed by injection: the clock of the service (`Service::with_clock`: 2026-11-10T..., advancing in real time from there, because a
wait for a deadline needs a clock that moves), the calls and their signatures (`fixtures/calls.json`: ten fixed calls signed once by
a throwaway agent key certified for `jan`; the service does not verify the agent's signature in stage 1, pledge does; it composes the
request around the call's bytes), the identifiers, the answer a verb gives (a stand-in runner), the approvals (throwaway keys; no
approval appears in a golden file).
**Masked, because it cannot be fixed:** in the stream, the number of `: keepalive` comments (a run is one line, and the test
requires at least 3); in the dispatcher's audit lines `duration=`, `waited=` and `bytes=` (the size holds the host's name); in `sys kit`
and the verbs' records, the **values** (only the names of the members, in order, are pinned: a time, the host, paths, versions); in
`probe setup`'s listing the path, the fingerprints and the times of `ssh-keygen -L` (the length of validity is computed: 30 days), the
`29`/`30` of "Not due" (whole days), the words of `ssh-keygen` when `setup` fails on a missing key (they differ by platform), the
package version in `initialize` (`{{VERSION}}`).

`probe setup` is run with a umask of 022 (set in the child): the modes of what it writes follow the umask of whoever runs it (the Stage B script sets them explicitly afterwards), so a golden of them needs one; this is a finding, not a form.

## The files, what each guards, and who depends on it

| File | Guards | Depended on by |
|---|---|---|
| `fixtures/calls.json` | the ten fixed calls (the call's wire form and the agent's signature over it) | every service golden |
| `service-cases.txt`, `service-cases.test-verbs.txt` | for each stage-1 case: **the request bytes the service signs** (and so the hash), **the service's log line** (`call id= hash= person= action= outcome= exact=`), and **the MCP answer** (done with its answer, declined, expired, refused of each class, unavailable, failed, a call used twice, every early refusal) | pledge (reads the request bytes), `b3-agent-calls.sh` (greps `id=`, `outcome=`, `approval=`), the operator (the log), `pact` (the answer's shape) |
| `mcp-protocol.txt` | the MCP protocol answers and refusals: `initialize`, `ping`, unknown method, notifications, every status (404, 405, 403, 400, 406, 415, 413), every JSON-RPC error and its code, the repeated-key refusal, the refusal of `wait_seconds` and of a malformed `_meta` | `pact`, any MCP client |
| `tools-list.txt`, `tools-list.test-verbs.txt` | the tool listing: names, titles, descriptions, input schema, annotations, `_meta` with the rating and `procession/host_text` | `pact` (drops a tool without the mark), the model's client |
| `mcp-stream.txt` | the stream of a call that waits: the head at acceptance (`text/event-stream`), the comments, the answer as the last event | `pact` (its 45 s idle timeout), `b3` (the 60 s call) |
| `constants.txt` | the names and numbers that are forms: the service name, the syslog tag and priority, the protocol version, the keep-alive, the limits, the dispatcher's exit codes, the cap of the answer and what is kept out of it, the prover's path and limit, the settings paths, the certificate's validity | the stage-1 scripts, the units, the sudo rule, `pact`, the operator |
| `settings.txt` | `/etc/probe.json`: every member's name and default, the refusals (unknown, repeated, missing member, not an object) | the owner's file, `b2-service.sh` (writes it) |
| `audit-format.txt` | the audit line's format and quoting (`event=... k=v`, how a value is quoted, escaped and clipped) | the Stage A and B scripts (greps), the operator |
| `exit-codes.txt` | the exit codes and messages of `probe` outside sudo, `probe serve` and `probe setup` (usage, a missing settings file) | the scripts, the units |
| `catalog*.txt`, `catalog-records*.txt`, `catalog-noun*.txt` | the catalogue as text and as records, per build | people, scripts, the agent-to-service proposal |
| `dispatcher.test-verbs.txt` | the dispatcher through the test sandbox: the exit codes (0, 3, 64, 70, 75, 76), the messages on stderr, the shape of each record, and **the start/done/refused/expired/busy audit lines** | `a2-check-rule.sh`, `b3`, the operator; the service (`dispatcher()` maps the codes) |
| `setup.txt` | what `probe setup` writes and says: the files and their modes, the certificate's principal `probe@<host>`, its key id, type and options, 30 days, the renewal keeping the key, `--if-due` | `b2-service.sh`, the timer, the service (it reads the certificate on every signature) |
