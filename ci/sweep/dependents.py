#!/usr/bin/env python3
"""the_landing_check_tests_what_depends_on_a_changed_crate

  python3 ci/sweep/dependents.py CRATE...   the crates named and every crate of the workspace that depends on one of them,
                                            directly or through another crate; one line, the package names with a blank
                                            between them, sorted
  python3 ci/sweep/dependents.py --all      every crate of the workspace
  python3 ci/sweep/dependents.py --lock-since COMMIT
                                            the crates of the workspace that Cargo.lock now resolves differently than at
                                            COMMIT: a crate whose own entry changed, and every crate that reaches, through
                                            any dependencies the lock lists (dev and build too), a package that is new or
                                            whose entry changed. One line, package names, sorted, empty where none. Exit 3
                                            where the lock of COMMIT or the lock now cannot be read: the caller then
                                            tests every crate.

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
import tomllib


def workspace():
    try:
        out = subprocess.run(["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"],
                             check=True, capture_output=True, text=True).stdout
        return json.loads(out)["packages"]
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as e:
        detail = getattr(e, "stderr", None) or e
        print(f"dependents: cargo metadata failed: {detail}", file=sys.stderr)
        sys.exit(2)


def lock_packages(text):
    """name, version, source, its dependencies as the lock writes them: the lock's entries by (name, version, source)"""
    entries = {}
    for p in tomllib.loads(text)["package"]:
        entries[(p["name"], p["version"], p.get("source"))] = tuple(sorted(p.get("dependencies", [])))
    return entries


def lock_resolve(entries, text):
    """the entry a dependency string of the lock names: `name`, `name version` or `name version (source)`"""
    parts = text.split(" ", 2)
    found = [k for k in entries if k[0] == parts[0] and (len(parts) < 2 or k[1] == parts[1])
             and (len(parts) < 3 or parts[2] == "(" + str(k[2]) + ")")]
    return found


def lock_since(commit):
    """the packages of the workspace that the lock now resolves differently than at `commit`"""
    try:
        old = lock_packages(subprocess.run(["git", "show", commit + ":Cargo.lock"], check=True, capture_output=True,
                                           text=True).stdout)
        with open("Cargo.lock") as f:
            new = lock_packages(f.read())
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError):
        sys.exit(3)
    # An entry that is new or whose dependencies changed; a package that went away shows in the entries that named it.
    changed = {k for k, deps in new.items() if old.get(k) != deps}
    users = {}
    for k, deps in new.items():
        for d in deps:
            for target in lock_resolve(new, d):
                users.setdefault(target, set()).add(k)
    todo, reached = list(changed), set(changed)
    while todo:
        for user in users.get(todo.pop(), ()):
            if user not in reached:
                reached.add(user)
                todo.append(user)
    # A package of the workspace has no source.
    print(" ".join(sorted({k[0] for k in reached if k[2] is None})))


def main(args):
    if len(args) == 2 and args[0] == "--lock-since":
        lock_since(args[1])
        return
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
