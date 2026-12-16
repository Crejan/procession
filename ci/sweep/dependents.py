#!/usr/bin/env python3
"""the_landing_check_tests_what_depends_on_a_changed_crate

  python3 ci/sweep/dependents.py CRATE...   the crates named and every crate of the workspace that depends on one of them,
                                            directly or through another crate; one line, the package names with a blank
                                            between them, sorted
  python3 ci/sweep/dependents.py --all      every crate of the workspace

A CRATE is the directory name under crates/ (what ci/sweep/sweep.sh calls a changed crate). The dependencies are those
`cargo metadata --no-deps --offline` lists, of every kind (normal, dev, build) and with every feature: a crate that
depends on another only behind a feature, or only for its tests, counts. A crate that is no longer in the workspace is
printed as it was named. Exit 0 with the line; 2 and a message on stderr if cargo's answer cannot be read.

It reads the manifests only; it builds and runs nothing.
"""
import json
import os
import subprocess
import sys


def workspace():
    try:
        out = subprocess.run(["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"],
                             check=True, capture_output=True, text=True).stdout
        return json.loads(out)["packages"]
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as e:
        detail = getattr(e, "stderr", None) or e
        print(f"dependents: cargo metadata failed: {detail}", file=sys.stderr)
        sys.exit(2)


def main(args):
    packages = workspace()
    names = {p["name"] for p in packages}
    if args == ["--all"]:
        print(" ".join(sorted(names)))
        return
    if any(a.startswith("-") for a in args):
        print("usage: python3 ci/sweep/dependents.py (CRATE... | --all)", file=sys.stderr)
        sys.exit(2)
    # The directory a crate lies in names it for the sweep; the package name is what cargo's -p takes.
    by_dir = {os.path.basename(os.path.dirname(p["manifest_path"])): p["name"] for p in packages}
    users = {}
    for p in packages:
        for d in p["dependencies"]:
            if d["name"] in names and d["name"] != p["name"]:
                users.setdefault(d["name"], set()).add(p["name"])
    found = {by_dir.get(a, a) for a in args}
    todo = list(found)
    while todo:
        for user in users.get(todo.pop(), ()):
            if user not in found:
                found.add(user)
                todo.append(user)
    print(" ".join(sorted(found)))


main(sys.argv[1:])
