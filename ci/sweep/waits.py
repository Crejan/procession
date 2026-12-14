#!/usr/bin/env python3
"""a_test_waits_for_an_event_or_moves_its_own_clock_never_for_the_machine

Finds every real-time wait in the test code and test scripts of the workspace and holds each against ci/sweep/waits.list
(the rule: doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md).

  python3 ci/sweep/waits.py               every wait is listed or is the hang guard, and every listed one is there
  python3 ci/sweep/waits.py --candidate   the same, and no line of the list is `owed`
  python3 ci/sweep/waits.py --propose     list lines for what is not listed, to copy and give a reason
  python3 ci/sweep/waits.py --root DIR    another tree (the script's own tests)

Exit 0: green. 1: an unlisted wait, a listed one that is gone, an owed line at a candidate, a second hang guard in a
crate. 2: the list cannot be read.

WHAT IS TEST CODE. Rust: files under tests/ or testing/ and examples/, files named tests.rs, testing.rs, *_tests.rs,
items under `#[cfg(...test...)]` or `#[test]`, and the files of modules declared under such an attribute. Shell and
Python: files under a tests/ or hand-test/ directory and files named *-test.sh, test_*.py, *_test.py. Swift: files
under tests/, Tests/, FrontChecks/, fake/, scripted/, tools/ and hand-test/.

WHAT IS A WAIT. By kind: `sleep`; `timed-wait` (a receive, wait or join with a limit); `socket-limit` (a read, write or
connect limit); `clock` (the real clock read: a deadline poll, an assertion on elapsed time); `duration` (a literal
length of real time on a line of Rust or Swift test code that names it as a limit: timeout, deadline, window, grace,
tick, pause and the like, which a program under test then waits out);
`command-limit` (a limit around a command, and a script's own patience variable). A shell program inside a string of Rust, Swift
or Python code (a stand-in a test writes) counts too, also after an escaped newline in it.

THE HANG GUARD. A limit that is the crate's one constant HANG_GUARD (in a script: $HANG_GUARD; Swift: hangGuard) and
nothing else needs no list line. The helper's own pauses and clock reads are listed with the kind `guard`.

WHOLE FILES. Two kinds of line take a whole file, with `*` as function and as line: `owed` (a file that is still to be
mended; none is left at a candidate) and `hand` (a script or a driver that a person runs against the real system: only
under hand-test/ outside its tests/, under tools/ or under examples/). A new wait in such a file is not reported.

WHAT THIS CANNOT SEE, and the list does not cover:
  - a test that waits out a limit of the product without naming a length (a product constant it simply runs into);
  - a wait inside product code or inside another crate's product code that a test calls;
  - a length of time whose line does not name it as a limit (an argument by its place alone);
  - a deadline computed from the wall clock (SystemTime::now, `date` without +%s) with no sleep or limit beside it;
  - a wait spelled in a way the patterns below do not know (a busy loop, a count of iterations without a pause, a
    number of seconds handed to a script's own waiting function);
  - a command put together before it runs: the program's name in a variable or joined from two pieces, program and
    length apart in a list (Python's subprocess) or on two lines;
  - a blocking call without a limit in test code (Command::output, status, wait, a helper that runs a program to its
    end): it has neither a length of time nor a clock read, and a hang there lasts until the sweep's own ceiling;
  - a race with no wait at all: a reader that meets a half-written file; a port or a name that a test finds by taking it
    and letting it go (bind port 0, close, use the number; a Unix listener dropped to leave a dead socket) and that
    anything else on the machine may have by then. Whether and where a value is dropped is not in the text a pattern
    sees. A test holds what it relies on (`p_ermit::testing`: HeldPort, RefusingPort, dead_socket) or the program under
    test binds port 0 and says its port;
  - a new wait in a file that a `hand` or `owed` line takes as a whole.
A wait hidden in a test helper is seen where the helper is written, in whichever crate that is, and listed there once:
the callers are not listed. Those are found by reading.
"""

import argparse
import collections
import os
import re
import sys

