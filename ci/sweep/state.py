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
  system-copy    a test that COPIES a program of the system (no_test_runs_a_copy_of_a_system_program): `cp`, `install`,
                 `ditto`, `rsync` or `dd` of a program found by `command -v`, `which` or `type -p`, or by a path under /bin,
                 /usr/bin, /sbin or /usr/sbin (or a variable the file set from one of those), and the same for Rust's
                 `fs::copy` and Swift's `copyItem`. A Mac ends a copy of one of its programs at its start ("Killed: 9"), so a
                 stand-in that is such a copy is dead before the script under test looks at it, and the case is red or green
                 for the wrong reason. A link to the program (`ln -s`) is no copy and is let through, so is a copy of a file
                 of the test's own, and so is a `cp` of a link to a system program with -P, -a, -d, -R or -r (it copies the
                 link); a plain `cp` of such a link copies the program it points to and is refused. The check does not
                 look whether the copy is run: a copy that is only read (a program that a test needs as bytes) is listed
                 in ci/sweep/state.list with that reason.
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
  - a copy that the check cannot read as a copy: a program copied by a command it does not know (`cat prog > copy`, `tar`,
    `python`, a `Command::new("cp")` of Rust, shutil of a Python test), a source that is built up from pieces or taken from
    a variable of another file or from an argument, a link made by one command and copied by another file, a hard link
    (`ln` without -s) and a program that a stand-in's own script writes out; and a program of the system that is in no
    path above (/usr/local/bin, /opt, a path of Homebrew, a name that PATH finds and no `command -v` names);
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
KINDS = ("fixed-place", "system-tool", "daemon", "kill-by-name", "binary-state", "swift-keychain", "git-config",
         "system-copy", OWED_KIND)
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


# -- a copy of a program of the system (no_test_runs_a_copy_of_a_system_program) -----------------------------------------------
# A source that is a program of the system: found by `command -v`, `which` or `type -p` in a substitution, or named by a
# path under /bin, /usr/bin, /sbin or /usr/sbin (not under another directory of such a name: /usr/local/bin, $SYS/usr/bin).
SYSTEM_FOUND = re.compile(r"(?:\$\(|`)\s*(?:command\s+-v|which|type\s+-p)\s")
SYSTEM_PATH = re.compile(r"(?<![\w$./{}-])/(?:usr/)?s?bin/[\w.+-]")
COPIERS = re.compile(SHELL_START + r"(cp|install|ditto|rsync)\s")
DD_START = re.compile(SHELL_START + r"dd\s")
LINKER = re.compile(SHELL_START + r"ln\s")
ASSIGNMENT = re.compile(r"^\s*(?:export\s+|local\s+|readonly\s+)?([A-Za-z_]\w*)=(.*)$")
KEEPS_LINKS = re.compile(r"^-(?:-no-dereference|-archive|[A-Za-z]*[PadRr][A-Za-z]*)$")


def shell_words(line, start):
    """The words of the command that starts at `start`, up to the first `;`, `&`, `|` or `)` outside quotes and `$( )`."""
    words, word, quote, depth, i = [], "", None, 0, start
    while i < len(line):
        c = line[i]
        if quote:
            word += c
            if c == "\\" and quote == '"' and i + 1 < len(line):
                i += 1
                word += line[i]
            elif c == quote:
                quote = None
        elif c in "\"'":
            quote, word = c, word + c
        elif c == "`":
            quote, word = c, word + c
        elif c == "$" and line[i + 1:i + 2] == "(":
            depth, word, i = depth + 1, word + "$(", i + 1
        elif depth and c == ")":
            depth, word = depth - 1, word + c
        elif depth:
            word += c
        elif c in ";&|)" or (c == "#" and not word):
            break
        elif c.isspace():
            if word:
                words.append(word)
            word = ""
        else:
            word += c
        i += 1
    if word:
        words.append(word)
    return words


def plain(word):
    return word.strip("\"'")


