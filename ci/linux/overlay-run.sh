#!/bin/sh
# The test part of the release, as the release's container runs it, in the guest without a container tool: a commit cloned
# from a git bundle into /work/procession of a root file system that is an overlayfs, as a fresh account (uid 1000, a new
# home, no capability, umask 002 as su - gives it), in a user, mount, pid, net, uts and ipc namespace, on the number of CPUs
# it is given; then the commands of ci/package/build-in-container.sh's builder part that test: the workspace tests, then the
# engine's tests. Not package.sh, not the wheel, no network: cargo runs offline from the registry of the account that starts
# this script. The namespace maps one account, so the system's files, root's in the container, would read as nobody's:
# overlay-idshim.c, loaded by /etc/ld.so.preload, makes them read as root's. See README.md, "The test part of the release, in
# the guest", for what this run shows and what only GitHub's runner shows.
#
#   sh ci/linux/overlay-run.sh [--cpus N] [--times N] [COMMIT]
#   sh ci/linux/overlay-run.sh --candidate [COMMIT]  the condition of a release candidate: one run of the tests on 2 busy CPUs
#   sh ci/linux/overlay-run.sh --repeat N [--jobs J] [--load K] [--cpus N] [COMMIT]
#   sh ci/linux/overlay-run.sh --summarize LOG       the verdict of a log this script wrote, in its words
#   sh ci/linux/overlay-run.sh --help
#
# COMMIT is any commit of the checkout this script lies in (default HEAD). The runs go on the commit's files, not the
# working tree's. Everything a run makes lies under STATE (default ~/.cache/procession-overlay-run): the directory run.XXXXXX
# of the run, which is removed when the run ends and when the script is ended by HUP, INT or TERM (after SIGKILL it stays:
# `rm -rf` it), and logs/, where the log stays. Nothing else is written or deleted. STATE must not be a RAM disk: a debug
# build of the workspace is some 20 GB, and GitHub's container has a disk too.
#
# Exit code: 0 every run green; 1 a run red; 2 it could not start (a STOP line says why). The last line of the log and of the
# output is `RESULT green: ...` or `RESULT red: ...`, with every test that failed and in how many runs. Above it, one line
# `FAILED binary test: in K of N: where it panicked and what it said` per failed test.
#
# --repeat N builds once, in a root of its own, and then runs the two test commands N times without building again, in J roots
# at once (--jobs) that all see that build below them, each pinned to CPUs of its own. A red repeat does not end the series.
# --load K puts K busy loops on every CPU of the series and one writer on the disk of STATE beside them: a runner whose
# neighbours take its time. The script starts and ends this load itself.
set -u
# pivot_root and ip lie in /usr/sbin, which not every PATH has.
PATH=$PATH:/usr/sbin:/sbin

# -- what this script runs in the container's place, the same text as ci/package/build-in-container.sh ---------------------
# ci/linux/tests/run-tests.sh holds the two cargo test commands below against that script's: they are the same text.
run_workspace_tests() {
  echo "== cargo test --workspace --locked --offline --no-fail-fast -- --show-output"
  P_ERMIT_REQUIRE_PYTHON=1 cargo test --workspace --locked --offline --no-fail-fast -- --show-output
}
run_engine_tests() {
  echo "== cargo test -p p-reserve-core -p p-reserve --locked --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output"
  PRESERVE_TESTS_STRICT=1 PRESERVE_REQUIRE_SSHD=1 cargo test -p p-reserve-core -p p-reserve --locked --offline \
    --features p-reserve-core/testing,p-reserve/engine-tests --no-fail-fast -- --show-output
}

# What the two commands above build before they run a test, built once for all the repeats of --repeat.
build_tests() {
  cargo test --workspace --locked --offline --no-run &&
    cargo test -p p-reserve-core -p p-reserve --locked --offline --features p-reserve-core/testing,p-reserve/engine-tests --no-run
}

