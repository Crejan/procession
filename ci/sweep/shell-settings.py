#!/usr/bin/env python3
"""a_test_script_sets_nothing_before_a_function_call

In the sh of a Mac (bash 3.2 run as sh, POSIX mode) `NAME=value fn args`, where fn is a shell function, leaves NAME set
after the call; in dash and in bash 5 it does not. A switch written that way for one case of a test reaches every case
after it, and only a Mac shows it (the rc6 run of the flow tests: control-run-test, identity-run-test, run-test,
pty-check-test). Debian's ksh93 and zsh run as sh keep the setting too: the guest can show it. Write
`with NAME=value fn args` (a subshell: with() { ( export "$1"; shift; "$@" ); }), or hand the value to the function as
an argument.

  python3 ci/sweep/shell-settings.py             every script git tracks or would add under the current directory
                                                 (a tree without git: every script in it)
  python3 ci/sweep/shell-settings.py --root DIR  another tree (the script's own tests)

Exit 0: green. 1: one or more such lines, printed as `FAIL file:line: text`. 2: wrong arguments.

A script is a file named *.sh or a file whose first line is a shebang naming sh, bash or dash. The check reads the
scripts only; it runs nothing.

WHAT IT FINDS. A line (after a backslash continuation is joined) that begins a command (the start of the line, or after
; & | { ) then do else elif if while until or !) with one or more NAME=value words in front of a name that is a
function in that file, or in a file it sources. A file it sources is found by its name (`. "$HERE/common.sh"` reads the
tracked file common.sh; a name that two files share reads both). The function names are those written `name() {` or
`function name`.

WHAT IT LEAVES ALONE. A setting inside $( ), backticks or ( ): those are a subshell, which ends with the setting. (A second
call in the same subshell still sees it; that is not looked for.)

WHAT IT CANNOT SEE.
  - a function defined where the check does not look: in a file that is sourced by a path whose last part is a variable
    or a pattern, in a file the script creates and sources, or in a stand-in program that a test writes into a heredoc or
    a string (the lines of a heredoc are not read at all, which also keeps a script that a test writes from being read as
    the test's own);
  - a call whose name is built (`$fn`, `eval`), a function that shares its name with a program and is called by that name
    where no function of that name is in sight, and an assignment that is split from its call by a line of its own;
  - a line inside a string that looks like a call (it reports one: reword the string);
  - a setting before a special built-in (`eval`, `.`, `exec`, `set`, `export`, `trap`, ...): that persists in every
    POSIX shell, dash too, and is not a Mac's difference.
"""
import os
import re
import subprocess
import sys

SKIP = {"target", ".git", ".gc", "node_modules"}
FUNC = re.compile(r"^\s*(?:function\s+([A-Za-z_][A-Za-z_0-9.-]*)\s*(?:\(\s*\))?|([A-Za-z_][A-Za-z_0-9.-]*)\s*\(\s*\))\s*(?:\{|$|\()")
SOURCE = re.compile(r"""(?:^|[;&|(]\s*)(?:\.|source)\s+(?:"[^"]*"|'[^']*'|\S+)""")
HEREDOC = re.compile(r"(?<!<)<<(?!<)-?\s*(?:\\?([A-Za-z_][A-Za-z_0-9]*)|'([^']*)'|\"([^\"]*)\")")
WORD = r"""(?:"[^"]*"|'[^']*'|\$\([^()]*\)|`[^`]*`|[^\s"';|&()`])*"""
CALL = re.compile(
    r"(?:^\s*|[;&|{]\s*|\)\s+|\b(?:then|do|else|elif|if|while|until)\s+|!\s+)"
    r"((?:[A-Za-z_][A-Za-z_0-9]*=" + WORD + r"\s+)+)([A-Za-z_][A-Za-z_0-9.-]*)(?=\s|;|&|\||\)|$)"
)


def is_script(root, rel):
    if rel.endswith(".sh"):
        return True
    try:
        with open(os.path.join(root, rel), "rb") as f:
            first = f.readline(200).decode("utf-8", "replace")
    except OSError:
        return False
    return bool(re.match(r"#!\s*(?:/usr/bin/env\s+)?\S*/?(?:sh|bash|dash)\s*$", first.strip()))


def scripts(root):
    # The files git tracks or would add, so that a checkout of another branch under the root is not read; a tree without
    # git is walked.
    git = subprocess.run(["git", "-C", root, "ls-files", "-z", "--cached", "--others", "--exclude-standard"], capture_output=True)
    if git.returncode == 0 and git.stdout:
        for f in git.stdout.decode().split("\0"):
            if f and os.path.isfile(os.path.join(root, f)) and is_script(root, f):
                yield f
        return
    for d, dirs, files in os.walk(root):
        dirs[:] = sorted(x for x in dirs if x not in SKIP)
        for f in sorted(files):
            rel = os.path.relpath(os.path.join(d, f), root)
            if is_script(root, rel):
                yield rel


def logical_lines(text):
    """(number, text) of every line outside a heredoc, a backslash continuation joined to the line it continues."""
    out = []
    ends = None
    held = None
    for n, line in enumerate(text.split("\n"), 1):
        if ends is not None:
            if line.strip() == ends:
                ends = None
            continue
        start, whole = held if held else (n, "")
        whole = whole + (" " if held else "") + line
        if line.endswith("\\"):
            held = (start, whole[:-1])
            continue
        held = None
        out.append((start, whole))
        # The heredoc this line opens: its body is the lines that follow. A line with (( is arithmetic, where << shifts.
        if not whole.lstrip().startswith("#") and "((" not in whole:
            m = HEREDOC.search(whole)
            if m:
                ends = m.group(1) or m.group(2) or m.group(3)
    return out


def main():
    root = "."
    if len(sys.argv) == 3 and sys.argv[1] == "--root":
        root = sys.argv[2]
    elif len(sys.argv) != 1:
        print(__doc__)
        return 2
    files = sorted(scripts(root))
    parsed = {}
    for rel in files:
        lines = logical_lines(open(os.path.join(root, rel), errors="replace").read())
        funcs, sources = set(), set()
        for _, line in lines:
            if line.lstrip().startswith("#"):
                continue
            m = FUNC.match(line)
            if m:
                funcs.add(m.group(1) or m.group(2))
            for s in SOURCE.finditer(line):
                word = s.group(0).split(None, 1)[1].strip("\"'")
                sources.add(os.path.basename(word))
        parsed[rel] = (lines, funcs, sources)
    by_name = {}
    for rel in files:
        by_name.setdefault(os.path.basename(rel), []).append(rel)

    def known(rel, seen):
        # The functions of a file and of the files it sources, however deep.
        if rel in seen:
            return set()
        seen.add(rel)
        _, funcs, sources = parsed[rel]
        names = set(funcs)
        for s in sources:
            for other in by_name.get(s, []):
                names |= known(other, seen)
        return names

    bad = 0
    for rel in files:
        names = known(rel, set())
        if not names:
            continue
        for n, line in parsed[rel][0]:
            if line.lstrip().startswith("#"):
                continue
            for m in CALL.finditer(line):
                if m.group(2) in names:
                    print(f"FAIL {rel}:{n}: {' '.join(line.split())[:110]}")
                    bad = 1
    if not bad:
        print(f"green: {len(files)} scripts")
    return bad


sys.exit(main())
