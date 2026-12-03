# p-ermit-py - specification

The Python package `p_ermit`, for programs in Python that must check what they
trust the way procession's Rust programs do. Its first user is an adapter of
place (`crates/p-lace/SPEC.md`, section 7). Every function hands to a function
of `p-ermit` or `p-lace-adapter` that Rust callers use too; no rule is written
a second time.

License: MIT OR Apache-2.0.

## 1. Platforms

The stable ABI (`abi3`) of Python 3.12 and later: one wheel per platform for
every such Python, not the free-threaded builds. x86_64 Linux with the glibc of
Debian 13 or later, and macOS on arm64. Not Linux on aarch64, not musl, not
Windows.

## 2. Errors

A refusal is `p_ermit.Error`, a `ValueError`, with the text of the Rust error:
it names a path, a key or a position, never a value. An argument of a wrong
Python type is a `TypeError`.

## 3. Modules

| Function | Gives |
|---|---|
| `p_ermit.text.check(s)` | `None`; raises for a control character, a bidirectional mark or a line or paragraph separator |
| `p_ermit.text.escape(s)`, `escape_bytes(b)` | an object with `text` and `flagged`; `str()` of it is `text` |
| `p_ermit.text.escape_clipped(s, limit)` | an object with `text`, `flagged`, `clipped`, `full_len` |
| `p_ermit.text.unescape(s)` | the text, or `None` if `s` is not in the escaped form or stands for bytes that are not UTF-8 |
| `p_ermit.json.loads(s)`, `check(s)` | the value of a `str` or `bytes` document; `None`. A repeated key at any depth raises and names its path |
| `p_ermit.settings.read_checked(path, limit)` | the bytes of a file only root or the running user can write, at most `limit` |
| `p_ermit.settings.read_json(path, limit)` | `read_checked`, then `p_ermit.json.loads` |
| `p_ermit.settings.read_secret(path)` | the bytes of a file nobody else can read or write, at most 1 MiB |
| `p_ermit.settings.read_secret_optional(path)` | as `read_secret`; `None` if there is no such file |
| `p_ermit.adapter.read_call(argv, stdin)` | the call: the verb from the last of `argv`, the object from `stdin` (`sys.stdin` or a binary stream), at most 4 MiB |
| `p_ermit.adapter.check_params(describe, call)` | `None`; raises unless the parameters of the `act` `call` fit the schema of its action in the `dict` `describe` and are among that action's choices (`crates/p-lace/SPEC.md`, 7.2), by the core's validator and resolver |
| `p_ermit.adapter.answer(obj)` | writes the `dict` (`schema_version` is added) and raises `SystemExit(0)` |
| `p_ermit.adapter.refuse(message)`, `unreachable(message)` | writes `{"message": ...}` and raises `SystemExit(1)`, `SystemExit(2)` |

A call has `verb`, `config`, `resource`, `reservations`, `applied`, `action`,
`params` and `caller`, the members of the contract's input as `dict`, `list`
and `str`; one that the verb does not have is `None`, and so is `applied` where
the core holds none (`crates/p-lace/SPEC.md`, 7.2). Times are RFC 3339 text. `check_params` checks the call as `read_call` read it: what a
script changes in these `dict`s and `list`s is not in it.

## 4. Numbers

A number is handed on only as written. A document is refused that has an
integer beyond 64 bits, or a number with a fraction or an exponent that is not
the one its nearest double is written as in the shortest form
(`0.1000000000000000000001`, `1e-400`); a value to be written is refused for an
integer beyond 64 bits or a number that is not finite.

## 5. Answers

Every key and string of an answer keeps the text rule of `p_ermit::text`. One
that does not raises `p_ermit.Error` with its path from `$`, and nothing is
written. Text the adapter did not write goes through `escape` first. A value
that is not JSON (`None`, `bool`, `int`, `float`, `str`, `list`, `tuple`, `dict`
with `str` keys) is refused, nothing is converted into one; so is a value
nested deeper than 128, and an answer of more than 1 MiB.

The end of the process is Python's: `SystemExit` runs `finally` blocks, and an
adapter does not catch it. An adapter that prints to standard output spoils its
answer.

An exception nobody catches ends Python with code 1 and no answer on standard
output, which the contract reads as a failure, not as a refusal.

## 6. Not offered

TOML settings, a socket's peer, a socket given to a group, `p-ermit`'s test
support, and the core's side of the contract. No type stubs.

## 7. Tests

`tests/python.rs` loads the module cargo built into `python3` (or
`P_ERMIT_PYTHON`): the core of place runs the dummy adapter through every verb,
the dummy adapter takes the choices the core offers and no other, and
`tests/traps.py` asks for what must be refused. Without a Python 3.12 or
later they print `SKIPPED` and pass, unless `P_ERMIT_REQUIRE_PYTHON` is set
(the sweep on Linux, `ci/linux` and the release's build set it).

## 8. Building

`cargo build` makes the extension module without a Python interpreter
(`.cargo/config.toml`). The wheel is made by `ci/package/wheel.sh` with the
`maturin` of `ci/package/maturin.txt`.