stop() { echo "STOP: $*"; exit 2; }
# safe_path WHAT PATH: an absolute path of letters, digits and / . _ - only: it stands in mount options and unquoted in commands.
safe_path() {
  case "$2" in /*) ;; *) stop "$1 must be an absolute path: $2" ;; esac
  case "$2" in *[!A-Za-z0-9/._-]*) stop "$1 may hold letters, digits and / . _ - only: $2" ;; esac
}
valid_count() { case "$1" in ''|*[!0-9]*|0*) return 1 ;; esac; return 0; }

# -- the verdict of a log -----------------------------------------------------------------------------------------------------
# summarize LOG: reads the markers of this script (`==== run I of N`, `STEP name rc=R seconds=S`) and cargo's own lines
# (`Running ...`, `test NAME ... FAILED`, `test result:`). Prints `RUN i: ...` per run and the last line `RESULT ...`.
# The exit code is 0 for green, 1 for red, 2 where the log holds no run.
summarize() {
  awk '
    function flush_bin() {
      if (bin != "" && pending) { crashed[run, ++ncrash[run]] = bin; pending = 0 }
    }
    function binname(s) {
      sub(/^.*deps\//, "", s); sub(/\).*$/, "", s); sub(/-[0-9a-f]+$/, "", s)
      return s
    }
    /^==== run [0-9]+ of [0-9]+/ { flush_bin(); bin = ""; block = ""; run = $3 + 0; total = $5 + 0; seen[run] = 1; next }
    /^==== series / { flush_bin(); bin = ""; block = ""; run = 0; next }
    run == 0 { next }
    # The captured output of a test: the first panic in the block of a failed one, and the line that says what it was.
    /^---- .* stdout ----$/ {
      n = $0; sub(/^---- /, "", n); sub(/ stdout ----$/, "", n)
      block = bin " " n; want = 0
      if (!((run, block) in failed_in_run) || (block in why)) block = ""
      next
    }
    block != "" && want { why[block] = substr(at ": " $0, 1, 400); block = ""; want = 0; next }
    block != "" && / panicked at / { at = $0; sub(/^.* panicked at /, "", at); sub(/:$/, "", at); want = 1; next }
    block != "" && /^Error: / { why[block] = substr($0, 1, 400); block = ""; next }
    / has been running for over / { slow[run] = slow[run] " " $2 }
    /^ *Running / { flush_bin(); bin = binname($0); pending = 1; next }
    /^ *Doc-tests / { flush_bin(); bin = "doc-tests " $2; pending = 1; next }
    /^test result:/ { pending = 0; next }
    /^test .* \.\.\. FAILED$/ {
      n = $0; sub(/^test /, "", n); sub(/ \.\.\. FAILED$/, "", n)
      k = bin " " n
      if (!((run, k) in failed_in_run)) { failed_in_run[run, k] = 1; nfail[run]++; fname[run, nfail[run]] = k; count[k]++ }
      next
    }
    /^test .* \.\.\. ok$/ { passed[run]++; next }
    /SKIPPED/ { skipped[run]++ }
    /^STEP / {
      flush_bin()
      name = $2; rc = $3; sub(/^rc=/, "", rc); sec = $4; sub(/^seconds=/, "", sec)
      steprc[run, name] = rc; stepsec[run, name] = sec; nsteps[run]++
      if (rc != 0) badstep[run] = badstep[run] " " name
      next
    }
    /^STOP: / { stopped[run] = $0 }
    /^RUN-TIMEOUT/ { timedout[run] = $0 }
    END {
      flush_bin()
      if (total == 0) { print "RESULT red: no run in this log"; exit 2 }
      green = 0
      for (r = 1; r <= total; r++) {
        if (!(r in seen)) { print "RUN " r ": red: this run is not in the log"; continue }
        line = ""
        if (nfail[r] > 0) for (i = 1; i <= nfail[r]; i++) line = line (line == "" ? "" : "; ") fname[r, i]
        if (ncrash[r] > 0) for (i = 1; i <= ncrash[r]; i++) line = line (line == "" ? "" : "; ") crashed[r, i] " (the test binary ended without a result)"
        w = steprc[r, "workspace-tests"]; e = steprc[r, "engine-tests"]
        if ((w == 124 || w == 137 || e == 124 || e == 137)) line = line (line == "" ? "" : "; ") "a test step was ended at its time limit; still running:" slow[r]
        if (line == "" && stopped[r] != "") line = stopped[r]
        if (line == "" && (timedout[r] != "")) line = timedout[r]
        if (line == "" && (w == "" || e == "")) line = "the run did not reach the end of its two test steps"
        if (line == "" && (w != 0 || e != 0)) line = "a step failed with no failed test line (a build error?):" badstep[r]
        if (line == "" && skipped[r] == "") skipped[r] = 0
        if (line == "") {
          green++
          printf "RUN %d: green: %d tests passed, %d SKIPPED lines, workspace tests %s s, engine tests %s s\n", r, passed[r], skipped[r], stepsec[r, "workspace-tests"], stepsec[r, "engine-tests"]
        } else {
          printf "RUN %d: red: %s\n", r, line
        }
        if (line != "") reds++
      }
      if (reds == 0) { printf "RESULT green: %d of %d runs green\n", green, total; exit 0 }
      for (k in count) printf "FAILED %s: in %d of %d: %s\n", k, count[k], total, (k in why ? why[k] : "no panic line in the log")
      msg = ""
      for (k in count) msg = msg (msg == "" ? "" : "; ") k " in " count[k] " of " total
      for (r = 1; r <= total; r++) if (ncrash[r] > 0) for (i = 1; i <= ncrash[r]; i++) msg = msg (msg == "" ? "" : "; ") crashed[r, i] " (binary without a result, run " r ")"
      if (msg == "") msg = "no failed test line: see the RUN lines"
      printf "RESULT red: %d of %d runs red; failed: %s\n", reds, total, msg
      exit 1
    }' "$1"
}

# -- inside the namespaces, still on the guest's root, with the capabilities of the new user namespace ----------------------
# Builds the root file system of the "container": an overlayfs (the lower layer: empty directories and the links of a
# merged-/usr system; the upper layer on disk, as docker's is), the guest's /usr, /etc, the Rust toolchain and the registry of
# the account as overlays of their own, /proc, /dev and /sys, the bundle and this script; then pivot_root, drop every
# capability and run the builder part on the CPUs it was given.
ns_part() {
  [ "$#" = 13 ] || stop "usage: --ns RUN REALHOME CPULIST HOSTNAME RESTIC SELF MODE BASE FIRST COUNT TOTAL STEPLIMIT (run by the script itself)"
  RUN=$2 REALHOME=$3 CPULIST=$4 HOSTNAME_NEW=$5 RESTIC=$6 SELF=$7 MODE=$8 BASE=$9
  shift 9
  FIRST=$1 COUNT=$2 TOTAL=$3 STEPLIMIT=$4
  mnt() { mount "$@" || stop "mount $* failed"; }
  mk() { mkdir -p "$@" || stop "cannot make $*"; }
  # overlay NAME LOWER TARGET: the layers of NAME are upper and work under $RUN/o/NAME.
  overlay() {
    mk "$RUN/o/$1/upper" "$RUN/o/$1/work"
    mnt -t overlay overlay -o "lowerdir=$2,upperdir=$RUN/o/$1/upper,workdir=$RUN/o/$1/work,userxattr" "$3"
  }
  # The modes of the image's directories are root's (0755, /tmp 1777); the account's umask is not.
  umask 022
  ip link set lo up || stop "cannot bring the loopback interface up"
  hostname "$HOSTNAME_NEW" || stop "cannot set the host name"
  mnt --make-rprivate /

  # The layer below the root: what a root file system holds before anything runs. Owned by the account, as builder owns
  # /work and /home/builder in the image; the files of the guest's /usr and /etc below read as owned by nobody.
  S=$RUN/skel
  mk "$S/usr" "$S/etc" "$S/proc" "$S/sys" "$S/dev" "$S/opt/rust/rustup" "$S/opt/rust/cargo/bin" "$S/work/cargo-home" "$S/work/procession" \
     "$S/home/builder" "$S/var/tmp" "$S/var/log" "$S/run" "$S/ci" "$S/mnt" "$S/root" "$S/tmp"
  chmod 1777 "$S/tmp" "$S/var/tmp" || stop "cannot chmod the temporary directories"
  # /work/cargo-home and /work/procession are made by `install -d -o builder -m 0755` in the image's script; the home by useradd
  # with HOME_MODE 0700 (Debian's login.defs).
  chmod 0755 "$S" "$S/work" "$S/home" "$S/work/cargo-home" "$S/work/procession" || stop "cannot chmod /work"
  chmod 0700 "$S/home/builder" || stop "cannot chmod /home/builder"
  : > "$S/ci/procession.bundle"
  : > "$S/ci/overlay-run.sh"
  : > "$S/ci/exec.sh"
  : > "$S/ci/idshim.so"
  for l in bin lib lib64 sbin; do ln -s "usr/$l" "$S/$l" || stop "cannot link /$l"; done
  ln -s ../run "$S/var/run" || stop "cannot link /var/run"

  R=$RUN/root
  mk "$R"
  # A series sees what the build wrote below it (the checkout with its target, with the times cargo compares): nothing is
  # built again, and nothing a series writes reaches the build or another series.
  BELOW= CARGOBELOW=
  if [ "$BASE" != - ]; then BELOW=$BASE/o/root/upper: CARGOBELOW=$BASE/o/cargo/upper:; fi
  overlay root "$BELOW$S" "$R"
  # /usr, read-only, with the one program the image has and the guest has not: restic, for the engine's tests. The guest's /usr
  # is the top layer, so that the directory itself is the system's (root's), not the account's.
  mk "$RUN/o/usr/layer/local/bin"
  cp "$RESTIC" "$RUN/o/usr/layer/local/bin/restic" || stop "cannot copy $RESTIC"
  chmod 0755 "$RUN/o/usr/layer/local/bin/restic" || stop "cannot chmod restic"
  mnt -t overlay overlay -o "lowerdir=/usr:$RUN/o/usr/layer,userxattr" "$R/usr"
  # The image has nothing of its own in /usr/local but what is put there for it. The guest has: gc, bd and dolt, with which a
  # test that GitHub's run skips would run here for minutes.
  mnt --bind "$RUN/o/usr/layer/local" "$R/usr/local"
  mnt -o remount,bind,ro "$R/usr/local"
  # /etc: the guest's below, with the account builder (1000), a name for the host, UTC as the time zone (the image has no
  # /etc/localtime: the guest's is Europe/Berlin), and /etc/ld.so.preload with the library of ci/linux/overlay-idshim.c, which
  # every program of the run then loads, also one that a test starts with an empty environment. Neither the account that started
  # the run nor another account of uid or gid 1000 is in the files of accounts. The top directory has no write bit.
  E=$RUN/o/etc/upper
  mk "$E" "$RUN/o/etc/work"
  REALUID=$(awk '{ print $2; exit }' /proc/self/uid_map)
  awk -F: -v real="$REALUID" '$3 != 1000 && $3 != real && $1 != "builder"' /etc/passwd > "$E/passwd" || stop "cannot read /etc/passwd"
  echo 'builder:x:1000:1000::/home/builder:/bin/bash' >> "$E/passwd"
  awk -F: '$3 != 1000 && $1 != "builder"' /etc/group > "$E/group" || stop "cannot read /etc/group"
  echo 'builder:x:1000:' >> "$E/group"
  printf '%s\n' "$HOSTNAME_NEW" > "$E/hostname"
  printf '127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n127.0.0.1\t%s\n' "$HOSTNAME_NEW" > "$E/hosts"
  echo /ci/idshim.so > "$E/ld.so.preload"
  ln -s /usr/share/zoneinfo/Etc/UTC "$E/localtime" || stop "cannot link /etc/localtime"
  echo Etc/UTC > "$E/timezone"
  chmod 0555 "$E"
  mnt -t overlay overlay -o "lowerdir=/etc,upperdir=$E,workdir=$RUN/o/etc/work,userxattr" "$R/etc"
  # The toolchain as the image has it under /opt/rust, and CARGO_HOME as a fresh directory of the work volume whose registry
  # has what `cargo fetch` would have fetched: the account's own, read from below, never written.
  overlay rustup "$REALHOME/.rustup" "$R/opt/rust/rustup"
  mnt --bind "$REALHOME/.cargo/bin" "$R/opt/rust/cargo/bin"
  overlay cargo "$CARGOBELOW$REALHOME/.cargo" "$R/work/cargo-home"
  mnt -t proc proc "$R/proc"
  mnt --rbind /sys "$R/sys"
  mnt -t tmpfs -o mode=0755,size=1m tmpfs "$R/dev"
  for d in null zero full random urandom tty; do
    : > "$R/dev/$d" || stop "cannot make /dev/$d"
    mnt --bind "/dev/$d" "$R/dev/$d"
  done
  mk "$R/dev/pts" "$R/dev/shm"
  mnt -t devpts -o newinstance,ptmxmode=0666,mode=0620 devpts "$R/dev/pts"
  mnt -t tmpfs -o mode=1777,size=64m tmpfs "$R/dev/shm"
  ln -s pts/ptmx "$R/dev/ptmx" && ln -s /proc/self/fd "$R/dev/fd" && ln -s /proc/self/fd/0 "$R/dev/stdin" &&
    ln -s /proc/self/fd/1 "$R/dev/stdout" && ln -s /proc/self/fd/2 "$R/dev/stderr" || stop "cannot link in /dev"
  # What the workflow mounts read-only at /ci.
  mnt --bind "$RUN/procession.bundle" "$R/ci/procession.bundle"
  mnt --bind "$SELF" "$R/ci/overlay-run.sh"
  mnt --bind "$RUN/exec.sh" "$R/ci/exec.sh"
  mnt --bind "$RUN/idshim.so" "$R/ci/idshim.so"
  mnt -o remount,bind,ro "$R/ci/procession.bundle"
  mnt -o remount,bind,ro "$R/ci/overlay-run.sh"
  mnt -o remount,bind,ro "$R/ci/idshim.so"

  cd "$R" || stop "cannot enter $R"
  pivot_root . mnt || stop "pivot_root failed"
  umount -l /mnt || stop "cannot detach the old root"
  cd / || stop "cannot enter /"
  # No capability survives the exec: the account is an unprivileged one, as su - builder makes it. This shell stays process 1 of
  # the namespace and waits, as the container's `sh build-in-container.sh` does while its su runs the builder part.
  setpriv --bounding-set=-all --inh-caps=-all --ambient-caps=-all \
    taskset -c "$CPULIST" \
    env -i HOME=/home/builder USER=builder LOGNAME=builder SHELL=/bin/bash \
      PATH=/opt/rust/cargo/bin:/usr/local/bin:/usr/bin:/bin:/usr/local/games:/usr/games \
      RUSTUP_HOME=/opt/rust/rustup CARGO_HOME=/work/cargo-home \
    sh /ci/overlay-run.sh --builder "$MODE" "$FIRST" "$COUNT" "$TOTAL" "$STEPLIMIT"
  exit $?
}

# -- the repeats of a series --------------------------------------------------------------------------------------------------
# Each repeat starts as the container's one run does: nothing in /tmp or the home of an earlier repeat, no process of one. All
# of it lies in this root's own layers; the checks before the delete say that this is the root made above and nothing else.
fresh_dirs() {
  [ -f /ci/overlay-run.sh ] && [ "$(id -un)" = builder ] && [ "$(stat -f -c %T /tmp)" = overlayfs ] ||
    stop "not in the root of a run: nothing is deleted"
  left=0
  for p in /proc/[0-9]*; do
    p=${p#/proc/}
    [ "$p" != 1 ] && [ "$p" != "$$" ] && [ -r "/proc/$p/cmdline" ] || continue
    cmd=$(tr '\0' ' ' < "/proc/$p/cmdline" 2> /dev/null)
    [ -n "$cmd" ] || continue
    case "$cmd" in "tr "*) continue ;; esac
    if kill -KILL "$p" 2> /dev/null; then left=$((left + 1)); echo "left running by the repeat before, ended: $cmd"; fi
  done
  chmod -R u+rwX /tmp /home/builder 2> /dev/null
  find /tmp /home/builder -mindepth 1 -delete 2> /dev/null
}
series_part() {  # series_part FIRST COUNT TOTAL STEPLIMIT
  i=$1
  last=$(($1 + $2 - 1))
  while [ "$i" -le "$last" ]; do
    fresh_dirs
    echo "==== run $i of $3"
    for step in workspace-tests engine-tests; do
      t0=$(date +%s)
      timeout -k 30 "$4" sh /ci/overlay-run.sh --step "$step"
      rc=$?
      echo "STEP $step rc=$rc seconds=$(($(date +%s) - t0))"
    done
    i=$((i + 1))
  done
}

# -- as builder, in the root made above ---------------------------------------------------------------------------------------
# What build-in-container.sh's builder part does before and between its tests, and what this run says about itself so that a
# log shows what it ran on. No cargo fetch (it needs the network), no wheel, no package.sh.
builder_part() {
  exec 2>&1
  MODE=${2:-}
  [ "$(id -u)" != 0 ] || stop "the builder part runs as builder, not as root"
  # su - builder runs pam_umask: Debian gives an account whose own group has its name a group-writable umask.
  umask 002
  command -v cargo > /dev/null 2>&1 || stop "cargo is not on the PATH of builder"
  BUNDLE=/ci/procession.bundle
  CHECKOUT=/work/procession
  cd "$CHECKOUT" || stop "cannot enter $CHECKOUT"
  echo "== what this run is"
  echo "kernel: $(uname -sr) $(uname -m); account: $(id); umask $(umask)"
  echo "cpus: $(grep '^Cpus_allowed_list:' /proc/self/status | cut -f2) (nproc $(nproc))"
  echo "capabilities: $(grep '^CapEff:' /proc/self/status | cut -f2) effective, $(grep '^CapBnd:' /proc/self/status | cut -f2) bounding"
  for d in / /tmp /work/procession /home/builder /work/cargo-home; do
    echo "file system of $d: $(stat -f -c %T "$d")"
  done
  echo "environment: $(env | sed 's/=.*//' | sort | tr '\n' ' ')"
  echo "/usr/local/bin: $(ls /usr/local/bin | tr '\n' ' ')"
  if [ "$MODE" = series ]; then
    COMMIT=$(git rev-parse --verify HEAD) || stop "the build left no checkout"
    echo "commit: $COMMIT, as built"
    series_part "$3" "$4" "$5" "$6"
    exit 0
  fi
  echo "== the commit, from $BUNDLE"
  git -c init.defaultBranch=build init -q . || stop "git init failed"
  git bundle verify -q "$BUNDLE" || stop "$BUNDLE is not a git bundle this checkout can take"
  git fetch -q "$BUNDLE" HEAD || stop "git fetch from $BUNDLE failed"
  git -c advice.detachedHead=false checkout -q --detach FETCH_HEAD || stop "git checkout of the bundle's HEAD failed"
  COMMIT=$(git rev-parse --verify HEAD) || stop "cannot read the commit of the clone"
  CHANGED=$(git status --porcelain) || stop "git status failed in the clone"
  [ -z "$CHANGED" ] || stop "the clone has files that differ from the commit $COMMIT: $CHANGED"
  echo "commit: $COMMIT"
  echo "== the limit of open files"
  # dash, the sh of the image, has -n and -H.
  # shellcheck disable=SC3045
  echo "open files: soft $(ulimit -n), hard $(ulimit -Hn)"
  echo "== cargo fetch --locked, wheel.sh --fetch: not run, they need the network (cargo runs offline from the registry)"
  if [ "$MODE" = 1 ]; then echo "--no-tests: the root is made, the commit is cloned, no test runs"; exit 0; fi
  if [ "$MODE" = 2 ]; then echo "== --exec"; sh /ci/exec.sh; echo "exit code $?"; exit 0; fi
  if [ "$MODE" = build ]; then
    t0=$(date +%s)
    build_tests
    rc=$?
    echo "STEP build rc=$rc seconds=$(($(date +%s) - t0))"
    exit "$rc"
  fi
  # Both test steps run, a red first one does not stop the second: a log shows every failure of a run. A step's end is a line
  # `STEP name rc=R seconds=S` that summarize reads.
  t0=$(date +%s)
  run_workspace_tests
  rc=$?
  t1=$(date +%s)
  echo "STEP workspace-tests rc=$rc seconds=$((t1 - t0))"
  run_engine_tests
  rc=$?
  t2=$(date +%s)
  echo "STEP engine-tests rc=$rc seconds=$((t2 - t1))"
  exit 0
}

