# Rating a call by its parameters

*Explanation.*

How the service and the dispatcher rate one call whose verb has parameter
rules, and why the file that was rated is the file that is read. The
decisions are `rate-by-parameter-rules-in-the-verb-table` and
`dispatcher-rerates-within-the-approved-rating`; the row format is
`Args::Params` in `src/table.rs` and `Param` in `src/rate.rs`.

## Two ratings of one call

```mermaid
sequenceDiagram
   participant S as probe serve (service account)
   participant P as pledge / broker
   participant D as probe dispatcher (root, via sudo)
   S->>S: rate(Mode::Name): resolve the name, look at it
   S->>P: request signed with that rating
   P-->>S: approval
   S->>D: sudo -n probe --within <approved> --call <uuid> --until <seconds> ...
   D->>D: rate(Mode::Open): open, rate the open file
   alt rating above --within
       D-->>S: refused (above-approved), nothing runs
   else within
       D->>D: lock, start line, the verb reads the open file
       D-->>S: answer
   end
```

The service rates as an unprivileged account with `Mode::Name`: resolving
a name and looking at it needs search permission on the directories only,
so it can rate files it cannot read. Where it cannot resolve or look, the
call is rated at the row's worst, the safe direction. The dispatcher rates again
with `Mode::Open`, where it opens the file, and the approved rating is a
limit on it, never a licence.

## A path, in order

This is `Mode::Open`. `Mode::Name` resolves the name and looks at it
instead of opening it, and keeps nothing; the shape check, the kind check,
the match and the writable-directory rule are the same in both.

- The value is an absolute path of the argument class, no `NUL`.
- Open it once, read-only, following links. No look at the name comes
  before the open.
- Look at the open file: a regular file or a directory only. A FIFO, a
  socket or a device is refused as an invalid call, not rated.
- Ask the kernel where the open file is (`/proc/self/fd/<n>` on Linux,
  `F_GETPATH` on macOS), with every link and `..` resolved.
- Cross-check: the resolved name must still be the same device and inode.
  A difference means the name moved: the call is rated at the row's
  worst.
- Match the resolved path against the entries by whole components;
  `/etc/ssh/` matches `/etc/ssh/sshd_config`, never `/etc/sshd_evil`. An
  entry without a trailing slash is an exact path. The longest entry wins,
  so a narrow entry can raise or lower.
- From the directory the matched entry names down to the file's parent
  (and the file itself if it is a directory): if one is writable by group
  or others, or cannot be looked at, the call keeps the row's worst
  rating. Above the entry nothing is looked at, because the resolved path
  is what was matched.
- The verb reads the file opened above (`PathUse::file`); nothing opens
  the path a second time.

A directory is rated by its own resolved path: a listing reveals names,
not contents. Reading a file inside it is another call.
