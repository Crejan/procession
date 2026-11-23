# Finding what ran for a call

*Runbook.*

A person's record (`pledge history`) saying `approved` means that the
person's machine signed. It does not say that anything ran: the dispatcher
may refuse above the approved rating, a verb may fail, the service may be
killed. What ran is in the host's syslog, and the call's identifier joins
the lines.

- The service writes one line per call that reached its checks, starting
  `call id=<uuid>`, with the outcome the agent was told and the exact code
  (`exact=`), which no agent sees (`p_act::service::core`).
- The dispatcher, run by the service with `--call <uuid>`, writes its own
  audit lines (the events of `src/dispatch.rs`) with `call=<uuid>`, a
  refusal under `--within` included. A call
  a person runs by hand has no `call=` field.
- Both write with the tag and priority of `src/audit.rs` (`TAG`,
  `PRIORITY`).

On the host, as root, with the identifier from pledge's record:

```
journalctl -t probe | grep <uuid>
```

Where the host keeps syslog in files instead, grep the file that receives
`auth.info`. The lines show the service's decision and, if the verb was
started, `start` and `done` with its exit code, or the refusal.
