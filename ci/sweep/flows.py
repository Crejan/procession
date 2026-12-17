#!/usr/bin/env python3
"""The flow tests the landing check runs for the files that changed in hand-test directories.

usage: python3 ci/sweep/flows.py FILE...      (repository-relative paths; the sweep runs it from the repository root)

Prints one flow test per line (`<hand-test dir>/tests/<name>-test.sh`). A hand-test directory is ci/hand-test or
crates/*/mac/hand-test. For each directory with a changed file, a test is chosen when it can reach the file: the test
names the file, or names a script that names it, and so on (a script that sources `setup-parts.sh` is reached from it,
the flow test that runs that script from the script). A name counts as a whole file name, so `run.sh` is not found in
`setup-run.sh`. Where no test of the directory is reached, every test of the directory is chosen: a file that nothing
names is read some way this script does not see, and the old rule (every test of the directory) is the safe one.

What it cannot see: a file read by a name built at run time, and a program found through the PATH or by a glob. The full
set, which the operator runs before a rollout, runs every flow test regardless.
"""
import glob
import os
import re
import sys


def hand_dir(path):
    parts = path.split("/")
    if "hand-test" not in parts:
        return None
    return "/".join(parts[: parts.index("hand-test") + 1])


def names_in(text, name):
    return re.search(r"(?<![A-Za-z0-9_.-])" + re.escape(name) + r"(?![A-Za-z0-9_-])", text) is not None


def reached_tests(d, changed):
    tests = sorted(glob.glob(d + "/tests/*-test.sh"))
    files = [p for p in glob.glob(d + "/**", recursive=True) if os.path.isfile(p)]
    text = {}
    for p in files:
        try:
            with open(p, encoding="utf-8", errors="replace") as f:
                text[p] = f.read()
        except OSError:
            text[p] = ""
    reached = {p for p in changed if p in text}
    if not reached:
        return tests
    grown = True
    while grown:
        grown = False
        names = {os.path.basename(p) for p in reached}
        for p in files:
            if p not in reached and any(names_in(text[p], n) for n in names):
                reached.add(p)
                grown = True
    chosen = [t for t in tests if t in reached]
    return chosen or tests


def main(argv):
    by_dir = {}
    for f in argv:
        d = hand_dir(f)
        if d and not f.endswith(".md"):
            by_dir.setdefault(d, set()).add(f)
    out = []
    for d in sorted(by_dir):
        for t in reached_tests(d, by_dir[d]):
            if t not in out:
                out.append(t)
    for t in out:
        print(t)


main(sys.argv[1:])
