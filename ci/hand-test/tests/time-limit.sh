# Sourced by the tests of the scripts under ci/ and by the flow tests of the hand scripts: the hang guard, the wait for
# what no event announces, a time limit and the default of the signals a test sends, with what macOS and Linux both have
# (sh and perl). Stock macOS has no `timeout`.

# signals_default "$@": the first call of a test that sends a signal to what it starts, before it makes anything. A shell
# starts a background job with INT and QUIT ignored (HUP too, under nohup), and every program under it keeps that: a script
# that traps INT never gets the signal, and one that does not trap it is not ended by it. The result of such a test would
# then depend on how it was started. Where it was started so, it starts again, with INT, QUIT, HUP, TERM and PIPE at their
# default. sh cannot do that for a signal ignored at its own start; perl can, and it is on a Mac as on Linux. The start
# again is an exec, so $$ stays: SIGNALS_DEFAULT_PID holds the pid it was done for, and a program under the test, which
# has another pid, is no mark of it.
signals_default() {
  [ "${SIGNALS_DEFAULT_PID-}" != "$$" ] || return 0
  SIGNALS_DEFAULT_PID=$$
  export SIGNALS_DEFAULT_PID
  exec perl -e '$SIG{$_} = "DEFAULT" for qw(INT QUIT HUP TERM PIPE); exec { $ARGV[0] } @ARGV; die "signals_default: $ARGV[0]: $!\n"' sh "$0" "$@"
}

# The hang guard of the shell tests, in seconds: the one ceiling on a wait for what must come. It only turns a wait that
# never ends into a failure that names what was waited for.
HANG_GUARD=120

# await WHAT COMMAND...: until COMMAND succeeds, for what no event reaches the test (a file or a process of a program
# that is not its child). The pause decides nothing; past the hang guard it says WHAT it waited for and fails.
await() {
  await_what=$1
  shift
  await_left=$((HANG_GUARD * 20))
  until "$@"; do
    [ "$await_left" -gt 0 ] || { echo "FAIL: waited $HANG_GUARD s, past the hang guard, for $await_what"; return 1; }
    await_left=$((await_left - 1))
    /bin/sleep 0.05
  done
}

# quick_pauses DIR [LINE]: a `sleep` in DIR that takes a tenth of the time it is asked for, after LINE (a line of sh, for a
# pause it leaves out altogether). A hand script pauses so that a person sees what it did (`sleep 10`, `sleep 1` between
# two looks); against stand-ins that answer at once nothing depends on the length of such a pause, so the test moves the
# clock the script's pauses go by, and DIR, on the PATH the script is given, holds it. The script's waits for an event
# count their pauses, so their ceilings shrink with them (to 12 s for the hang guard of 120). Programs a test starts by
# their own path, not by the PATH, keep the system's sleep.
quick_pauses() {
  printf '%s\n' '#!/bin/sh' "${2-:}" 'exec /bin/sleep "$(awk -v s="$1" '"'"'BEGIN { printf "%.2f", s / 10 }'"'"')"' > "$1/sleep" &&
    chmod +x "$1/sleep"
}

# time_limit SECONDS COMMAND...: runs COMMAND in a process group of its own. After SECONDS the group gets TERM, and KILL
# 5 seconds later; then the status is 124. Otherwise it is COMMAND's own, 128 and the signal's number where a signal ended
# it. INT, TERM and HUP are passed on to the group. COMMAND cannot read from the terminal.
time_limit() {
  perl -e '
    use POSIX ();
    my $seconds = shift @ARGV;
    # Held back until the handlers know the child: a signal in between would end this process and leave the group running.
    my $held = POSIX::SigSet->new(POSIX::SIGINT(), POSIX::SIGTERM(), POSIX::SIGHUP());
    POSIX::sigprocmask(POSIX::SIG_BLOCK(), $held);
    my $pid = fork;
    defined $pid or die "time_limit: fork: $!\n";
    if (!$pid) {
      setpgrp(0, 0);
      POSIX::sigprocmask(POSIX::SIG_UNBLOCK(), $held);
      exec { $ARGV[0] } @ARGV;
      print STDERR "time_limit: $ARGV[0]: $!\n";
      POSIX::_exit(127);
    }
    setpgrp($pid, $pid);
    my $over = 0;
    $SIG{ALRM} = sub { kill($over ? "KILL" : "TERM", -$pid); $over = 1; alarm 5 };
    for my $name (qw(INT TERM HUP)) { $SIG{$name} = sub { kill($name, -$pid) } }
    POSIX::sigprocmask(POSIX::SIG_UNBLOCK(), $held);
    alarm $seconds;
    waitpid($pid, 0) == $pid or die "time_limit: wait: $!\n";
    my $status = $?;
    alarm 0;
    if ($over) { kill("KILL", -$pid); exit 124 }
    exit($status & 127 ? 128 + ($status & 127) : $status >> 8);
  ' "$@"
}
