# Sourced by the tests of the scripts under ci/ and by the flow tests of the hand scripts: the hang guard, the wait for
# what no event announces, and a time limit with what macOS and Linux both have (sh and perl). Stock macOS has no
# `timeout`.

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
