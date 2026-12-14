#!/usr/bin/env python3
"""a_test_on_a_persons_mac_reaches_only_state_of_its_own

Finds, in the test code and the test scripts of the workspace, every place where a test can reach the state of the person
who runs it (the step 3 of ci/package/release.sh runs every test on a person's Mac, unattended) without the test naming
where its own state is, and holds each against ci/sweep/state.list (the rule: doc/mac-tests-and-the-persons-state.md).

  python3 ci/sweep/state.py               every such place is listed, and every listed one is there
  python3 ci/sweep/state.py --candidate   the same, and no line of the list is `owed`
  python3 ci/sweep/state.py --propose     list lines for what is not listed, to copy and give a reason
  python3 ci/sweep/state.py --root DIR    another tree (the script's own tests)

Exit 0: green. 1: an unlisted place, a listed one that is gone, an owed line at a candidate, sweep.sh without its git
isolation. 2: the list cannot be read.

WHAT IT LOOKS FOR, by kind. Test code is what ci/sweep/waits.py takes for it (Rust: files under tests/ or testing/ and
examples/, `#[cfg(test)]` items; shell and Python: files under tests/ or hand-test/, *-test.sh).
  fixed-place    Rust: a call that gives a place the product fixes or takes from the person's account, not from what the
                 test passes it (`Paths::resolve(None, ..)`, `Targets::of_this_system`, `state_of_this_system`, `confstr`,
                 the user database's home, the `dirs` crate, `LibXpc`, `MacOwner`, the system's own `Machine`), a read of
                 HOME, SSH_AUTH_SOCK or XDG_*. Shell: `$HOME/` below Library, .ssh, .config, .gnupg or the archives, and
                 `getconf DARWIN_USER_TEMP_DIR`, in a script that does not give itself a HOME of its own. (A string that
                 names a place is not a start: a fixture names /Users/jan, and a test that sets its model up under $SYS
                 names /usr/local; what a program does with such a name is not in the text.)
  system-tool    a program of the system that acts on the person's account, started by name or by its absolute path:
                 security, codesign, launchctl, osascript, open, pbcopy, pbpaste, defaults, tmutil, sudo, spctl, installer,
                 pkgutil, hdiutil, scutil, systemsetup, networksetup, logger (a line in the system log, which carries
                 the person's login), and in Rust a call of `Syslog::new(` (the product's writer of that log). Shell
                 tests have them as stand-ins first on PATH, so a line that puts one there (a stand-in's own name) is not
                 a start; an absolute path is.
  daemon         a server of the system started as the person (sshd).
  kill-by-name   `pkill` or `killall` with no variable in the line: a name that any program of the person may carry.
  binary-state   a test file that starts one of the workspace's own programs (CARGO_BIN_EXE_<name>) and does not name the
                 options by which that program is told where its state is (pledge: --state-dir and --socket-dir; the others
                 in BINARY_STATE below).
  swift-keychain a Swift test that calls the Security framework's keychain functions.
  git-config     a test script that gives git its configuration back (GIT_CONFIG_GLOBAL other than /dev/null, unset).
And one line of its own: ci/sweep/sweep.sh must start with the git isolation (GIT_CONFIG_GLOBAL=/dev/null and
GIT_CONFIG_NOSYSTEM=1 exported), so that the repositories a test makes read no hook, template, signing or name of the
account.

WHAT THIS CANNOT SEE, and the list does not cover:
  - what a program does with its own defaults: a test that names `--state-dir` and not another option of the same program
    that has a default place (the table says which options it asks for, no more); a program that reads a file by an
    absolute path of its own (the product's /etc files, /usr/bin/ssh-keygen): those are read in the product, not here;
  - which of a program's calls reach the system log: a test file that starts `probe` is held to the options it names
    (PROBE_TEST_SANDBOX, env_clear), and a call of it for a verb with neither the sandbox nor PROBE_TEST_AUDIT writes
    a refusal to the system log by /usr/bin/logger, which this reads nowhere. That route is held by the step
    probe-syslog of ci/sweep/sweep.sh (ci/sweep/probe-syslog.sh), which counts the calls of logger a run of p-robe's tests makes;
  - what a test reaches through a helper in another file, a shared module or a library of another crate: a helper is seen
    where it is written, and its callers are not;
  - a place put together at run time (a path built from pieces, a program name in a variable), and a system tool started
    through PATH by a name this list does not know;
  - a stand-in that is missing: a script under test that finds the real `security` because its stand-in was not put
    first on PATH, or because it names the tool by an absolute path the test did not rewrite;
  - what the person's tools do with their own caches and configuration (cargo, rustup, swift, git's system hooks of the
    machine, a `~/.cargo/config.toml`): HOME is the person's unless a test redirects it;
  - a network connection (a loopback port, a host name), a window or a prompt that the system puts up by itself;
  - whether a test that is stated to be Linux's is: only that its `cfg` or its `uname` check is in the file is not read.
"""

