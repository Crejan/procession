#!/bin/sh
# The steps that run as root, each one of the workspace's own scripts run unchanged from the checkout:
#   sh /ci/inside/root-step.sh admin-check    crates/p-age/proposals/admin-group-check/check-administrators.sh CHECKOUT
#   sh /ci/inside/root-step.sh admin-undo     its undo-administrators.sh, then: is anything of it left?
#   sh /ci/inside/root-step.sh syslog         start rsyslogd and prove that an auth.info line reaches a file a2 reads
#   sh /ci/inside/root-step.sh stage-a1       crates/p-robe/proposals/stage1/a1-prepare.sh CHECKOUT
#   sh /ci/inside/root-step.sh stage-a2       a2-check-rule.sh; its log files are kept in /ci/out before undo removes them
#   sh /ci/inside/root-step.sh stage-a3       a3-run-cross.sh CHECKOUT; then the audit lines of probe, as syslog has them
#   sh /ci/inside/root-step.sh stage-a-undo   undo.sh, then: is anything of Stage A left?
#   sh /ci/inside/root-step.sh usher-linux-rt cargo test -p p-usher --test linux_rt as root; a test that skipped itself is a SKIP
#   sh /ci/inside/root-step.sh admin-root     cargo test -p p-age --test administrators as root; fails if not uid 0 or no test ran
#   sh /ci/inside/root-step.sh package        ci/package/package.sh as the builder, in a new, empty target; the archive and
#                                             its digests go to /ci/out/package
#   sh /ci/inside/root-step.sh collect        what goes back to the Mac, as one tar file, and printed
# The names of accounts, groups and directories are never repeated here: where this script needs them (to see what an undo
# left behind) it reads them from the workspace's own common.sh and b-common.sh. The exit code is the script's own; a
# leftover after an undo makes it 1.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/common.sh"
WHICH=${1:?usage: sh root-step.sh admin-check|admin-undo|syslog|stage-a1|stage-a2|stage-a3|stage-a-undo|usher-linux-rt|admin-root|package|collect}
AGC=$CHECKOUT/crates/p-age/proposals/admin-group-check
ST1=$CHECKOUT/crates/p-robe/proposals/stage1

need_root
need_script() { [ -f "$1" ] || stop "$1 is not in the checkout"; }
need_checkout() {
  [ -d "$CHECKOUT/.git" ] || stop "$CHECKOUT is not a checkout: the prepare step has not passed"
}

# probe_lines: the audit lines of probe (tag probe) in the files a2-check-rule.sh reads, with the same pattern it uses.
probe_lines() {
  for f in $SYSLOG_FILES; do
    [ -r "$f" ] && grep ' probe\[\| probe:' "$f" 2>/dev/null
  done
  return 0
}