LIST = "ci/sweep/waits.list"
ROOTS = ("crates", "ci", "mac")
SKIP_DIRS = {"target", ".build", "__pycache__", ".git", "node_modules", "worktrees", ".gc"}
GUARD_KIND, OWED_KIND, HAND_KIND = "guard", "owed", "hand"
WHOLE_FILE = (OWED_KIND, HAND_KIND)
KINDS = ("sleep", "timed-wait", "socket-limit", "clock", "duration", "command-limit", GUARD_KIND) + WHOLE_FILE

Hit = collections.namedtuple("Hit", "path line function kind text")
QUOTE = "\x01"  # in `strings`, the place where a literal starts; not a blank to `strip`


# -- source text -------------------------------------------------------------------------------------------------------------

def split_code(text, swift=False):
    """(code, strings): `code` is `text` with comments and the inside of string and character literals blanked, line for
    line; `strings` holds the inside of the string literals at their places, QUOTE where one starts, everything else
    blanked."""
    code = list(text)
    strings = [c if c == "\n" else " " for c in text]
    i, n = 0, len(text)

    def blank(a, b, keep):
        for k in range(a, b):
            if text[k] != "\n":
                code[k] = " "
                if keep:
                    strings[k] = text[k]

    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j, False)
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j, False)
            i = j
        elif not swift and c in "rbc" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")) \
                and re.match(r'(?:b|c)?r#*"', text[i:i + 12]):
            m = re.match(r'(?:b|c)?r(#*)"', text[i:])
            close = '"' + m.group(1)
            a = i + m.end()
            j = text.find(close, a)
            j = n if j < 0 else j
            strings[a - 1] = QUOTE
            blank(a, j, True)
            i = j + len(close)
        elif swift and text.startswith('"""', i):
            j = text.find('"""', i + 3)
            j = n if j < 0 else j
            strings[i + 2] = QUOTE
            blank(i + 3, j, True)
            i = j + 3
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            strings[i] = QUOTE
            blank(i + 1, min(j, n), True)
            i = j + 1
        elif not swift and c == "'":
            m = re.match(r"'(?:\\(?:u\{[0-9a-fA-F_]*\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'", text[i:])
            if m:
                blank(i + 1, i + m.end() - 1, False)
                i += m.end()
            else:
                i += 1  # a lifetime
        else:
            i += 1
    return "".join(code), "".join(strings)


def item_end(code, start):
    """The index after the item that starts at `start`: its closing brace, or the `;` of an item without a body."""
    depth, i, n = 0, start, len(code)
    while i < n:
        c = code[i]
        if c in "([":
            depth += 1
        elif c in ")]":
            depth -= 1
        elif c == ";" and depth == 0:
            return i + 1
        elif c == "{" and depth == 0:
            braces = 0
            while i < n:
                if code[i] == "{":
                    braces += 1
                elif code[i] == "}":
                    braces -= 1
                    if braces == 0:
                        return i + 1
                i += 1
            return n
        i += 1
    return n


def line_of(text, index):
    return text.count("\n", 0, index) + 1


def functions_by_line(code, keyword):
    """line number -> the name of the innermost function around it."""
    spans = []
    for m in re.finditer(r"\b%s\s+([A-Za-z_][A-Za-z0-9_]*)" % keyword, code):
        spans.append((line_of(code, m.start()), line_of(code, item_end(code, m.end())), m.group(1)))
    names = {}
    for first, last, name in spans:  # in order of their start: an inner one overwrites the outer one
        for line in range(first, last + 1):
            names[line] = name
    return names


# -- Rust --------------------------------------------------------------------------------------------------------------------

ATTRIBUTE = re.compile(r"#\[\s*(?:cfg\s*\(|test\s*\])")


