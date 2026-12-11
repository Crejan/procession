# p-usher

An usher for realtime threads. p-usher keeps unprivileged `SCHED_FIFO` and
`SCHED_RR` threads off the housekeeping CPUs of a realtime Linux host, and it
tells the thread's owner when it had to step in. Its watchdog (off by default)
watches the housekeeping CPUs for starvation that moving threads cannot
prevent, names the culprit and, as a last resort, demotes it.

```
cargo install p-usher
```

## Upgrading: stricter files (can stop a start)

From this version p-usher refuses a configuration file that group or others
can write, and an SMTP password file (`email.password_file`) that has any
permission for group or others, or that is not owned by root or the user
running p-usher. After an upgrade a host that ran before may therefore fail to
start. **Before upgrading**, run the new binary's check; it reads exactly what
the daemon would read, changes nothing, and exits non-zero if the daemon would
refuse to start:

```
p-usher --check                  # or: p-usher --check --config /path/to/p-usher.toml
```

It prints one `refused: ...` line per problem, each with the command that
fixes it. The usual ones:

```
sudo chown root:root /etc/p-usher.toml && sudo chmod 644 /etc/p-usher.toml
sudo chown root:root /etc/p-usher.smtp-password && sudo chmod 600 /etc/p-usher.smtp-password
```

(use the user that runs p-usher instead of `root` if it is not root). The
details of what is refused are under "The configuration file is checked" below.

## Why

On a PREEMPT_RT host with RT throttling disabled, a user thread at any RT
priority that never blocks owns its CPU. If that CPU is a housekeeping CPU, the
thread starves kernel threads (`rcuc/N`, `ksoftirqd/N`, kworkers), and with
them the network, NFS and ssh. The host looks dead and gets reported as broken
hardware. On the isolated CPUs the same thread only competes with its owner's
own work.

## What it does

Every `interval` (default 1 s), p-usher scans `/proc/<pid>/task/<tid>` for
threads with these properties:

- the policy is `SCHED_FIFO` or `SCHED_RR`,
- it is not a kernel thread,
- it is not exempt (root, `exempt_users`, `exempt_groups`, `exempt_comm`).

The **allowed set** A is `/sys/devices/system/cpu/isolated`, or `allowed_cpus`
if set. The **housekeeping set** H is every other online CPU. When a thread's
affinity overlaps H, p-usher does one of two things:

| affinity          | action     | new affinity                               |
|-------------------|------------|--------------------------------------------|
| overlaps A too    | `restrict` | affinity ∩ A                               |
| entirely inside H | `move`     | first CPU of A (or `move_target`)          |

If the kernel refuses (for example because a cgroup cpuset contains no CPU of
A), the result is a `failed` intervention. That thread is then retried with
backoff, starting at 10 s and doubling up to 10 min.

Every intervention is logged to stderr, which goes to the journal under
systemd, and handed to the notifiers:

- **Prometheus textfile** (`[prometheus]`): `<dir>/p_usher.prom` for the
  node_exporter textfile collector. It carries
  `p_usher_interventions_total{user,action,enforced}`,
  `p_usher_last_intervention_timestamp_seconds{user,comm,action,enforced}`
  (these series expire after `retain`), `p_usher_allowed_cpus` and
  `p_usher_up`. It sees every intervention.
- **Email** (`[email]`): a plain-text explanation for the owner. Functional
  accounts go to `admin`. A thread that keeps re-pinning itself onto H is
  enforced every time, but mail goes out at most once per `notify_throttle`
  for each (user, comm, action).

`mode = "report"` makes the same decisions and sends the same notifications
with `enforced = false`, but it never calls `sched_setaffinity`. Use it to roll
p-usher out on a host before it enforces anything.

If A is empty, p-usher evaluates nothing, logs an error and exports
`p_usher_allowed_cpus 0` so you can alert on it.

## What it deliberately does not do

