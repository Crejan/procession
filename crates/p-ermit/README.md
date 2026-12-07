# p-ermit

What may be trusted on a Unix system, checked the same way by every program that asks:

- **a settings file**, by its owner and mode (`p_ermit::settings`): a regular file, owned by root or by the user that
  runs the program, not writable by its group or by others, within a size limit. The checks are made **on the open
  file** (no gap between check and read). The errors say what to do (`run chmod 600 <path>`), never hold a value from
  the file, and tell a missing file (`SettingsError::NotFound`) from every other problem.
- **a secret file**, such as a password file (`read_secret_checked`, `read_secret_optional`, `check_open_secret`): the same, but
  with no permission bit at all for group or others (reading is as bad as writing). The refusal gives the exact
  `chmod 600 <path>` or `chown` for the caller's path; the content is never in an error.
- **text from elsewhere** (`p_ermit::text`): `check` is the rule for what is refused (no control characters, no
  bidirectional marks, no U+2028 or U+2029); `escape`, `escape_bytes`, `escape_clipped`, `unescape` are the one escape form for diagnostic data
  that is shown or passed on instead: `\u{202e}`, `\x{ff}` for bytes that are not UTF-8, `\\` for a backslash,
  reversible, and the result passes `check`.
- **JSON with no repeated key** (`p_ermit::json`, feature `json`: `serde_json`): `parse`, `parse_slice`, `check`, `from_str`,
  `from_slice` refuse an object with a key twice **at every depth** (never the first, never the last), with an error that
  names the path (`services[0].host`) and no value. `serde_json` alone keeps the last of a repeated key in a `Value` or a
  map. `check_numbers` refuses a document with a number that a `Value` would round.
- **a TOML settings file** (feature `toml`, off by default; brings `toml` 0.9 and `serde`): `read_toml`,
  `read_toml_optional`, `parse_toml`, with the same checks, and errors that name the offending *key* and its line and
  column but never print a *value*. Unknown keys are refused by the caller's own `#[serde(deny_unknown_fields)]`;
  `toml` itself refuses a key given twice and text after the document.
- **a Unix socket's peer** (`p_ermit::peer`): user, group, process and program of the connecting process (Linux:
  `SO_PEERCRED` and `/proc/<pid>/exe`; macOS: `getpeereid`, `LOCAL_PEERPID` and `proc_pidpath`). *Read or drop*: a `Peer`
  exists only if its credentials were read, and `admit`/`accept` never treat "could not read" as anyone. A throttled log
  line, at most one per interval per socket, goes to a sink the caller gives.
- **a Unix socket given to a group** (`p_ermit::socket::give_to_group`): after the caller's bind, mode 0600, the
  group, mode 0660, and a last look at the file that refuses anything but a socket of this process's uid, of that
  group, mode 0660. The bind and the cleanup after a refusal stay with the caller.

- **libxpc on a Mac** (`p_ermit::xpc`): a client of a Mach service with a code signing requirement on its peer, a
  listener that gives every connection that requirement and reads the peer's user from the connection, the team of
  the program's own signature, and `developer_id_requirement`, the one text of the requirement (pledge's key holder
  and preserve's snapshot helper). The calls into libxpc build for macOS only (`block2`, only there); the events, the
  connection and the requirement's text are on every system, so that what uses them is tested against a model.

- **a program that is started** (`p_ermit::spawn::StdioOnly`): `command.stdio_only()` gives it descriptors 0 to 2 and no
  other of this process, by marking every one above 2 close-on-exec in the child. On Apple targets `std` sets
  close-on-exec on a new socket or pipe in a second call, so a spawn on another thread can pass it on otherwise.

libc only by default (macOS adds `block2` for `p_ermit::xpc`). Unix only (except `text`, which is portable). Minimum Rust 1.91.

## Use

```rust,ignore
let bytes = p_ermit::settings::read_checked(Path::new("/etc/prog.conf"), 1 << 20)?;   // the checks, then the bytes
let cfg: Config = p_ermit::settings::read_toml(Path::new("/etc/prog.toml"))?;          // feature `toml`
let peer = p_ermit::peer::admit(&stream, &p_ermit::peer::Policy::OwnUserOrRoot)?;      // read or drop
```

## Publishing

Written for the `procession` workspace, where `p-act` re-exports it for the programs that already depend on `p-act`.
**Nobody has checked the name `p-ermit` against crates.io**, and publishing is not decided (`publish = false`).

Licence: MIT OR Apache-2.0.
