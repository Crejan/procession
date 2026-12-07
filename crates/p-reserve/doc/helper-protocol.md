# The snapshot helper's protocol

*Explanation.*

What preserve and its root helper say to each other on a Mac: the transport, the three requests, the replies and
their codes. The decision is
[`mac-snapshots-through-a-root-helper`](../adr/mac-snapshots-through-a-root-helper.md); the code is
`p_reserve_core::snapshot`.

## Transport

- One Mach service, `de.c-it-work.procession.preserve.helper`, served by `preserve-helper` as root and started by
  `launchd` at the first message (`crates/p-reserve/mac/package/de.c-it-work.procession.preserve.helper.plist`).
- XPC, with a code signing requirement on the peer in each direction: the helper accepts only a program signed
  by its own team as `de.c-it-work.procession.preserve`, and preserve talks only to a helper signed by its own team
  as `de.c-it-work.procession.preserve.helper`. libxpc delivers nothing a program of another signature sent.
- One message is a dictionary with one member, `frame`, whose value is the bytes of one JSON object of at most
  16 KiB with no key twice. A message of another form ends the connection.
- The helper reads the peer's user from the connection, never from a message, and scopes every hold, path and
  answer to it. A peer of user 0 is refused (`not-allowed`) and its connection ended.

## Requests

| Request | Members | Does |
|---|---|---|
| `take` | `verb` | Takes a local snapshot of the Data volume, mounts it read-only and not browsable on a directory the helper makes, and answers the hold's number and that path. |
| `release` | `verb`, `hold` (a number) | Unmounts and removes the hold's snapshot. Only a hold of this peer's user. |
| `status` | `verb` | The holds of this peer's user, and the protocol's version and verbs. |

A request has no other member: no path, name, volume, option or program.

## Replies

`{"ok":true,"hold":1,"path":"/private/var/run/<service>/501/1"}` for `take`, `{"ok":true}` for `release`,
`{"ok":true,"version":1,"verbs":["take","release","status"],"holds":[{"hold":1,"path":"..."}]}` for `status`, and
`{"ok":false,"code":"<code>"}` for a refusal.

| Code | Means |
|---|---|
| `busy` | This user holds a snapshot already: one hold per user at a time. |
| `no-such-hold` | No hold of this number is this user's, or its mount would not unmount (it stays until the connection ends). |
| `bad-request` | What came is no request of this table. The connection ends. |
| `not-allowed` | The peer runs as root. The connection ends. |
| `unexpected-path` | Something is where the helper means to make its own directory, and it did not make it. It is left alone. |
| `snapshot-failed` | `tmutil` made no snapshot, or the helper could not record it. |
| `mount-failed` | The snapshot was made and could not be mounted. It is removed again. |
| `helper-needs-full-disk-access` | `mount_apfs` was refused for want of Full Disk Access: the helper's own. |

A connection that ends releases every hold it took; so does a helper that starts after one died, from its record.