# -- dispatch to the parts that run in the namespaces ---------------------------------------------------------------------------
case "${1:-}" in
  --ns) ns_part "$@"; exit 2 ;;
  --builder) builder_part "$@"; exit 2 ;;
  --step)
    exec 2>&1
    case "${2:-}" in
      workspace-tests) run_workspace_tests ;;
      engine-tests) run_engine_tests ;;
      *) stop "usage: --step workspace-tests|engine-tests (run by the script itself)" ;;
    esac
    exit $? ;;
  --summarize)
    [ "$#" = 2 ] && [ -f "$2" ] || stop "usage: sh overlay-run.sh --summarize LOG"
    summarize "$2"
    exit $? ;;
esac

# -- the driver: as the account that starts it ----------------------------------------------------------------------------------
usage() {
  cat <<'EOF'
usage: sh ci/linux/overlay-run.sh [--cpus N | --cpu-list LIST] [--times N] [--state DIR] [--restic FILE] [--limit SECONDS]
                                  [--keep] [--no-tests | --exec COMMAND] [--repo DIR] [COMMIT]
       sh ci/linux/overlay-run.sh --candidate [COMMIT]
       sh ci/linux/overlay-run.sh --repeat N [--jobs J] [--load K] [--cpus N] [--step-limit SECONDS] [COMMIT]
       sh ci/linux/overlay-run.sh --summarize LOG
  --candidate       --cpus 2 --repeat 1 --jobs 1 --load 1: what a release candidate has to pass (one run)
  --repeat N        build once, then run the two test commands N times without building again; a red one does not end it
  --jobs J          spread the repeats over J roots at once, each on CPUs of its own (default 1)
  --load K          K busy loops on every CPU of the runs, and a writer on the disk of the state directory (default 0)
  --step-limit S    with --repeat: end a test command that takes longer (default 2400)
  --cpus N          pin the run to N CPUs, the highest numbered ones this process may use (default 4: GitHub's runner)
  --cpu-list LIST   pin the run to these CPUs instead (taskset's list, 8-11 or 2,5)
  --times N         run N times, one after the other, each in a new root (default 1)
  --state DIR       where the runs and the logs lie (default ~/.cache/procession-overlay-run; not a RAM disk)
  --restic FILE     the restic the engine's tests use (default: the one on the PATH)
  --limit SECONDS   end a run that takes longer (default 7200: the workflow's 120 minutes); with --repeat, the build
  --keep            do not remove the directory of a run
  --no-tests        make the root and clone the commit, run no test (a look at what the tests would run in)
  --exec COMMAND    like --no-tests, then run COMMAND (a line for sh) in the checkout of /work/procession, as the tests would
  --repo DIR        the checkout whose commit is tested (default: the one this script lies in)
  COMMIT            the commit to test (default HEAD of the checkout this script lies in)
EOF
}

REPO= CPUS=4 CPULIST= TIMES=1 STATE= RESTIC= LIMIT=7200 KEEP= COMMIT= NOTESTS=0 EXEC=
REPEAT= JOBS=1 LOAD=0 STEPLIMIT=2400 CANDIDATE=
while [ $# -gt 0 ]; do
  case "$1" in
    --help|-h) usage; exit 0 ;;
    --cpus) [ $# -ge 2 ] || stop "--cpus wants a number"; CPUS=$2; shift 2 ;;
    --cpu-list) [ $# -ge 2 ] || stop "--cpu-list wants a list"; CPULIST=$2; shift 2 ;;
    --times) [ $# -ge 2 ] || stop "--times wants a number"; TIMES=$2; shift 2 ;;
    --state) [ $# -ge 2 ] || stop "--state wants a directory"; STATE=$2; shift 2 ;;
    --restic) [ $# -ge 2 ] || stop "--restic wants a file"; RESTIC=$2; shift 2 ;;
    --limit) [ $# -ge 2 ] || stop "--limit wants a number of seconds"; LIMIT=$2; shift 2 ;;
    --repo) [ $# -ge 2 ] || stop "--repo wants a directory"; REPO=$2; shift 2 ;;
    --candidate) CANDIDATE=1 CPUS=2 REPEAT=1 JOBS=1 LOAD=1; shift ;;
    --repeat) [ $# -ge 2 ] || stop "--repeat wants a number"; REPEAT=$2; shift 2 ;;
    --jobs) [ $# -ge 2 ] || stop "--jobs wants a number"; JOBS=$2; shift 2 ;;
    --load) [ $# -ge 2 ] || stop "--load wants a number"; LOAD=$2; shift 2 ;;
    --step-limit) [ $# -ge 2 ] || stop "--step-limit wants a number of seconds"; STEPLIMIT=$2; shift 2 ;;
    --keep) KEEP=1; shift ;;
    --no-tests) NOTESTS=1; shift ;;
    --exec) [ $# -ge 2 ] || stop "--exec wants a command"; EXEC=$2; NOTESTS=2; shift 2 ;;
    -*) usage; stop "unknown option $1" ;;
    *) [ -z "$COMMIT" ] || stop "one commit only"; COMMIT=$1; shift ;;
  esac
