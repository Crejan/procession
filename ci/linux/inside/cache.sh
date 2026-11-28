#!/bin/sh
# The build cache on the work volume, made ready before a run builds on it (prepare.sh runs it as root):
#   sh cache.sh WORK KEYFILE
# WORK/KEY is the key the volume was made for; KEYFILE is this run's (run.sh copies it in). No KEY, or another one: WORK is
# emptied and gets KEYFILE as its KEY (cold). The same: warm, and over CI_CACHE_FULL percent used (default 80) the build
# output goes (reset-full). Then everything but the cache is removed; kept are KEY, cargo-home, target, target-root,
# procession and lost+found. In the build output, the files cargo copies straight into debug/ and release/ (the last build of
# that name wins) and tmp/ go too: cargo puts back the ones this commit builds. Prints FACT lines for the result.
# Needs no root and nothing of Linux; tests/run-tests.sh runs it on the Mac.
set -u
WORK=${1:?usage: sh cache.sh WORK KEYFILE}
KEYFILE=${2:?usage: sh cache.sh WORK KEYFILE}
FULL=${CI_CACHE_FULL:-80}
stop() { echo "STOP: $*"; exit 2; }
[ -d "$WORK" ] || stop "$WORK is not a directory (the work volume is mounted there)"
[ -s "$KEYFILE" ] || stop "$KEYFILE is not there or is empty (run.sh copies it in)"

# empty_but NAME...: removes every entry of WORK, dot files included, but those named.
empty_but() {
  for e in "$WORK"/* "$WORK"/.[!.]* "$WORK"/..?*; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    case " $* " in *" ${e##*/} "*) continue ;; esac
    rm -rf "$e" || stop "cannot remove $e"
  done
}
used_percent() { df -P "$WORK" | awk 'NR==2 { sub("%", "", $5); print $5 }'; }

if [ ! -f "$WORK/KEY" ]; then
  STATE=cold WHY="the volume held no key: new, or not made by run.sh"
  empty_but lost+found
elif ! cmp -s "$WORK/KEY" "$KEYFILE"; then
  STATE=cold WHY="the volume was made for another key, and was emptied"
  empty_but lost+found
else
  STATE=warm WHY="made for this key"
  USED=$(used_percent)
  if [ "${USED:-0}" -gt "$FULL" ]; then
    rm -rf "$WORK/target" "$WORK/target-root" || stop "cannot remove the build output"
    STATE=reset-full WHY="made for this key, and $USED % full: the build output was removed"
  fi
fi
{ cp "$KEYFILE" "$WORK/KEY" && chmod 0644 "$WORK/KEY"; } || stop "cannot write $WORK/KEY"
empty_but KEY cargo-home target target-root procession lost+found
for t in "$WORK/target" "$WORK/target-root"; do
  for d in "$t/debug" "$t/release"; do
    [ -d "$d" ] && { find "$d" -maxdepth 1 -type f -exec rm -f {} + || stop "cannot clean $d"; }
  done
  rm -rf "$t/tmp" || stop "cannot remove $t/tmp"
done
echo "FACT cache=$STATE ($WHY)"
echo "FACT cache-used=$(df -P -h "$WORK" | awk 'NR==2 { print $3 " used of " $2 }')"