import argparse
import collections
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import waits  # noqa: E402  (the same reading of what is test code, and the same list)

LIST = "ci/sweep/state.list"
OWED_KIND = "owed"
KINDS = ("fixed-place", "system-tool", "daemon", "kill-by-name", "binary-state", "swift-keychain", "git-config", OWED_KIND)
Hit = waits.Hit

# What a test of each program must name for its state, as the strings the file has to hold. A program with a place it
# fixes itself (pledge: state and sockets; preserve: its configuration) is given them; `probe`'s tests give it a sandbox
# and an empty environment. pact has no default place at all and is not in the table.
BINARY_STATE = {
    "pledge": ("--state-dir", "--socket-dir"),
    "preserve": ("--config",),
    "probe": ("PROBE_TEST_SANDBOX", "env_clear"),
    "porter": ("--config",),
    "prover": ("--config",),
    "plumber": ("--config", "--types"),
    "p-usher": ("--config",),
    "page": ("--config",),
    "player": ("--config",),
    "place": ("--config",),
}

# A script that gives itself a home of its own (HOME=<something that is not the account's>) reads the person's places by
# no `$HOME/...` of its: the places are then the test's.
HOME_OF_ITS_OWN = re.compile(r"(?m)^[^#\n]*\bHOME=(?!\$\{?HOME\b)[^\s]")
TOOLS = ("security|codesign|launchctl|osascript|open|pbcopy|pbpaste|defaults|tmutil|sudo|spctl|installer|pkgutil|hdiutil|"
         "scutil|systemsetup|networksetup|logger")

RUST_CODE = (
    ("fixed-place", re.compile(
        r"\bPaths::resolve\s*\(\s*None\b|\b(?:Targets::of_this_system|state_of_this_system|LibXpc|MacOwner|SystemKnobs)\b|"
        r"\b(?:Env|Machine|SnapshotMachine)::system\s*\(|\b(?:confstr|getpwuid\w*|getpwnam\w*|home_dir)\s*\(|\bdirs::\w+")),
    # The product's writer of the system log: it starts /usr/bin/logger by absolute path (p-act's audit module).
    ("system-tool", re.compile(r"\bSyslog::new\s*\(")),
)
RUST_TEXT = (
    ("fixed-place", re.compile(r"\benv::var(?:_os)?\s*\(\s*\"(?:HOME|SSH_AUTH_SOCK|XDG_[A-Z_]+)\"")),
    ("system-tool", re.compile(r"Command::new\(\s*\"(?:/usr/(?:s?bin)/|/s?bin/)?(?:" + TOOLS + r")\"")),
    ("daemon", re.compile(r"\"/usr/s?bin/sshd\"")),
)