done
valid_count "$CPUS" || stop "--cpus wants a whole number above zero: $CPUS"
valid_count "$TIMES" || stop "--times wants a whole number above zero: $TIMES"
valid_count "$LIMIT" || stop "--limit wants a whole number above zero: $LIMIT"
valid_count "$JOBS" || stop "--jobs wants a whole number above zero: $JOBS"
valid_count "$STEPLIMIT" || stop "--step-limit wants a whole number above zero: $STEPLIMIT"
[ "$LOAD" = 0 ] || valid_count "$LOAD" || stop "--load wants a whole number: $LOAD"
if [ -n "$REPEAT" ]; then
  valid_count "$REPEAT" || stop "--repeat wants a whole number above zero: $REPEAT"
  [ "$TIMES" = 1 ] && [ "$NOTESTS" = 0 ] || stop "--repeat goes without --times, --no-tests and --exec"
  [ "$JOBS" -le "$REPEAT" ] || JOBS=$REPEAT
else
  [ "$JOBS" = 1 ] || stop "--jobs goes with --repeat"
fi
[ "$JOBS" = 1 ] || [ -z "$CPULIST" ] || stop "--jobs picks the CPUs itself: no --cpu-list"
[ "$(uname -s)" = Linux ] || stop "this runs on Linux only: it makes namespaces (system: $(uname -s))"
for tool in unshare setpriv taskset pivot_root ip git awk timeout mktemp cp stat cc; do
  command -v "$tool" > /dev/null 2>&1 || stop "$tool is not installed"