- **It does not cure starvation.** A thread that hogs an isolated CPU stays
  there. Detecting and boosting starved tasks is
  [stalld](https://gitlab.com/rt-linux-tools/stalld)'s job.
- **It does not throttle or kill.** The affinity enforcement leaves
  priorities and policies alone and only changes the affinity. Only the
  watchdog demotes, and only a user RT thread that keeps a housekeeping CPU
  starved past `starvation_act` (see [Watchdog](#watchdog)).
- **It leaves `SCHED_DEADLINE` alone.** Those threads are bound to their root
  domain, so p-usher only logs them.
- **It needs no network to enforce.** The notifiers are best effort: a failing
  relay or a full disk is logged and never delays a scan.

## Watchdog

Affinity enforcement cannot help when the thread on a housekeeping CPU is
exempt (root, `exempt_*`), when the move failed (a cgroup cpuset), when the
thread is `SCHED_DEADLINE`, or when an IRQ thread floods the CPU. The watchdog
looks at the result instead: a housekeeping CPU that no longer runs ordinary
work. It is off by default; `[watchdog] enabled = true` starts it.

**Canaries.** One thread per watched CPU, pinned there, `SCHED_OTHER` at
nice 0 (the class of `ksoftirqd` and the kworkers), waking every
`canary_interval` and stamping the time. `canary_cpus` chooses the watched
CPUs: `"housekeeping"` (the default, H), `"all"`, or a CPU list such as
`"0-3,9"`. On the isolated CPUs an RT thread owns its CPU by design, so a
canary there is for diagnosis only: it reports `starvation` and `recovered`
and its staleness, and nothing is ever acted on for a CPU in A.

**Sentinel.** The daemon's main loop, every `check_interval`:

- a canary stale for `starvation_warn` or longer gives one `starvation`
  event per episode, naming the threads that ran most on that CPU since the
  last check (RT threads first, with policy, priority, owner, CPU share and
  whether they are exempt or kernel threads); back under `starvation_warn`
  gives one `recovered`;
- stale for `starvation_act` or longer, with `demote = true` (the default):
  if the top thread is a user RT thread (not a kernel thread, not exempt) it
  is set to `SCHED_OTHER`, nice 0 (`demoted`). Exempt and kernel threads are
  only named;
- an IRQ thread (`irq/<n>-<name>`) on a housekeeping CPU above
  `irq_warn_percent` of the CPU gives one `irq-flood` event per episode;
  above `irq_act_percent`, with `irq_move = true` (off by default), the IRQ's
  affinity is set to `irq_target` (`irq-moved`). `irq_move` needs
  `irq_target`; IRQ affinity is host-wide and can fight irqbalance or NIC
  tuning.

At most one action per CPU per `cooldown`. A refused action is a `failed`
event. With `mode = "report"` the same events are produced with
`enforced = false` and nothing is changed; an unchanged thread or IRQ is
reported once, as enforce would act on it once. With a single housekeeping
CPU the watchdog says at start that it cannot watch the CPU it runs on.

**Where the events go.** The same notifiers as interventions. Email:
`demoted` to the thread's owner (resolved as for interventions),
`starvation`, `irq-flood` and `irq-moved` to `admin`; `recovered` and
`failed` are not mailed. Mail goes out at most once per `notify_throttle`
per (CPU, kind); the log and the metrics see every event.
The Prometheus textfile adds, once the watchdog runs:

```
p_usher_watchdog_staleness_seconds{cpu}             gauge
p_usher_watchdog_events_total{kind, enforced}       counter
```

### Status file

`/run/p-usher/state.json`, replaced atomically (temp file and rename)
whenever it changes: `mode`, `allowed` and `housekeeping` CPUs, `watched`
(with the watchdog), `staleness` in seconds per CPU, and the last 100 events
(`"type": "intervention"` or `"type": "watchdog"`), oldest first. `p-usher
--once` does not write it.

### Control

With the watchdog, the daemon listens on `/run/p-usher/control.sock`, one
JSON request and one JSON reply per line. The socket is mode 0600 and owned
by the daemon's user; with `[watchdog] control_group = "<group>"` it is 0660
and given to that group. The daemon admits exactly root, its own user and
members of `control_group` (by primary or supplementary group) and drops
anybody else. The same binary is the client:

```
p-usher canary status
p-usher canary start 3            # or housekeeping, all, a list like 3,5-6
p-usher canary stop  housekeeping
```

`start` adds CPUs to the watched set, `stop` removes them and drops their
staleness from the status file and the gauge. Each change is logged with the
caller's uid. Changes are not written back: a restart returns to
`canary_cpus`. A CPU that goes offline loses its canary and gets it back when
it returns, if it is still watched.

## Pairing with stalld

The two tools cover different CPUs. p-usher keeps H free of user RT threads, so
the kernel's own threads always get to run there. stalld watches for starved
tasks, which on a host running p-usher means the isolated CPUs, and gives those
tasks short `SCHED_DEADLINE` boosts. Run both. Exempt stalld if it runs under a
non-root uid (`exempt_comm = ["^stalld$"]`). The watchdog does not cure
starvation; it names the culprit and tells its owner. For production, run
stalld as well.

## Installing

p-usher runs on Linux only. Build it on the target host, which needs Rust
1.91+ and a C compiler for the `email` feature (ring):

```
cargo install p-usher                  # from crates.io, or from a checkout:
cargo build --release                  # binary in target/release/p-usher
```

Install the binary, the config and the unit. The unit's `ReadWritePaths=`
directory must exist, or systemd refuses to start the service:

```
sudo install -m 755 target/release/p-usher /usr/local/bin/   # or ~/.cargo/bin/p-usher
sudo install -m 644 contrib/p-usher.toml /etc/p-usher.toml
sudo install -m 644 contrib/p-usher.service /etc/systemd/system/   # creates /run/p-usher
sudo mkdir -p /var/lib/node_exporter
```

Check that there is an allowed set. If `isolated` is empty, boot with
`isolcpus=` or set `allowed_cpus`:

```
cat /sys/devices/system/cpu/isolated
```

Roll out in report mode first. Set `mode = "report"`, then:

```
sudo p-usher --check                   # read the config and password file, report every refusal
sudo p-usher --once                    # one scan, prints what it would do
sudo systemctl daemon-reload
sudo systemctl enable --now p-usher
journalctl -u p-usher -f
```

When the reports look right, switch to `mode = "enforce"` and restart.

p-usher runs as root, because it needs `CAP_SYS_NICE` to change foreign
threads' affinity. It protects itself with `SCHED_FIFO` priority 95,
`mlockall` and a pin to the first housekeeping CPU. All three are configurable
under `[self]` (`priority = 0`, `mlockall = false`, `pin = false`).

## Testing

### Test suite

```
cargo test                             # parsing, decisions, throttle, adapters
sudo -E env "PATH=$PATH" cargo test --test linux_rt
```

The `linux_rt` tests start a `SCHED_FIFO` thread pinned to a housekeeping CPU
and check that the kernel moved it into A, and start a busy `SCHED_FIFO`
thread (it ends itself after 15 s) beside a canary on the first CPU and check
that the watchdog demoted it to `SCHED_OTHER`. They need Linux,
`CAP_SYS_NICE` and two online CPUs; otherwise they print `SKIPPED: <reason>`
and pass, or fail when `PUSHER_TESTS_STRICT` is set. They only touch their
own threads.

### On a running host

Run these as a **normal user**. Root is exempt, so a test thread owned by root
stays where it is. The user needs an RT limit (`ulimit -r` > 0), for example
`alice - rtprio 90` or `@realtime - rtprio 90` in `/etc/security/limits.d/`, which takes effect at the
next login.

These examples assume CPU 0 is in H and A = 8-15. Use `sleep` or a loop that
sleeps, never a busy loop: if something goes wrong, a busy loop at FIFO
priority hangs the CPU.

```
chrt -f 10 taskset -c 0 sleep 600 &        # move
sleep 2; taskset -cp $!                    # expect: 8

chrt -f 10 taskset -c 0-15 sleep 600 &     # restrict
sleep 2; taskset -cp $!                    # expect: 8-15

journalctl -u p-usher -n 5                 # one line per intervention
cat /var/lib/node_exporter/p_usher.prom    # counters with enforced="true"
pkill -x sleep
```

Check the **affinity** (`taskset -cp`, `Cpus_allowed_list` in
`/proc/<pid>/status`, or `a` in htop), not the current CPU (`ps -o psr`, htop's
`CPU` column). A sleeping thread only migrates when it wakes up, so its current
CPU keeps showing the old value. To see the migration itself, use a thread that
wakes up regularly:

```
chrt -f 10 taskset -c 0 sh -c 'while :; do sleep 0.2; done' &
sleep 2; ps -o pid,cls,rtprio,psr,comm -p $!   # psr: 8
```

In report mode the journal shows `move (report)`, the affinity stays
unchanged, and the metrics carry `enforced="false"`.

## Configuration

See [`contrib/p-usher.toml`](contrib/p-usher.toml). Every key is optional. Keys
that go beyond the example:

```toml
[self]
mlockall = true
pin = true

[email]
starttls = false
username = "p-usher"
password_file = "/etc/p-usher.smtp-password"
functional_users = ["build"]

[email.users]
alice = "alice.smith@example.org"   # wins over the recipient template
```

Replace `/etc/p-usher.toml` by renaming a complete new file over it
(`sudo mv /etc/p-usher.toml.new /etc/p-usher.toml`), never write it in place:
while it is empty, or cut off before `allowed_cpus`, and p-usher's status file
is absent (as when the service is stopped), p-layer may allow a person a
realtime policy or affinity outside `allowed_cpus`, on any CPU on a host without
`isolcpus`, and the thread keeps it.

### Strings from outside

A thread name, a path, a user name, the host name and the text of an error from
a mail relay are not p-usher's own. In the log, in e-mails (subject and body)
and in the metrics file they are shown through the rule of `p-ermit`: control
characters and direction marks become visible text such as `\u{202e}`, a byte
that is not UTF-8 becomes `\x{ff}`, a backslash is doubled, and each is cut to
a bound (thread name 64 characters, names 255, paths 4096, error text 512). A
thread named to break an e-mail header or to rewrite a terminal line shows as
what it is.

### The configuration file is checked

The file is read by `p-ermit`. p-usher runs with privileges, so a config
somebody else could edit would let them steer it. **Refused now, read
before:**

- a file that group or others can write (`chmod 644` or `600` is fine, `664`
  and `666` are refused);
- a file owned by neither root nor the user running p-usher;
- anything that is not a regular file (a directory, a FIFO, a device);
- a file over 1 MiB;
- a file with a byte order mark, or that is not UTF-8.

Also, an error no longer prints the offending line of the file: it says what
is wrong and where (line and column). A missing `/etc/p-usher.toml` is still
fine; a missing file named with `--config` is still an error. The unit and
the install command above (`install -m 644`, root-owned) already satisfy all
of this.

## Building

The `email` feature (on by default) pulls in lettre with rustls. Use
`--no-default-features` for a build without SMTP.

## License

MIT OR Apache-2.0.