# A command at the start of a shell command line, with its words after it.
SHELL_START = r"(?:^|[;&|(){}`!]|\$\(|\b(?:then|do|else|exec|if|while|until|command|nohup|setsid|env)\b)\s*"
SHELL = (
    ("fixed-place", re.compile(
        r"\$\{?HOME\}?/(?:Library|\.ssh|\.config|\.gnupg|procession-archives|hand-checks)|"
        r"\bgetconf\s+DARWIN_USER_TEMP_DIR\b|(?<![\w/$.])~/(?:Library|\.ssh|\.config|\.gnupg|procession-archives)")),
    ("system-tool", re.compile(SHELL_START + r"/(?:usr/)?s?bin/(?:" + TOOLS + r")\b")),
    ("kill-by-name", re.compile(SHELL_START + r"(?:/usr/bin/)?(?:pkill|killall)\b(?![^\n]*[$`])")),
    ("git-config", re.compile(r"\bunset\s+GIT_CONFIG_(?:GLOBAL|NOSYSTEM)\b|\bGIT_CONFIG_GLOBAL=(?!/dev/null\b)")),
)
SWIFT = (("swift-keychain", re.compile(r"\bSec(?:Item(?:Add|CopyMatching|Delete|Update)|KeyCreate\w*|Identity\w*|"
                                       r"Certificate(?:Add|Copy)\w*)\s*\(|\bkSecClass\w*")),)


def rust_hits(rel, text, code, strings, whole):
    regions = [(1, text.count("\n") + 1)] if whole else waits.rust_regions(text, code)[0]
    inside = set()
    for first, last in regions:
        inside.update(range(first, last + 1))
    names = waits.functions_by_line(code, "fn")
    hits = []
    for number, (line, original) in enumerate(zip(code.split("\n"), text.split("\n")), 1):
        if number not in inside or re.match(r"\s*(?:pub\s+)?use\s", line):
            continue
        found = [kind for kind, pattern in RUST_CODE if pattern.search(line)]
        stripped = waits.without_comment(original)
        found += [kind for kind, pattern in RUST_TEXT if pattern.search(stripped) and kind not in found]
        if found:
            hits.append(Hit(rel, number, names.get(number, "-"), found[0], " ".join(original.split())))
    # A program of the workspace started without the options that tell it where its state is.
    held = {}
    for number, (line, original) in enumerate(zip(code.split("\n"), text.split("\n")), 1):
        # a start: `Command::new(env!("CARGO_BIN_EXE_x"))` or the constant that holds the path (not a comment, not a path
        # that is only looked at)
        if number in inside and "env!" in line and re.search(r"Command::new|\bconst\b|\bstatic\b", line):
            for m in re.finditer(r"CARGO_BIN_EXE_([A-Za-z0-9_-]+)", original):
                held.setdefault(m.group(1), number)
    for binary, number in sorted(held.items(), key=lambda item: item[1]):
        needed = BINARY_STATE.get(binary)
        if needed and not all(word in text for word in needed):
            hits.append(Hit(rel, number, names.get(number, "-"), "binary-state",
                            " ".join(text.split("\n")[number - 1].split())))
    return hits


def script_hits(rel, text):
    hits, function = [], "-"
    own_home = bool(HOME_OF_ITS_OWN.search(text))
    for number, original in enumerate(text.split("\n"), 1):
        line = waits.without_comment(original)
        defined = re.match(r"\s*(?:function\s+)?([A-Za-z_]\w*)\s*\(\)", line)
        if defined:
            function = defined.group(1)
        for kind, pattern in SHELL:
            if pattern.search(line) and not (kind == "fixed-place" and own_home):
                hits.append(Hit(rel, number, function, kind, " ".join(original.split())))
                break
        if re.match(r"\}", line) or (defined and re.search(r"\}\s*$", line)):
            function = "-"
    return hits