done
[ -n "${HOME:-}" ] && [ -d "$HOME/.cargo/bin" ] && [ -d "$HOME/.cargo/registry" ] && [ -d "$HOME/.rustup/toolchains" ] ||
  stop "no Rust toolchain and no crate registry under $HOME (.rustup, .cargo)"
HERE=$(cd "$(dirname "$0")" && pwd -P) || stop "cannot find the directory of this script"
SELF=$HERE/overlay-run.sh
[ -n "$REPO" ] || REPO=$HERE/../..
REPO=$(cd "$REPO" && pwd -P) || stop "cannot find the checkout $REPO"
safe_path "this script" "$SELF"
safe_path HOME "$HOME"
[ -n "$STATE" ] || STATE=$HOME/.cache/procession-overlay-run
safe_path "--state" "$STATE"
mkdir -p "$STATE/logs" || stop "cannot make $STATE"
case "$(stat -f -c %T "$STATE")" in
  tmpfs|ramfs) stop "$STATE is a RAM disk: a run writes some 20 GB into it (--state DIR on a disk)" ;;
esac
if [ -z "$RESTIC" ]; then RESTIC=$(command -v restic) || stop "restic is not on the PATH (--restic FILE)"; fi
[ -f "$RESTIC" ] && [ -x "$RESTIC" ] || stop "restic is not an executable file: $RESTIC"
case "$RESTIC" in /*) ;; *) stop "--restic wants an absolute path" ;; esac
[ -n "$COMMIT" ] || COMMIT=HEAD
SHA=$(git -C "$REPO" rev-parse --verify --quiet "$COMMIT^{commit}") || stop "$COMMIT is not a commit of $REPO"
OBJECTS=$(git -C "$REPO" rev-parse --path-format=absolute --git-path objects) || stop "cannot find the object store of $REPO"
safe_path "the object store" "$OBJECTS"
# The CPUs: the highest N of those this process may use; with --jobs J, the highest J*N, N for each root.
if [ -z "$CPULIST" ]; then
  ALLOWED=$(awk '/^Cpus_allowed_list:/ { print $2 }' /proc/self/status)
  CPULIST=$(printf '%s\n' "$ALLOWED" | awk -v n="$((CPUS * JOBS))" -F, '{
      for (i = 1; i <= NF; i++) {
        split($i, r, "-"); lo = r[1] + 0; hi = (r[2] == "" ? lo : r[2] + 0)
        for (c = lo; c <= hi; c++) all[++m] = c
      }
    }
    END { if (m < n) exit 1; s = ""; for (i = m - n + 1; i <= m; i++) s = s (s == "" ? "" : ",") all[i]; print s }') ||
    stop "this process may use fewer than $((CPUS * JOBS)) CPUs ($ALLOWED)"
fi
case "$CPULIST" in ''|*[!0-9,-]*) stop "a CPU list is numbers, commas and dashes: $CPULIST" ;; esac
NCPU=$(taskset -c "$CPULIST" nproc) || stop "taskset cannot use the CPUs $CPULIST"
# One try that the namespaces and an overlay mount work for this account, before a bundle is made.
PROBE=$(mktemp -d "$STATE/probe.XXXXXX") || stop "cannot make a directory in $STATE"
mkdir "$PROBE/l" "$PROBE/u" "$PROBE/w" "$PROBE/m"
if ! unshare --user --map-user=1000 --map-group=1000 --keep-caps --mount --net --pid --fork --uts --ipc \
    mount -t overlay overlay -o "lowerdir=$PROBE/l,upperdir=$PROBE/u,workdir=$PROBE/w,userxattr" "$PROBE/m" > "$PROBE/out" 2>&1; then
  cat "$PROBE/out"
  chmod -R u+rwX "$PROBE"; rm -rf "${PROBE:?}"
  stop "this account cannot make a user namespace with an overlay mount (kernel.unprivileged_userns_clone, user.max_user_namespaces, AppArmor?)"
fi
chmod -R u+rwX "$PROBE"; rm -rf "${PROBE:?}"

# one_cpu_per_line LIST: taskset's list spread out, one CPU a line.
one_cpu_per_line() {
  printf '%s\n' "$1" | awk -F, '{ for (i = 1; i <= NF; i++) { split($i, r, "-"); hi = (r[2] == "" ? r[1] : r[2])
    for (c = r[1] + 0; c <= hi + 0; c++) print c } }'
}

STAMP=$(date +%Y%m%d-%H%M%S)
LOG=$STATE/logs/overlay-run.${SHA%"${SHA#????????????}"}.$((NCPU / JOBS))cpu.$STAMP.log
CHILDREN=
RUNS=
LOADPIDS=
LOADDIR=
stop_load() {
  for p in $LOADPIDS; do kill -TERM "$p" 2> /dev/null; done
  for p in $LOADPIDS; do wait "$p" 2> /dev/null; done
  LOADPIDS=
  if [ -n "$LOADDIR" ]; then rm -rf "${LOADDIR:?}"; LOADDIR=; fi
}
# The logs of the series, whole or cut short, into the one log that stays.
join_series() {
  s=0
  while [ "$s" -lt "$JOBS" ]; do
    s=$((s + 1))
    if [ -f "$LOG.series$s" ]; then cat "$LOG.series$s" >> "$LOG"; rm -f "$LOG.series$s"; fi
  done
}
remove_run() { if [ -z "$KEEP" ]; then chmod -R u+rwX "$1" 2> /dev/null; rm -rf "${1:?}"; else echo "kept: $1"; fi; }
cleanup() {
  for p in $CHILDREN; do kill -TERM "$p" 2> /dev/null; done
  for p in $CHILDREN; do wait "$p" 2> /dev/null; done
  CHILDREN=
  stop_load
  join_series
  for d in $RUNS; do [ ! -d "$d" ] || remove_run "$d"; done
  RUNS=
}
trap cleanup EXIT
# A signal that comes while start_root starts its process waits until CHILDREN records it, so that cleanup ends it.
STARTING='' HELD=''
signalled() { if [ -n "$STARTING" ]; then HELD=$1; else exit "$1"; fi; }
trap 'signalled 129' HUP
trap 'signalled 130' INT
trap 'signalled 143' TERM

# The load: a runner whose neighbours take its time. LOAD busy loops on every CPU of the runs, which the scheduler then shares
# between them and the tests, and a writer that has 64 MiB written through to the disk of STATE about once a second. Each of
# them ends by itself when this script is gone, also after a SIGKILL.
# shellcheck disable=SC2016
SPIN='while kill -0 "$1" 2> /dev/null; do i=0; while [ "$i" -lt 100000 ]; do i=$((i + 1)); done; done'
# shellcheck disable=SC2016
WRITE='while kill -0 "$1" 2> /dev/null; do dd if=/dev/zero of="$2/blob" bs=1M count=64 conv=fsync 2> /dev/null; sleep 1; done; rm -rf "${2:?}"'
start_load() {
  [ "$LOAD" != 0 ] || return 0
  for c in $(one_cpu_per_line "$CPULIST"); do
    k=0
    while [ "$k" -lt "$LOAD" ]; do
      k=$((k + 1))
      taskset -c "$c" sh -c "$SPIN" overlay-load "$$" < /dev/null > /dev/null 2>&1 &
      LOADPIDS="$LOADPIDS $!"
    done
  done
  LOADDIR=$(mktemp -d "$STATE/load.XXXXXX") || stop "cannot make a directory in $STATE"
  sh -c "$WRITE" overlay-load "$$" "$LOADDIR" < /dev/null > /dev/null 2>&1 &
  LOADPIDS="$LOADPIDS $!"
}

# new_run: a directory RUN for one root, with what is mounted into it.
new_run() {
  RUN=$(mktemp -d "$STATE/run.XXXXXX") || stop "cannot make a directory in $STATE"
  RUNS="$RUNS $RUN"
  # The commit as a bundle, from a repository of its own that borrows the objects of the checkout: nothing in the checkout
  # changes, and any commit can be bundled, which `git bundle create FILE COMMIT` cannot do for want of a ref.
  mkdir "$RUN/b" && git init -q --bare "$RUN/b/r.git" || stop "cannot make a repository in $RUN"
  printf '%s\n' "$OBJECTS" > "$RUN/b/r.git/objects/info/alternates"
  git -C "$RUN/b/r.git" update-ref refs/heads/commit "$SHA" || stop "cannot name the commit"
  git -C "$RUN/b/r.git" symbolic-ref HEAD refs/heads/commit || stop "cannot set HEAD"
  git -C "$RUN/b/r.git" bundle create "$RUN/procession.bundle" HEAD > /dev/null 2>&1 || stop "cannot make the bundle of $SHA"
  chmod 0644 "$RUN/procession.bundle"
  rm -rf "${RUN:?}/b"
  printf '%s\n' "$EXEC" > "$RUN/exec.sh"
  cc -shared -fPIC -O1 -o "$RUN/idshim.so" "$HERE/overlay-idshim.c" -ldl || stop "cannot make the library of ci/linux/overlay-idshim.c"
}
# start_root LIMIT CPULIST LOG MODE BASE FIRST COUNT TOTAL: the root of RUN, in the background; its process is CHILD.
start_root() {
  hosthex=$(printf '%s' "$RUN" | cksum | awk '{ printf "%012x", $1 }')
  STARTING=1
  timeout -k 30 "$1" unshare --user --map-user=1000 --map-group=1000 --keep-caps --mount --net --pid --fork --kill-child \
    --uts --ipc --mount-proc sh "$SELF" --ns "$RUN" "$HOME" "$2" "$hosthex" "$RESTIC" "$SELF" "$4" "$5" "$6" "$7" "$8" "$STEPLIMIT" \
    < /dev/null >> "$3" 2>&1 &
  CHILD=$!
  CHILDREN="$CHILDREN $CHILD"
  STARTING=
  [ -z "$HELD" ] || exit "$HELD"
}

{
  echo "overlay-run of $SHA on $((NCPU / JOBS)) CPUs (of $CPULIST), ${REPEAT:+$REPEAT repeat(s) in $JOBS root(s)}${REPEAT:-$TIMES run(s)}; load $LOAD; state $STATE"
  echo "host: $(uname -srm); cargo: $(cargo --version 2> /dev/null); restic: $RESTIC"
} > "$LOG"
echo "log: $LOG"

# A candidate also holds the rule on how tests wait, with no wait left to be mended (ci/sweep/waits.py --candidate), on
# the commit's own files. Red ends the run before anything is built.
if [ -n "$CANDIDATE" ]; then
  command -v python3 > /dev/null 2>&1 || stop "python3 is not installed"
  WAITS=$(mktemp -d "$STATE/waits.XXXXXX") || stop "cannot make a directory in $STATE"
  RUNS="$RUNS $WAITS"
  git -C "$REPO" archive -o "$WAITS/commit.tar" "$SHA" && tar -x -f "$WAITS/commit.tar" -C "$WAITS" ||
    stop "cannot unpack $SHA"
  if ! python3 "$WAITS/ci/sweep/waits.py" --candidate > "$WAITS/waits.out" 2>&1; then
    cat "$WAITS/waits.out" >> "$LOG"
    grep '^FAIL' "$WAITS/waits.out" | head -n 20
    echo "RESULT red: a test waits for the machine, or is still to be mended (ci/sweep/waits.py --candidate)" | tee -a "$LOG"
    exit 1
  fi
  tail -n 1 "$WAITS/waits.out" | tee -a "$LOG"
fi

if [ -z "$REPEAT" ]; then
  start_load
  i=0
  while [ "$i" -lt "$TIMES" ]; do
    i=$((i + 1))
    new_run
    echo "==== run $i of $TIMES" >> "$LOG"
    echo "run $i of $TIMES: $(date +%T)"
    start=$(date +%s)
    start_root "$LIMIT" "$CPULIST" "$LOG" "$NOTESTS" - 1 1 1
    wait "$CHILD"
    rc=$?
    CHILDREN=
    [ "$rc" != 124 ] && [ "$rc" != 137 ] || echo "RUN-TIMEOUT: the run did not end within $LIMIT seconds and was ended" >> "$LOG"
    echo "the run ended with exit code $rc after $(($(date +%s) - start)) seconds" >> "$LOG"
    remove_run "$RUN"
  done
  stop_load
else
  new_run
  BUILD=$RUN
  echo "the build: $(date +%T)"
  start_root "$LIMIT" "$CPULIST" "$LOG" build - 1 1 1
  wait "$CHILD" || { CHILDREN=; tail -n 30 "$LOG"; echo "RESULT red: the build failed" | tee -a "$LOG"; exit 1; }
  CHILDREN=
  cpus=$(one_cpu_per_line "$CPULIST")
  per=$((NCPU / JOBS))
  first=1
  s=0
  start_load
  while [ "$s" -lt "$JOBS" ]; do
    count=$((REPEAT / JOBS))
    [ "$s" -ge $((REPEAT % JOBS)) ] || count=$((count + 1))
    list=$(printf '%s\n' "$cpus" | sed -n "$((s * per + 1)),$((s * per + per))p" | paste -s -d , -)
    s=$((s + 1))
    new_run
    echo "==== series $s: repeats $first to $((first + count - 1)), CPUs $list" > "$LOG.series$s"
    echo "series $s: repeats $first to $((first + count - 1)) on CPUs $list, $(date +%T), $LOG.series$s"
    start_root "$((count * (2 * STEPLIMIT + 120)))" "$list" "$LOG.series$s" series "$BUILD" "$first" "$count" "$REPEAT"
    first=$((first + count))
  done
  for p in $CHILDREN; do wait "$p"; done
  CHILDREN=
  stop_load
  join_series
  for d in $RUNS; do remove_run "$d"; done
  RUNS=
fi

if [ "$NOTESTS" != 0 ]; then cat "$LOG"; echo "RESULT none: --no-tests, no test ran" | tee -a "$LOG"; exit 0; fi
summarize "$LOG" > "$LOG.verdict"
vrc=$?
{
  sed '$d' "$LOG.verdict"
  if [ -n "$CANDIDATE" ]; then
    verdict=FAIL
    [ "$vrc" != 0 ] || verdict=PASS
    echo "the_release_test_set_stays_green_as_a_fresh_account_on_two_busy_cpus: $verdict"
  fi
  tail -n 1 "$LOG.verdict"
} | tee -a "$LOG"
rm -f "$LOG.verdict"
exit "$vrc"
