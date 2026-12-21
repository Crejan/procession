# p-ermit

What may be trusted on a Unix system, checked the same way by every program that asks:

- **a settings file**, by its owner and mode (`p_ermit::settings`): a regular file, owned by root or by the user that
  runs the program, not writable by its group or by others, within a size limit. The checks are made **on the open
  file** (no gap between check and read). The errors say what to do (`run chmod 600 <path>`), never hold a value from
  the file, and tell a missing file (`SettingsError::NotFound`) from every other problem. "The user that runs the
  program" is its **effective** user (`geteuid`); the peer and socket checks below use the **real** user (`getuid`),
  so for a set-user-id program the two differ. The check does **not** look at the directory the file is in, at access
  control lists, or at whether the path is a symbolic link: a link is followed and the file it leads to is judged. A
  file in a directory that others can write in is not protected, and for a secret such a directory lets another
  account point the path at some other secret of the same owner.
- **a secret file**, such as a password file (`read_secret_checked`, `read_secret_optional`, `check_open_secret`): the same, but
  with no permission bit at all for group or others (reading is as bad as writing). The refusal gives the exact
  `chmod 600 <path>`, or `chown <that user> <path>` where the owner is wrong (the user is not named); the content is
  never in an error. The bytes come back in an ordinary `Vec`: a caller that must not leave a secret in freed memory
  wipes it itself.
- **text from elsewhere** (`p_ermit::text`): `check` is the rule for what is refused (no control characters, no
  bidirectional marks, no U+2028 or U+2029); `escape`, `escape_bytes`, `escape_clipped`, `unescape` are the one escape form for diagnostic data
  that is shown or passed on instead: `\u{202e}`, `\x{ff}` for bytes that are not UTF-8, `\\` for a backslash,
  reversible, and the result passes `check`. `escape` writes one form; `unescape` takes what `escape` writes and some
  more (for example `\u{41}`, upper-case hex).
- **JSON with no repeated key** (`p_ermit::json`, feature `json`: `serde_json`): `parse`, `parse_slice`, `check`, `from_str`,
  `from_slice` refuse an object with a key twice **at every depth** (never the first, never the last), with an error that
  names the path (`services[0].host`) and no value. `serde_json` alone keeps the last of a repeated key in a `Value` or a
  map. `check_numbers` refuses a document with a number that a `Value` would round.
- **a TOML settings file** (feature `toml`, off by default; brings `toml` 0.9 and `serde`): `read_toml`,
  `read_toml_optional`, `parse_toml`, with the same checks, and errors that never print a *value*: for an unknown,
  missing or repeated key they name the key (escaped and clipped), for a wrong kind or range of value only the line
  and column. Unknown keys are refused by the caller's own `#[serde(deny_unknown_fields)]`;
  `toml` itself refuses a key given twice and text after the document.
- **a Unix socket's peer** (`p_ermit::peer`): user, group, process and program of the connecting process (Linux:
  `SO_PEERCRED` and `/proc/<pid>/exe`; macOS: `getpeereid`, `LOCAL_PEERPID` and `proc_pidpath`). *Read or drop*: a `Peer`
  exists only if its credentials were read, and `admit`/`accept` never treat "could not read" as anyone. The user and
  group are those of the connection; the **program is read afterwards from the pid**, so it changes if the process
  execs or the pid is reused, is `None` where `/proc/<pid>/exe` cannot be read, and the pid is 0 across pid
  namespaces: the program is for a record, never for a decision. The policies (`Policy::AnyReadable`, `OwnUser`,
  `OwnUserOrRoot`, `Uids`) judge the real user of this process. A `Throttle` lets one log line through per interval;
  one throttle per socket is the caller's duty, nothing here enforces it; the line goes to a sink the caller gives.
  Also in `peer`: `peer_groups` (the supplementary groups of a connected peer, Linux only, more than
  `MAX_PEER_GROUPS` is an error and never a shorter list; **the primary group may be in the list too**, so a caller
  that asks "is the peer in group G" asks both), and the lookups `group_id`, `account_id`, `account`, `account_name`,
  `account_of` and `account_groups`, which ask the system's databases and **can block for a long time** on a site
  with a directory service (LDAP, NIS): no timeout is added, so a caller uses them once at start or off the path
  that answers somebody.
- **a Unix socket given to a group** (`p_ermit::socket::give_to_group`): after the caller's bind, mode 0600, the
  group, mode 0660, and a last look at the file that refuses anything but a socket of this process's uid, of that
  group, mode 0660. The bind and the cleanup after a refusal stay with the caller. The chmod and chown **follow a
  symbolic link** at the path (only the last look does not), and between the bind and the first chmod the socket has
  the mode the process umask leaves: the caller must bind in a directory that nobody else can enter. If the path is
  a link, the target is changed before the last look refuses.

- **libxpc on a Mac** (`p_ermit::xpc`): a client of a Mach service with a code signing requirement on its peer, a
  listener that gives every connection that requirement and reads the peer's user from the connection, the team of
  the program's own signature, and `developer_id_requirement`, the one text of the requirement (pledge's key holder
  and preserve's snapshot helper). The calls into libxpc build for macOS only (`block2`, only there); the events, the
  connection and the requirement's text are on every system, so that what uses them is tested against a model.

- **a program that is started** (`p_ermit::spawn::StdioOnly`): `command.stdio_only()` gives it descriptors 0 to 2 and no
  other of this process, by marking every descriptor from 3 up to the open-file limit, as read when `stdio_only()` is
  called (at least 256, at most 65536), close-on-exec in the child. Raise the limit, if at all, before building the
  command. A descriptor above that bound is not marked, so a program that holds more than 65536 descriptors, or makes
  one without close-on-exec above the limit, is outside this promise. On Apple targets `std` sets
  close-on-exec on a new socket or pipe in a second call, so a spawn on another thread can pass it on otherwise.

Also in the crate: `text::is_login` and `LOGIN_RULE` (a person's name is the login of their Unix account,
`[a-z_][a-z0-9_-]{0,31}`; a program that needs a name uses this one), `settings::keys` (the keys a settings type
accepts, with `toml` or `json`), the feature `test-support` (`probe`, `pty`, `testing`, `spawn::leak`,
`spawn::stand_in`, for other crates' tests), and the Python package of `crates/p-ermit-py`.

libc only by default (macOS adds `block2` for `p_ermit::xpc`). Unix only, except `text`, which is portable, and `json` (feature `json`),
which has no Unix code either: on another system only these exist and the rest is empty. Minimum Rust 1.91.

## Use

```rust,ignore
let bytes = p_ermit::settings::read_checked(Path::new("/etc/prog.conf"), 1 << 20)?;   // the checks, then the bytes
let cfg: Config = p_ermit::settings::read_toml(Path::new("/etc/prog.toml"))?;          // feature `toml`
let peer = p_ermit::peer::admit(&stream, &p_ermit::peer::Policy::OwnUserOrRoot)?;      // read or drop
```

## Publishing

Written for the `procession` workspace, where `p-act` re-exports `peer` and `settings` (not the other modules) for the programs that already depend on `p-act`.
**Nobody has checked the name `p-ermit` against crates.io**, and publishing is not decided (`publish = false`).

Licence: MIT OR Apache-2.0.