def swift_hits(rel, text):
    code, _ = waits.split_code(text, swift=True)
    names = waits.functions_by_line(code, "func")
    hits = []
    for number, (line, original) in enumerate(zip(code.split("\n"), text.split("\n")), 1):
        for kind, pattern in SWIFT:
            if pattern.search(line):
                hits.append(Hit(rel, number, names.get(number, "-"), kind, " ".join(original.split())))
                break
    return hits


def scan(root):
    files = list(waits.tree(root))
    rust, whole = waits.rust_files(root, files)
    hits = []
    for rel in files:
        if rel in rust:
            if waits.run_by_hand(rel):
                continue
            text, code, strings = rust[rel]
            hits += rust_hits(rel, text, code, strings, rel in whole)
        elif rel.endswith(".swift"):
            if waits.swift_test_file(rel):
                hits += swift_hits(rel, waits.read(root, rel))
        elif waits.script_test_file(rel) and not waits.run_by_hand(rel) and not rel.endswith(".py"):
            text = waits.read(root, rel)
            if waits.shell_file(rel, text):
                hits += script_hits(rel, text)
    return hits


def isolation_missing(root):
    """sweep.sh without the git isolation, as the words of a failure; nothing where it has it."""
    try:
        text = waits.read(root, "ci/sweep/sweep.sh")
    except OSError as e:
        return ["ci/sweep/sweep.sh cannot be read: %s" % e]
    lines = [waits.without_comment(line) for line in text.split("\n")]
    wanted = ("GIT_CONFIG_GLOBAL=/dev/null", "GIT_CONFIG_NOSYSTEM=1")
    exported = any(re.match(r"\s*export\b.*\bGIT_CONFIG_GLOBAL\b.*\bGIT_CONFIG_NOSYSTEM\b", line) for line in lines)
    if all(any(re.search(r"(?:^|\s)" + re.escape(w) + r"(?:\s|$)", line) for line in lines) for w in wanted) and exported:
        return []
    return ["ci/sweep/sweep.sh does not export GIT_CONFIG_GLOBAL=/dev/null and GIT_CONFIG_NOSYSTEM=1: a test's repositories "
            "would read the hooks, templates, signing and name of the account that runs the sweep"]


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
        entry = waits.Entry(number, *fields)
        if entry.kind not in KINDS:
            wrong.append("%s:%d: unknown kind %s (one of %s)" % (LIST, number, entry.kind, ", ".join(KINDS)))
        elif (entry.kind == OWED_KIND) != (entry.function == "*" and entry.text == "*"):
            wrong.append("%s:%d: an owed line, and no other, has * as function and as line" % (LIST, number))
        else:
            entries.append(entry)
    return entries, wrong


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
    hits = scan(root)
    unlisted, stale = waits.judge(hits, entries)
    if options.propose:
        for h in unlisted:
            print("\t".join((h.path, h.function, h.kind, h.text, "REASON")))
        return 0
    for h in unlisted:
        print("FAIL unlisted place (%s) %s:%d in %s: %s" % (h.kind, h.path, h.line, h.function, h.text))
    for e in stale:
        print("FAIL listed, not there: %s:%d: %s %s %s" % (LIST, e.number, e.path, e.function, e.text))
    isolation = isolation_missing(root)
    for word in isolation:
        print("FAIL " + word)
    owed = [e for e in entries if e.kind == OWED_KIND]
    refused = owed if options.candidate else []
    for e in refused:
        print("FAIL owed at a candidate: %s:%d: %s (%s)" % (LIST, e.number, e.path, e.reason))
    red = bool(unlisted or stale or isolation or refused)
    print("%s: %d places, %d listed one by one, %d files owed" % (
        "red" if red else "green", len(hits), len(entries) - len(owed), len(owed)))
    if unlisted:
        print("A test reaches only the state of its own (doc/mac-tests-and-the-persons-state.md): mend the test so that it "
              "names its state, or name the place in %s with its reason (--propose writes the line)." % LIST)
    return 1 if red else 0


if __name__ == "__main__":
    sys.exit(main())
