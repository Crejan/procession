#!/usr/bin/env python3
"""the_test_binaries_of_a_cargo_test_run_side_by_side_give_the_result_of_cargo_test

  python3 ci/sweep/par-test.py JOBS CARGO-TEST-ARGS... [-- HARNESS-ARGS...]

`cargo test CARGO-TEST-ARGS -- HARNESS-ARGS` with its test binaries run JOBS at a time instead of one after the other. The
build is cargo's own, once, with exactly these arguments (`--no-run`), so the features of the packages are unified as
cargo test does it. Then each unit-test and integration-test binary cargo built is started as cargo starts it: in its
package's directory, with CARGO_MANIFEST_DIR, CARGO_PKG_NAME, CARGO_PKG_VERSION, CARGO and CARGO_BIN_EXE_<name> of the
package's programs set. The doc tests follow, one `cargo test --doc` call with the same arguments, since rustdoc is
cargo's to start. The output has cargo's shape: a `Running <path>` line, then what the binary printed, in the order of the
binaries; a binary that fails does not stop the others (--no-fail-fast, which the sweep always gives). Exit 0 if every
binary and the doc tests passed, 101 if a test failed, the build's own code if the build failed.

It starts nothing of its own that a test could see but the environment variables above. A test that is not safe beside
another test binary (a fixed port, a fixed file, a kill by name) is red here, and is repaired as that: no test binary of
the workspace may rely on running alone.
"""
import concurrent.futures
import json
import os
import shutil
import subprocess
import sys
import time


def split(argv):
    if "--" in argv:
        i = argv.index("--")
        return argv[:i], argv[i + 1:]
    return argv, []


def main(argv):
    if len(argv) < 2 or not argv[0].isdigit() or int(argv[0]) < 1:
        print("usage: python3 ci/sweep/par-test.py JOBS CARGO-TEST-ARGS... [-- HARNESS-ARGS...]", file=sys.stderr)
        return 2
    jobs = int(argv[0])
    cargo_args, harness = split(argv[1:])
    build = subprocess.run(["cargo", "test", *cargo_args, "--no-run", "--message-format=json-render-diagnostics"],
                           stdout=subprocess.PIPE, text=True)
    if build.returncode != 0:
        sys.stdout.write("error: the build of the test binaries failed\n")
        return build.returncode or 1
    tests, programs = [], {}
    for line in build.stdout.splitlines():
        try:
            m = json.loads(line)
        except ValueError:
            continue
        if m.get("reason") != "compiler-artifact" or not m.get("executable"):
            continue
        package = m["package_id"]
        if m["profile"].get("test"):
            tests.append(m)
        elif "bin" in m["target"]["kind"]:
            programs.setdefault(package, {})[m["target"]["name"]] = m["executable"]
    cargo = shutil.which("cargo") or "cargo"

    def run(m):
        package = m["package_id"]
        manifest = os.path.dirname(m["manifest_path"])
        name, _, version = package.rsplit("#", 1)[-1].partition("@")
        if not version:  # `path+file:///dir/crates/p-act#0.1.0`: the name is the directory
            version, name = name, os.path.basename(package.rsplit("#", 1)[0])
        env = dict(os.environ, CARGO=cargo, CARGO_MANIFEST_DIR=manifest, CARGO_PKG_NAME=name, CARGO_PKG_VERSION=version)
        for prog, path in programs.get(package, {}).items():
            env["CARGO_BIN_EXE_" + prog] = path
        t0 = time.monotonic()
        done = subprocess.run([m["executable"], *harness], cwd=manifest, env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        took[m["executable"]] = time.monotonic() - t0
        return done.returncode, done.stdout

    # The slowest binaries first, so that none is left to run alone at the end: by the time it took when it last ran
    # (`sweep-times.json` beside the build, not in the repository), else the largest first (the most tests). A binary
    # is known by its file name without the hash cargo adds.
    took = {}
    times_path = ""
    if tests:
        times_path = os.path.join(os.path.dirname(os.path.dirname(tests[0]["executable"])), "sweep-times.json")
    try:
        with open(times_path) as f:
            known = json.load(f)
    except (OSError, ValueError):
        known = {}

    def key(m):
        crate = os.path.basename(os.path.dirname(m["manifest_path"]))
        return crate + "/" + os.path.basename(m["executable"]).rpartition("-")[0]

    order = sorted(range(len(tests)),
                   key=lambda i: (-known.get(key(tests[i]), 0), -os.path.getsize(tests[i]["executable"])))
    results = {}
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        futures = {i: pool.submit(run, tests[i]) for i in order}
        for i in order:
            results[i] = futures[i].result()
    failed = False
    if tests:
        # What the next run starts first; a binary that was not run keeps its old time.
        known.update({key(m): round(took[m["executable"]], 1) for m in tests if m["executable"] in took})
        try:
            with open(times_path, "w") as f:
                json.dump(known, f)
        except OSError:
            pass
        slowest = sorted(tests, key=lambda m: -took.get(m["executable"], 0))[:5]
        print("par-test: slowest binaries: " + ", ".join(
            f"{os.path.basename(m['executable']).rpartition('-')[0]} {took.get(m['executable'], 0):.0f} s" for m in slowest))
    for i, m in sorted(enumerate(tests), key=lambda p: p[1]["executable"]):
        rc, out = results[i]
        exe = os.path.relpath(m["executable"])
        print(f"     Running {exe}")
        sys.stdout.write(out)
        if rc != 0:
            failed = True
            print(f"error: test failed, to rerun pass `{exe}` (exit {rc})")
    sys.stdout.flush()
    docs = subprocess.run(["cargo", "test", *cargo_args, "--doc", "--", *harness], stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    sys.stdout.write(docs.stdout)
    # Cargo refuses --doc where none of the packages has a library: nothing to run then, as `cargo test` has it.
    if docs.returncode != 0 and "no library targets found" not in docs.stdout:
        failed = True
    return 101 if failed else 0


sys.exit(main(sys.argv[1:]))