case "$WHICH" in
  admin-check)
    need_checkout; need_script "$AGC/check-administrators.sh"
    say_command "sh $AGC/check-administrators.sh $CHECKOUT"
    sh "$AGC/check-administrators.sh" "$CHECKOUT"
    exit $?
    ;;

  admin-undo)
    need_checkout; need_script "$AGC/undo-administrators.sh"; need_script "$AGC/common.sh"
    say_command "sh $AGC/undo-administrators.sh"
    sh "$AGC/undo-administrators.sh"
    RC=$?
    echo "exit code of undo-administrators.sh: $RC"
    # Is anything left? The names are the workspace's (its common.sh), read in a subshell so that its helpers do not replace these.
    (
      . "$AGC/common.sh"
      LEFT=0
      for name in "$BROKER" "$MEMBER" "$OTHER"; do
        if getent passwd "$name" >/dev/null; then echo "FAIL: the account $name is still there after the undo"; LEFT=1; fi
      done
      if getent group "$GROUP" >/dev/null; then echo "FAIL: the group $GROUP is still there after the undo"; LEFT=1; fi
      for path in "$STATEDIR" "$ROOTDIR" "$BINDIR"; do
        if exists "$path"; then echo "FAIL: $path is still there after the undo"; LEFT=1; fi
      done
      if [ "$LEFT" = 0 ]; then echo "PASS: nothing of the check is left: no account, no group, none of its directories"; fi
      exit "$LEFT"
    )
    LEFT=$?
    [ "$RC" = 0 ] && [ "$LEFT" = 0 ] && exit 0
    [ "$RC" != 0 ] && exit "$RC"
    exit 1
    ;;

  syslog)
    # probe writes its audit line with `logger -t probe -p auth.info` and refuses a call if that fails; a2 then looks for the
    # lines in the journal and in $SYSLOG_FILES. There is no journald in this container, so a syslog daemon is started, and it
    # is proved here, with a line of the same facility and level, before Stage A depends on it. If this does not pass, Stage A
    # is not run: its failures would only say "no audit line" in other words.
    say_command "sh /ci/inside/root-step.sh syslog   (this script's own work: rsyslogd, then logger -t ci-linux -p auth.info, then a look into $SYSLOG_FILES)"
    command -v rsyslogd >/dev/null 2>&1 || stop "rsyslogd is not installed in the image"
    command -v logger >/dev/null 2>&1 || stop "logger is not installed in the image"
    # The hang guard of the two waits for rsyslogd below, in seconds: it only turns a wait that never ends into a STOP.
    HANG_GUARD=120
    if [ -S /dev/log ]; then
      echo "a syslog socket is there already: /dev/log (nothing started)"
    else
      OUT1=$(rsyslogd 2>&1); RC=$?
      [ "$RC" = 0 ] || { echo "STOP: rsyslogd did not start"; show_output "$RC" "$OUT1"; exit 2; }
      [ -z "$OUT1" ] || { echo "rsyslogd said:"; printf '%s\n' "$OUT1" | sed 's/^/    | /'; }
      n=0
      until [ -S /dev/log ]; do
        [ "$n" -ge $((HANG_GUARD * 10)) ] && { echo "STOP: rsyslogd started but there is no socket /dev/log after $HANG_GUARD s"; show_output "$RC" "$OUT1"; ps -e 2>&1 | sed 's/^/    | /'; exit 2; }
        sleep 0.1; n=$((n + 1))
      done
      echo "started rsyslogd; /dev/log is there"
    fi
    TOKEN="ci-linux-proof-$$-$(date +%s)"
    OUT1=$(logger -t ci-linux -p auth.info -- "$TOKEN" 2>&1); RC=$?
    [ "$RC" = 0 ] || { echo "STOP: logger failed, as it would for probe"; show_output "$RC" "$OUT1"; exit 2; }
    n=0; WHERE=
    while [ -z "$WHERE" ]; do
      for f in $SYSLOG_FILES; do
        if [ -r "$f" ] && grep -q "$TOKEN" "$f" 2>/dev/null; then WHERE=$f; break; fi
      done
      [ -n "$WHERE" ] && break
      [ "$n" -ge $((HANG_GUARD * 10)) ] && break
      sleep 0.1; n=$((n + 1))
    done
    if [ -z "$WHERE" ]; then
      echo "STOP: an auth.info line written with logger did not reach any of: $SYSLOG_FILES (waited $HANG_GUARD s). What is in /var/log:"
      ls -la /var/log 2>&1 | sed 's/^/    | /'
      exit 2
    fi
    pass "an auth.info line written with logger is in $WHERE: $(grep "$TOKEN" "$WHERE" | tail -n 1)"
    exit 0
    ;;

  stage-a1)
    need_checkout; need_script "$ST1/a1-prepare.sh"
    say_command "sh $ST1/a1-prepare.sh $CHECKOUT"
    sh "$ST1/a1-prepare.sh" "$CHECKOUT"
    exit $?
    ;;

  stage-a2)
    need_checkout; need_script "$ST1/a2-check-rule.sh"; need_script "$ST1/b-common.sh"
    say_command "sh $ST1/a2-check-rule.sh"
    sh "$ST1/a2-check-rule.sh"
    RC=$?
    # a2 keeps its full output in the state directory (check.log, .out, .err, .syslog), and undo.sh removes it: keep it first.
    SD=$(. "$ST1/b-common.sh" >/dev/null 2>&1; printf '%s\n' "$STATEDIR")
    if [ -n "$SD" ] && [ -d "$SD" ]; then
      install -d -o root -g root -m 0755 "$OUT/stage-a2"
      for f in "$SD"/check.log*; do
        [ -f "$f" ] && install -o root -g root -m 0644 "$f" "$OUT/stage-a2/"
      done
      echo "kept for the result: $(ls "$OUT/stage-a2" 2>/dev/null | tr '\n' ' ')"
    else
      echo "note: the state directory of Stage A (${SD:-not named by b-common.sh}) is not there: a2's own log files are not kept"
    fi
    exit "$RC"
    ;;

  stage-a3)
    need_checkout; need_script "$ST1/a3-run-cross.sh"
    say_command "sh $ST1/a3-run-cross.sh $CHECKOUT"
    sh "$ST1/a3-run-cross.sh" "$CHECKOUT"
    RC=$?
    # The runbook says: then look at the verbs with `journalctl -t probe | grep call=`. There is no journal here; the same
    # lines are in the syslog files, and they are printed and kept.
    echo "== the audit lines of probe in syslog (what the runbook reads with journalctl -t probe)"
    install -d -o root -g root -m 0755 "$OUT/stage-a"
    probe_lines > "$OUT/stage-a/probe-audit-lines.txt"
    chmod 0644 "$OUT/stage-a/probe-audit-lines.txt"
    if [ -s "$OUT/stage-a/probe-audit-lines.txt" ]; then cat "$OUT/stage-a/probe-audit-lines.txt"; else echo "(none)"; fi
    exit "$RC"
    ;;

  stage-a-undo)
    need_checkout; need_script "$ST1/undo.sh"; need_script "$ST1/b-common.sh"
    say_command "sh $ST1/undo.sh"
    sh "$ST1/undo.sh"
    RC=$?
    echo "exit code of undo.sh: $RC"
    (
      . "$ST1/b-common.sh"
      LEFT=0
      if id "$SVC" >/dev/null 2>&1; then echo "FAIL: the account $SVC is still there after the undo"; LEFT=1; fi
      # The rule is named in a1-prepare.sh only (RULE=/etc/sudoers.d/probe-svc), which cannot be sourced: it is read from there.
      RULE=$(sed -n 's/^RULE=//p' "$ST1/a1-prepare.sh" | head -n 1)
      [ -n "$RULE" ] || { echo "FAIL: cannot read the rule's path from a1-prepare.sh, so cannot say whether it is gone"; LEFT=1; }
      for path in $RULE "$PROBE" /var/lib/probe "$STATEDIR"; do
        if exists "$path"; then echo "FAIL: $path is still there after the undo"; LEFT=1; fi
      done
      if [ "$LEFT" = 0 ]; then echo "PASS: nothing of Stage A is left: no account $SVC, no rule, no $PROBE, no /var/lib/probe, no $STATEDIR"; fi
      exit "$LEFT"
    )
    LEFT=$?
    [ "$RC" = 0 ] && [ "$LEFT" = 0 ] && exit 0
    [ "$RC" != 0 ] && exit "$RC"
    exit 1
    ;;

  usher-linux-rt)
    # As root: the tests make SCHED_FIFO threads and need CAP_SYS_NICE. A target directory of its own, so that nothing of
    # root's lands in the builder's target/. CARGO_HOME is the builder's: this step runs after every step that builds as
    # the builder. PUSHER_TESTS_STRICT is not in STRICT_ENV: a container without CAP_SYS_NICE makes this a SKIP, not a FAIL.
    need_checkout
    COMMAND="cd $CHECKOUT && env CARGO_TERM_COLOR=never CARGO_TARGET_DIR=$ROOT_TARGET $STRICT_ENV cargo test -p p-usher --offline --test linux_rt -- --show-output"
    say_command "su - root -c '$COMMAND'"
    echo "root's effective capabilities (CapEff): $(sed -n 's/^CapEff:[[:space:]]*//p' /proc/self/status)"
    echo "online CPUs: $(cat /sys/devices/system/cpu/online 2>/dev/null)"
    install -d -o root -g root -m 0755 "$OUT/usher-linux-rt"
    RT_LOG=$OUT/usher-linux-rt/cargo-test.log
    su - root -c "$COMMAND" > "$RT_LOG" 2>&1
    RC=$?
    chmod 0644 "$RT_LOG"
    cat "$RT_LOG"
    echo "exit code of cargo test: $RC"
    [ "$RC" = 0 ] || exit "$RC"
    SKIPS=$(usher_rt_skips "$RT_LOG")
    if [ -n "$SKIPS" ]; then
      printf '%s\n' "$SKIPS" | sed 's/^/SKIPPED: linux_rt: /'
      say_skip "linux_rt: $(printf '%s\n' "$SKIPS" | head -n 1)"
    fi
    exit 0
    ;;

  admin-root)
    # As root: the branch for uid 0 of the administrators' tests. Root's target directory and the builder's CARGO_HOME, as
    # usher-linux-rt has them; what root wrote into CARGO_HOME and the checkout is given back to the builder at the end.
    need_checkout
    AR_TEST=with_a_group_configured_the_brokers_own_user_is_dropped_unread_and_nothing_changes
    COMMAND="cd $CHECKOUT && env CARGO_TERM_COLOR=never CARGO_TARGET_DIR=$ROOT_TARGET $STRICT_ENV cargo test -p p-age --offline --test administrators -- --show-output"
    say_command "su - root -c '$COMMAND'"
    AR_UID=$(su - root -c 'id -u')
    echo "uid of the shell cargo runs in: $AR_UID"
    [ "$AR_UID" = 0 ] || stop "the tests were to run as uid 0 and the shell is uid ${AR_UID:-unknown}"
    install -d -o root -g root -m 0755 "$OUT/admin-root"
    AR_LOG=$OUT/admin-root/cargo-test.log
    su - root -c "$COMMAND" > "$AR_LOG" 2>&1
    RC=$?
    chmod 0644 "$AR_LOG"
    cat "$AR_LOG"
    echo "exit code of cargo test: $RC"
    chown -R "$BUILDER:$BUILDER" "$CARGO_HOME_DIR" "$CHECKOUT" || stop "cannot give $CARGO_HOME_DIR and $CHECKOUT back to $BUILDER"
    [ "$RC" = 0 ] || exit "$RC"
    N=$(tests_passed "$AR_LOG")
    echo "tests passed: $N"
    [ "$N" -gt 0 ] || { echo "FAIL: cargo test passed and ran no test"; exit 1; }
    test_ok "$AR_LOG" "$AR_TEST" || { echo "FAIL: $AR_TEST did not run and pass"; exit 1; }
    echo "PASS: $N tests passed as uid 0, $AR_TEST among them"
    exit 0
    ;;

  package)
    # Built by the builder in a target of its own, made empty first: what ships never comes from the build cache. Root
    # copies the result to where collect packs it.
    need_checkout; need_script "$CHECKOUT/ci/package/package.sh"
    fresh_package_dirs "$BUILDER" || stop "cannot make $PACKAGE_TARGET and $PACKAGE_DIR empty for $BUILDER"
    # usher-linux-rt and admin-root ran cargo as root just before, on the builder's CARGO_HOME.
    chown -R "$BUILDER:$BUILDER" "$CARGO_HOME_DIR" || stop "cannot give $CARGO_HOME_DIR back to $BUILDER"
    COMMAND=$(package_command)
    say_command "su - $BUILDER -c '$COMMAND'"
    as_builder "$COMMAND"
    RC=$?
    echo "exit code of package.sh: $RC"
    [ "$RC" = 0 ] || exit "$RC"
    install -d -o root -g root -m 0755 "$OUT/package"
    for f in "$PACKAGE_DIR"/*.tar.gz "$PACKAGE_DIR"/SHA256SUMS; do
      [ -f "$f" ] || stop "package.sh passed and $f is not there"
      install -o root -g root -m 0644 "$f" "$OUT/package/" || stop "cannot copy $f to $OUT/package"
    done
    ls -l "$OUT/package"
    exit 0
    ;;

  collect)
    say_command "sh /ci/inside/root-step.sh collect"
    [ -d "$OUT" ] || stop "$OUT is not a directory"
    install -d -o root -g root -m 0755 "$OUT/syslog"
    for f in $SYSLOG_FILES; do
      [ -r "$f" ] && install -o root -g root -m 0644 "$f" "$OUT/syslog/"
    done
    # Printed as well as packed: what is printed reaches the Mac with this step's log even if the copy of the tar file fails.
    for f in "$OUT"/facts.txt "$OUT"/stage-a2/* "$OUT"/stage-a/* "$OUT"/usher-linux-rt/* "$OUT"/admin-root/* "$OUT"/syslog/*; do
      [ -f "$f" ] || continue
      echo "===== $f"
      cat "$f"
    done
    echo "===== packing"
    OUT1=$(tar -cf /ci/results.tar -C /ci out 2>&1); RC=$?
    [ "$RC" = 0 ] || { echo "STOP: tar failed"; show_output "$RC" "$OUT1"; exit 2; }
    chmod 0644 /ci/results.tar
    ls -l /ci/results.tar
    pass "packed $OUT into /ci/results.tar"
    exit 0
    ;;

  *) stop "unknown step: $WHICH" ;;
esac