def test_only(predicate):
    """Whether the `cfg` predicate holds in test builds only: `any(target_os = "macos", test)` is product code."""
    predicate = predicate.strip()
    call = re.match(r"(all|any|not)\s*\((.*)\)$", predicate, re.S)
    if not call:
        feature = re.match(r'feature\s*=\s*"([^"]*)"$', predicate)
        return predicate == "test" or bool(feature and "test" in feature.group(1))
    parts, depth, last, body = [], 0, 0, call.group(2)
    for i, c in enumerate(body):
        depth += {"(": 1, ")": -1}.get(c, 0)
        if c == "," and depth == 0:
            parts.append(body[last:i])
            last = i + 1
    parts.append(body[last:])
    parts = [p for p in parts if p.strip()]
    if call.group(1) == "all":
        return any(test_only(p) for p in parts)
    return call.group(1) == "any" and bool(parts) and all(test_only(p) for p in parts)


def test_attribute(raw):
    """Whether the attribute `raw` puts its item into test builds only."""
    if re.match(r"#\[\s*test\s*\]", raw):
        return True
    inner = re.match(r"#\[\s*cfg\s*\((.*)\)\s*\]$", raw, re.S)
    return bool(inner and test_only(inner.group(1)))


ITEM = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:async|unsafe|const|extern(?:\s+\S+)?)\s+)*"
                  r"(?:fn|mod|struct|enum|union|impl|use|const|static|trait|type|macro_rules)\b")