class SystemSources:
    """What a script's text has made a program of the system so far: the variables set from one, and the links made to one."""

    def __init__(self):
        self.variables, self.links = set(), set()

    def system(self, text):
        if SYSTEM_FOUND.search(text) or SYSTEM_PATH.search(text):
            return True
        return any(re.search(r"\$\{?" + re.escape(v) + r"\b", text) for v in self.variables)

    def note(self, line):
        """Learns from a line: `NAME=<system program>` and `ln -s <system program> <link>`."""
        assigned = ASSIGNMENT.match(line)
        if assigned and self.system(assigned.group(2)):
            self.variables.add(assigned.group(1))
        for m in LINKER.finditer(line):
            words = shell_words(line, m.end())
            options = [w for w in words if w.startswith("-")]
            operands = [w for w in words if not w.startswith("-")]
            if any(not o.startswith("--") and "s" in o for o in options) and len(operands) >= 2 and self.system(operands[0]):
                self.links.add(plain(operands[1]))

    def copied(self, line):
        """Whether the line copies a program of the system."""
        for m in COPIERS.finditer(line):
            words = shell_words(line, m.end())
            if m.group(1) == "install" and any(w.startswith("-") and not w.startswith("--") and "d" in w for w in words):
                continue
            keeps_links = any(KEEPS_LINKS.match(w) for w in words)
            operands = [w for w in words if not w.startswith("-")]
            for source in operands[:-1]:
                if self.system(source) or (not keeps_links and plain(source) in self.links):
                    return True
        for m in DD_START.finditer(line):
            if any(w.startswith("if=") and self.system(w) for w in shell_words(line, m.end())):
                return True
        return False


RUST_COPY = re.compile(r"\b(?:fs::copy|copy_file)\s*\(\s*&?\s*([^,]*)")
RUST_SYSTEM = re.compile(r"\"/(?:usr/)?s?bin/[\w.+-]+\"|\bwhich(?:::which)?\s*\(")
RUST_NAMED = re.compile(r"\blet\s+(?:mut\s+)?([A-Za-z_]\w*)\b[^=\n]*=(.*)")
SWIFT_COPY = re.compile(r"\bcopyItem\s*\([^\n]*\"/(?:usr/)?s?bin/[\w.+-]+\"")


def rust_copy_hits(rel, text, inside, names):
    """Lines of Rust test code that copy a program of the system: `fs::copy` of a path literal under /bin, /usr/bin, /sbin or
    /usr/sbin, of a `which` result, or of a name that the file bound to one of those."""
    named, hits = set(), []
    lines = text.split("\n")
    for number, original in enumerate(lines, 1):
        if number not in inside:
            continue
        line = waits.without_comment(original)
        bound = RUST_NAMED.search(line)
        if bound and RUST_SYSTEM.search(bound.group(2)):
            named.add(bound.group(1))
        for m in RUST_COPY.finditer(line):
            first = m.group(1)
            if RUST_SYSTEM.search(first) or any(re.search(r"\b" + re.escape(n) + r"\b", first) for n in named):
                hits.append(Hit(rel, number, names.get(number, "-"), "system-copy", " ".join(original.split())))
                break
    return hits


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
    hits += rust_copy_hits(rel, text, inside, names)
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
    sources = SystemSources()
    # The whole file first: a stand-in's script is written out above the line that makes the link it copies.
    for original in text.split("\n"):
        sources.note(waits.without_comment(original))
    for number, original in enumerate(text.split("\n"), 1):
        line = waits.without_comment(original)
        defined = re.match(r"\s*(?:function\s+)?([A-Za-z_]\w*)\s*\(\)", line)
        if defined:
            function = defined.group(1)
        if sources.copied(line):
            hits.append(Hit(rel, number, function, "system-copy", " ".join(original.split())))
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
        if SWIFT_COPY.search(waits.without_comment(original)):
            hits.append(Hit(rel, number, names.get(number, "-"), "system-copy", " ".join(original.split())))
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