def part_end(code, start):
    """The index after a field, a statement, an arm or an expression that carries an attribute."""
    depth, i, n = 0, start, len(code)
    while i < n:
        c = code[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth < 0:
                return i
            if depth == 0 and c == "}" and not re.compile(r"\s*(?:else\b|[.;,?])").match(code, i + 1):
                return i + 1
        elif c in ";," and depth == 0:
            return i + 1
        i += 1
    return n


def attribute_end(code, start):
    depth, i = 0, code.index("[", start)
    while i < len(code):
        depth += {"[": 1, "]": -1}.get(code[i], 0)
        i += 1
        if depth == 0:
            break
    return i


def rust_regions(text, code):
    """([(first line, last line)] of test items, [(module, path attribute)] of test modules in other files)."""
    regions, modules = [], []
    for m in ATTRIBUTE.finditer(code):
        end = attribute_end(code, m.start())
        if not test_attribute(text[m.start():end]):
            continue
        rest = end
        path = None
        while True:  # further attributes of the same item
            skip = re.compile(r"\s*#\[").match(code, rest)
            if not skip:
                break
            after = attribute_end(code, rest)
            named = re.search(r'#\[\s*path\s*=\s*"([^"]+)"', text[rest:after])
            path = named.group(1) if named else path
            rest = after
        stop = item_end(code, rest) if ITEM.match(code, rest) else part_end(code, rest)
        regions.append((line_of(code, m.start()), line_of(code, stop - 1)))
        declared = re.compile(r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;").match(code, rest)
        if declared:
            modules.append((declared.group(1), path))
    return regions, modules


def rust_test_file(rel):
    parts = rel.split("/")
    name = parts[-1]
    return (any(p in ("tests", "testing", "examples", "benches") for p in parts[:-1])
            or name in ("tests.rs", "testing.rs") or name.endswith(("_tests.rs", "_test.rs")))


def declared_modules(rel, text, code):
    """Every `mod x;` of the file as (module, path attribute)."""
    found = []
    for m in re.finditer(r"(?m)^[ \t]*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;", code):
        before = text[:m.start()].rstrip().rsplit("\n", 1)[-1]
        named = re.search(r'#\[\s*path\s*=\s*"([^"]+)"', before)
        found.append((m.group(1), named.group(1) if named else None))
    return found


def module_files(rel, module, path, known):
    base = os.path.dirname(rel)
    stem = os.path.basename(rel)[:-3]
    own = base if stem in ("lib", "main", "mod") else os.path.join(base, stem)
    if path:
        candidates = [os.path.join(base, path)]
    else:
        candidates = [os.path.join(own, module + ".rs"), os.path.join(own, module, "mod.rs"),
                      os.path.join(base, module + ".rs")]
    for candidate in candidates:
        candidate = os.path.normpath(candidate).replace(os.sep, "/")
        if candidate in known:
            return [candidate]
    return []


GUARD_ARGUMENT = re.compile(r"[(,]\s*(?:Some\(\s*)?(?:[A-Za-z_]\w*::)*HANG_GUARD\s*(?:\)|,|$)")
LIMIT_NAME = re.compile(r"(?i)time_?outs?|deadline|window|grace|patience|within|limit|wait|pause|\bping|\btick|interval|"
                        r"silen|idle|settl|keep_?alive|handshake|\bio\s*:|until|up_to")
FAKE_TIME = re.compile(r"\badvance\w*\(|UNIX_EPOCH|since_unix_epoch|from_unix")

RUST = (
    ("sleep", re.compile(r"\b(?:sleep|sleep_ms|sleep_until|park_timeout|park_timeout_ms)\s*\(")),
    ("timed-wait", re.compile(r"\b(?:recv_timeout|recv_deadline|wait_timeout|wait_timeout_while|wait_timeout_ms|"
                              r"join_timeout)\s*\(")),
    ("socket-limit", re.compile(r"\b(?:set_read_timeout|set_write_timeout|connect_timeout)\s*\((?!\s*None\b)")),
    ("clock", re.compile(r"\bInstant::now\b|\.elapsed\s*\(\)|\b(?:checked_|saturating_)?duration_since\s*\(")),
    ("duration", re.compile(r"\bDuration::(?:from_(?:secs|millis|micros|nanos|secs_f32|secs_f64|mins|hours)|new)\b")),
)

# Shell, also inside a string of a Rust or Swift file (a stand-in program a test writes).
COMMAND_START = (r"(?:^|[;&|(){}`!]|\$\(|\b(?:then|do|else|exec|if|while|until|command|nohup|setsid|env)\b|[\"'])\s*"
                 r"(?:[A-Za-z_]\w*=[^\s;&|]*\s+)*")
# A length: digits, a variable, or what a format string or a Swift interpolation fills in.
LENGTH = r"[\"']?(?:[0-9$]|\{|\\\()"
PROGRAM_PATH = r"(?:/(?:usr/)?bin/)?"
SHELL = (
    ("sleep", re.compile(COMMAND_START + PROGRAM_PATH
                         + r"sleep\s+(?!infinity\b)(?![\"']?\$\{?HANG_GUARD\b)(?:[\"']?\.|" + LENGTH + r")")),
    ("command-limit", re.compile(
        r"\btime_limit\s+(?![\"']?\$(?:\(\([^)]*)?\{?HANG_GUARD\b)[\"']?[0-9$]|"
        + COMMAND_START + PROGRAM_PATH + r"timeout\s+(?:--?[A-Za-z-]+(?:[= ][0-9A-Z]+)?\s+)*(?![\"']?\$\{?HANG_GUARD\b)"
        + LENGTH +
        r"|\bread\s+(?:-[A-Za-z]+\s+)*-[A-Za-z]*t\s*[\"']?[0-9$]"
        r"|--max-time\b|--connect-timeout\b|ConnectTimeout=|\bflock\s+(?:-[A-Za-z]+\s+)*-w\b"
        r"|\b[A-Za-z_]*(?:PATIENCE|TIMEOUT|DEADLINE|GRACE|patience|deadline)[A-Za-z_]*=[\"']?[0-9]")),
    ("clock", re.compile(r"\$\{?SECONDS\b|\bSECONDS=|\bdate\s+(?:-u\s+)?[\"']?\+%s")),
)
PYTHON = (
    ("sleep", re.compile(r"\b(?:time|asyncio)\.sleep\s*\(")),
    ("clock", re.compile(r"\btime\.(?:time|monotonic|perf_counter)\s*\(\)")),
    ("timed-wait", re.compile(r"\btimeout\s*=\s*(?!None\b)(?!HANG_GUARD\b)[0-9A-Za-z_]|\.(?:wait|join)\(\s*[0-9]"
                              r"|\bselect\.select\([^()]*,[^(),]*,[^(),]*,\s*(?!HANG_GUARD\b)[0-9A-Za-z_]")),
    ("socket-limit", re.compile(r"\bsettimeout\(\s*(?!None\b)(?!HANG_GUARD\b)")),
    ("command-limit", re.compile(r"\bsignal\.alarm\(")),
)
SWIFT = (
    ("sleep", re.compile(r"\b(?:sleep|usleep|nanosleep)\s*\(|\.sleep\s*\(")),
    ("timed-wait", re.compile(r"\.wait\(\s*(?:timeout|wallTimeout|until)\s*:|\basyncAfter\b|\bTimer\.|\bpoll\(&")),
    ("clock", re.compile(r"\bDate\(\)|\btimeIntervalSince\w*|\bDispatchTime\.now\b|\.now\(\)\s*\+|\bContinuousClock\b")),
    ("duration", re.compile(r"\b\w*(?:[Tt]imeout|[Dd]eadline|[Gg]race|[Pp]atience|[Ww]ithin|[Ss]econds)\w*\s*[:=]\s*\.?"
                            r"(?:(?:seconds|milliseconds)\()?[0-9]")),
)


def matches(patterns, line):
    return [kind for kind, pattern in patterns if pattern.search(line)]


def program_matches(patterns, text):
    """`matches` for text that may hold a program: read as it stands, and with a command starting at each escaped newline
    (at any depth of quoting: a printf or an `echo -e` unfolds it later) and at each string literal."""
    broken = re.sub(r"\\+t", " ", re.sub(r"\\+[nr]|" + QUOTE, " ; ", text))
    return matches(patterns, text.replace(QUOTE, " ").strip()) + matches(patterns, broken.strip())


def rust_hits(rel, text, code, strings, whole):
    regions = [(1, text.count("\n") + 1)] if whole else rust_regions(text, code)[0]
    if not regions:
        return []
    inside = set()
    for first, last in regions:
        inside.update(range(first, last + 1))
    names = functions_by_line(code, "fn")
    hits = []
    for number, (line, string, original) in enumerate(zip(code.split("\n"), strings.split("\n"), text.split("\n")), 1):
        if number not in inside:
            continue
        found = []
        if not re.match(r"\s*(?:pub\s+)?use\s", line):
            guarded = bool(GUARD_ARGUMENT.search(line))
            for kind in matches(RUST, line):
                if guarded and kind in ("timed-wait", "socket-limit"):
                    continue
                if kind == "duration" and (not LIMIT_NAME.search(line) or FAKE_TIME.search(line)
                                           or re.search(r"const\s+HANG_GUARD\b", line)):
                    continue
                if kind == "clock" and "UNIX_EPOCH" in line:
                    continue
                found.append(kind)
        if string.strip():
            found += program_matches(SHELL, string) + program_matches(PYTHON[:1], string)
        if found:  # one line, one entry
            hits.append(Hit(rel, number, names.get(number, "-"), found[0], " ".join(original.split())))
    return hits


# -- scripts and Swift -------------------------------------------------------------------------------------------------------

def without_comment(line):
    quote = None
    i = 0
    while i < len(line):
        c = line[i]
        if c == "\\" and quote != "'":
            i += 2
            continue
        if quote:
            quote = None if c == quote else quote
        elif c in "\"'":
            quote = c
        elif c == "#" and (i == 0 or line[i - 1] in " \t;"):
            return line[:i]
        i += 1
    return line


def script_hits(rel, text, python):
    # A shell script may carry Python in a here-document, a Python one a shell program in a string.
    patterns, carried = (PYTHON, SHELL) if python else (SHELL + PYTHON[:2], ())
    hits, function = [], "-"
    for number, original in enumerate(text.split("\n"), 1):
        line = without_comment(original)
        defined = re.match(r"(\s*)def\s+(\w+)", line) if python else re.match(r"\s*(?:function\s+)?([A-Za-z_]\w*)\s*\(\)", line)
        if defined:
            function = defined.group(2 if python else 1)
        elif python and line and not line[0].isspace():
            function = "-"
        found = program_matches(patterns, line)
        if python and re.search(r"[\"']", line):
            found += program_matches(carried, line)
        if found:
            hits.append(Hit(rel, number, function, found[0], " ".join(original.split())))
        if not python and (re.match(r"\}", line) or (defined and re.search(r"\}\s*$", line))):
            function = "-"
    return hits


def swift_hits(rel, text):
    code, strings = split_code(text, swift=True)
    names = functions_by_line(code, "func")
    hits = []
    for number, (line, string, original) in enumerate(zip(code.split("\n"), strings.split("\n"), text.split("\n")), 1):
        found = matches(SWIFT, line)
        if "hangGuard" in line:
            found = [k for k in found if k not in ("timed-wait", "duration")]
        if string.strip():
            found += program_matches(SHELL, string) + program_matches(PYTHON[:1], string)
        if found:
            hits.append(Hit(rel, number, names.get(number, "-"), found[0], " ".join(original.split())))
    return hits


def script_test_file(rel):
    parts = rel.split("/")
    name = parts[-1]
    return (any(p in ("tests", "hand-test") for p in parts[:-1]) or name.endswith(("-test.sh", "_test.py"))
            or name.startswith("test_"))


def swift_test_file(rel):
    return any(p in ("tests", "Tests", "FrontChecks", "fake", "scripted", "tools", "hand-test") for p in rel.split("/")[:-1])


# -- the tree ----------------------------------------------------------------------------------------------------------------

def tree(root):
    for top in ROOTS:
        for directory, dirs, files in os.walk(os.path.join(root, top)):
            dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS)
            for name in sorted(files):
                if os.path.islink(os.path.join(directory, name)) or not os.path.isfile(os.path.join(directory, name)):
                    continue  # a fixture's link, which may lead nowhere
                yield os.path.relpath(os.path.join(directory, name), root).replace(os.sep, "/")


def read(root, rel):
    with open(os.path.join(root, rel), encoding="utf-8", errors="replace") as f:
        return f.read()


def shell_file(rel, text):
    return rel.endswith(".sh") or (rel.count(".") == 0 and text.startswith("#!") and "sh" in text.split("\n", 1)[0])


def rust_files(root, files):
    """({file: (text, code, strings)} of the Rust files, the set of those that are whole files of test code)."""
    rust = {}
    for rel in files:
        if rel.endswith(".rs"):
            text = read(root, rel)
            rust[rel] = (text,) + split_code(text)

    # Whole files of test code: by name, and the modules declared under a test attribute, and theirs.
    whole = {rel for rel in rust if rust_test_file(rel)}
    todo = list(whole)
    for rel, (text, code, _) in rust.items():
        for module, path in rust_regions(text, code)[1]:
            for found in module_files(rel, module, path, rust):
                if found not in whole:
                    whole.add(found)
                    todo.append(found)
    while todo:
        rel = todo.pop()
        text, code, _ = rust[rel]
        for module, path in declared_modules(rel, text, code):
            for found in module_files(rel, module, path, rust):
                if found not in whole:
                    whole.add(found)
                    todo.append(found)
    return rust, whole


def scan(root):
    """(hits, second hang guards)."""
    files = list(tree(root))
    rust, whole = rust_files(root, files)

    hits, guards = [], collections.defaultdict(list)
    for rel in files:
        crate = "/".join(rel.split("/")[:2]) if rel.startswith("crates/") else rel.split("/")[0]
        if rel in rust:
            text, code, strings = rust[rel]
            hits += rust_hits(rel, text, code, strings, rel in whole)
            for m in re.finditer(r"\b(?:const|static)\s+HANG_GUARD\b", code):
                guards[(crate, "Rust")].append("%s:%d" % (rel, line_of(code, m.start())))
        elif rel.endswith(".swift"):
            if swift_test_file(rel):
                hits += swift_hits(rel, read(root, rel))
        elif script_test_file(rel):
            if rel.endswith(".py"):
                hits += script_hits(rel, read(root, rel), python=True)
            else:
                text = read(root, rel)
                if shell_file(rel, text):
                    hits += script_hits(rel, text, python=False)
    second = ["%s has %d definitions of HANG_GUARD in %s, one is allowed: %s" % (crate, len(where), language, ", ".join(where))
              for (crate, language), where in sorted(guards.items()) if len(where) > 1]
    return hits, second


# -- the list ----------------------------------------------------------------------------------------------------------------

Entry = collections.namedtuple("Entry", "number path function kind text reason")


def run_by_hand(rel):
    parts = rel.split("/")[:-1]
    return "tests" not in parts and any(p in ("hand-test", "tools", "examples") for p in parts)


def read_list(path):
    entries, wrong = [], []
    try:
        with open(path, encoding="utf-8") as f:
            lines = f.read().split("\n")
    except OSError as e:
        return None, [str(e)]
    for number, line in enumerate(lines, 1):
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 5 or not all(f.strip() for f in fields):
            wrong.append("%s:%d: five fields with a tab between them: path, function, kind, line, reason" % (LIST, number))
            continue
        entry = Entry(number, *fields)
        if entry.kind not in KINDS:
            wrong.append("%s:%d: unknown kind %s (one of %s)" % (LIST, number, entry.kind, ", ".join(KINDS)))
        elif (entry.kind in WHOLE_FILE) != (entry.function == "*" and entry.text == "*"):
            wrong.append("%s:%d: an owed or hand line, and no other, has * as function and as line" % (LIST, number))
        elif entry.kind == HAND_KIND and not run_by_hand(entry.path):
            wrong.append("%s:%d: a hand line takes only a file under hand-test/ (not its tests/), tools/ or examples/"
                         % (LIST, number))
        else:
            entries.append(entry)
    return entries, wrong


def judge(hits, entries):
    """(hits that no line of the list covers, lines that cover nothing). A line covers one wait; an owed or hand line a
    file."""
    whole = {e.path for e in entries if e.kind in WHOLE_FILE}
    open_lines = collections.defaultdict(list)
    for e in entries:
        if e.kind not in WHOLE_FILE:
            open_lines[(e.path, e.function, e.text)].append(e)
    unlisted, used = [], set()
    for hit in hits:
        lines = open_lines.get((hit.path, hit.function, hit.text))
        if lines:
            used.add(lines.pop(0).number)
        elif hit.path in whole:
            used.update(e.number for e in entries if e.kind in WHOLE_FILE and e.path == hit.path)
        else:
            unlisted.append(hit)
    return unlisted, [e for e in entries if e.number not in used]


def main():
    arguments = argparse.ArgumentParser(add_help=True)
    arguments.add_argument("--candidate", action="store_true")
    arguments.add_argument("--propose", action="store_true")
    arguments.add_argument("--root", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
    options = arguments.parse_args()
    root = os.path.normpath(options.root)

    entries, wrong = read_list(os.path.join(root, LIST))
    if wrong:
        print("\n".join("FAIL " + w for w in wrong))
        return 2
    hits, second = scan(root)
    unlisted, stale = judge(hits, entries)
    if options.propose:
        for h in unlisted:
            print("\t".join((h.path, h.function, h.kind, h.text, "REASON")))
        return 0
    for h in unlisted:
        print("FAIL unlisted wait (%s) %s:%d in %s: %s" % (h.kind, h.path, h.line, h.function, h.text))
    for e in stale:
        print("FAIL listed, not there: %s:%d: %s %s %s" % (LIST, e.number, e.path, e.function, e.text))
    for s in second:
        print("FAIL " + s)
    owed = [e for e in entries if e.kind == OWED_KIND]
    by_hand = [e for e in entries if e.kind == HAND_KIND]
    refused = owed if options.candidate else []
    for e in refused:
        print("FAIL owed at a candidate: %s:%d: %s (%s)" % (LIST, e.number, e.path, e.reason))
    red = bool(unlisted or stale or second or refused)
    print("%s: %d waits, %d listed one by one, %d files run by hand, %d files owed" % (
        "red" if red else "green", len(hits), len(entries) - len(owed) - len(by_hand), len(by_hand), len(owed)))
    if unlisted:
        print("A test waits for an event or moves its own clock (doc/adr/a-test-waits-for-an-event-or-moves-its-own-clock.md):"
              " mend the wait, or name it in %s with its reason (--propose writes the line)." % LIST)
    return 1 if red else 0


if __name__ == "__main__":
    sys.exit(main())
