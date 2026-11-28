#!/bin/sh
# The first step inside the container, as root: checks the image, makes the build cache ready, brings the checkout to the
# commit as the builder, and writes down what this Linux is.
#   sh /ci/inside/prepare.sh COMMIT RUST_VERSION cached|fresh
# COMMIT is the full commit run.sh read on the Mac; RUST_VERSION is the toolchain it asked the image for. cached: /work is the
# build cache (inside/cache.sh, key /ci/cache-key), and a checkout kept there is moved to the commit by git (move-checkout.sh).
# fresh: /work is a new volume and the commit is cloned (clone-bundle.sh); it stops if anything is there already.
# Every precondition is checked before the first change. Everything it changes is inside the container and on /work.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
. "$HERE/common.sh"
COMMIT=${1:?usage: sh prepare.sh COMMIT RUST_VERSION cached|fresh}
RUST=${2:?usage: sh prepare.sh COMMIT RUST_VERSION cached|fresh}
MODE=${3:?usage: sh prepare.sh COMMIT RUST_VERSION cached|fresh}

# -- preconditions (nothing changed yet) ----------------------------------------------------------------------------
echo "== preconditions"
case "$MODE" in
  cached) say_command "sh /ci/inside/prepare.sh $COMMIT $RUST cached" ;;
  fresh) say_command "sh /ci/inside/prepare.sh $COMMIT $RUST fresh   (once per container: it stops if the checkout is there already)" ;;
  *) stop "the mode is cached or fresh, not: $MODE" ;;
esac
need_root
[ "$(uname -s)" = Linux ] || stop "this is not Linux: $(uname -s)"
# Every tool a later step needs, so that a missing one is said here, once, by name, and not in the middle of a check.
for tool in id stat getent awk sed grep su mktemp install pgrep pkill ps sleep date tr wc tar git hostname cmp find df chown \
  groupadd useradd userdel groupdel usermod ssh ssh-keygen openssl sudo visudo logger flock rsyslogd restic cc node; do
  command -v "$tool" >/dev/null 2>&1 || stop "$tool is not installed in the image (ci/linux/Containerfile names what each package is for)"
done
[ -x /usr/sbin/sshd ] || [ -x /usr/bin/sshd ] || stop "sshd is not installed in the image (p-ledge's login test, PLEDGE_REQUIRE_SSHD, looks for /usr/sbin/sshd or /usr/bin/sshd)"
getent passwd "$BUILDER" >/dev/null || stop "the account $BUILDER does not exist in the image"
BHOME=$(getent passwd "$BUILDER" | awk -F: '{print $6}')
[ -d "$BHOME" ] || stop "the home of $BUILDER ($BHOME) does not exist"
[ -f /ci/head.bundle ] || stop "/ci/head.bundle is not there (run.sh copies it in and unpacks it)"
[ -f /ci/rust-version ] || stop "/ci/rust-version is not there: this image was not built from ci/linux/Containerfile"
BUILT_FOR=$(cat /ci/rust-version)
[ "$BUILT_FOR" = "$RUST" ] || stop "the image was built for Rust $BUILT_FOR and this run asked for $RUST"
OUT1=$(as_builder "rustc --version" 2>&1) || { RC=$?; echo "STOP: rustc does not run for $BUILDER in a login shell"; show_output "$RC" "$OUT1"; exit 2; }
case "$OUT1" in "rustc $RUST "*) ;; *) stop "rustc for $BUILDER is not $RUST: it says: $OUT1" ;; esac
OUT1=$(as_builder "cargo --version && cargo clippy --version" 2>&1) || { RC=$?; echo "STOP: cargo or cargo clippy does not run for $BUILDER in a login shell"; show_output "$RC" "$OUT1"; exit 2; }
[ -d "$WORK" ] || stop "$WORK is not a directory (the work volume is mounted there)"
if [ "$MODE" = fresh ]; then
  exists "$CHECKOUT" && stop "$CHECKOUT exists: this is not a fresh container"
  exists "$CARGO_HOME_DIR" && stop "$CARGO_HOME_DIR exists: this is not a fresh container"
else
  [ -s /ci/cache-key ] || stop "/ci/cache-key is not there (run.sh copies it in for a run with the build cache)"
fi
[ -d "$OUT" ] || stop "$OUT is not a directory"
echo "the image has the tools; rustc for $BUILDER: $(as_builder 'rustc --version' 2>&1)"

# -- the build cache --------------------------------------------------------------------------------------------------------
if [ "$MODE" = cached ]; then
  echo "== the build cache"
  OUT1=$(sh "$HERE/cache.sh" "$WORK" /ci/cache-key 2>&1); RC=$?
  printf '%s\n' "$OUT1"
  [ "$RC" = 0 ] || stop "the build cache could not be made ready (exit code $RC); the output is above"
  # Root's cargo (usher-linux-rt) shares CARGO_HOME, and a root step may leave a file in the checkout: given back to the builder.
  for d in "$CARGO_HOME_DIR" "$TARGET_DIR" "$CHECKOUT"; do
    if exists "$d"; then chown -R "$BUILDER:$BUILDER" "$d" || stop "cannot give $d back to $BUILDER"; fi
  done
else
  echo "FACT cache=none (--fresh: a new volume, deleted at the end)"
fi

# -- the places, with their modes written out -----------------------------------------------------------------------------
echo "== the checkout"
install -d -o "$BUILDER" -g "$BUILDER" -m 0755 "$CARGO_HOME_DIR" "$TARGET_DIR" || stop "cannot make $CARGO_HOME_DIR and $TARGET_DIR"
# Every login shell of the builder (and root's) builds into TARGET_DIR, outside the checkout, so that git clean keeps it.
printf '%s\n' '# written by ci/linux/inside/prepare.sh' "export CARGO_TARGET_DIR=$TARGET_DIR" > /etc/profile.d/ci-target.sh \
  && chmod 0644 /etc/profile.d/ci-target.sh || stop "cannot write /etc/profile.d/ci-target.sh"
# What was unpacked came from the Mac with the Mac's modes: the builder must be able to read the bundle and the scripts.
chmod 0644 /ci/head.bundle && chmod -R u+rwX,go+rX,go-w /ci/inside || stop "cannot set the modes of /ci/head.bundle and /ci/inside"
# The work volume must run programs (cargo's tests are executables under it). Said here, not by a test that cannot start.
PROOF=$CARGO_HOME_DIR/.ci-exec-proof
printf '#!/bin/sh\necho ran\n' > "$PROOF" && chown "$BUILDER:$BUILDER" "$PROOF" && chmod 0755 "$PROOF" || stop "cannot write $PROOF"
OUT1=$(as_builder "'$PROOF'" 2>&1); RC=$?
rm -f "$PROOF"
{ [ "$RC" = 0 ] && [ "$OUT1" = ran ]; } || { echo "STOP: a program under $WORK does not run for $BUILDER (the volume is mounted noexec?)"; show_output "$RC" "$OUT1"; exit 2; }
pass "a program under $WORK runs for $BUILDER"

KEPT=no
if [ "$MODE" = cached ] && [ -d "$CHECKOUT/.git" ]; then
  OUT1=$(as_builder "sh /ci/inside/move-checkout.sh /ci/head.bundle '$CHECKOUT' '$COMMIT'" 2>&1); RC=$?
  printf '%s\n' "$OUT1"
  if [ "$RC" = 0 ]; then
    KEPT=yes
  else
    echo "note: the kept checkout could not be moved to the commit (exit code $RC, output above): it is cloned afresh"
  fi
fi
if [ "$KEPT" = no ]; then
  if exists "$CHECKOUT"; then rm -rf "$CHECKOUT" || stop "cannot remove $CHECKOUT"; fi
  install -d -o "$BUILDER" -g "$BUILDER" -m 0755 "$CHECKOUT" || stop "cannot make $CHECKOUT"
  OUT1=$(as_builder "sh /ci/inside/clone-bundle.sh /ci/head.bundle '$CHECKOUT' '$COMMIT'" 2>&1); RC=$?
  printf '%s\n' "$OUT1"
  [ "$RC" = 0 ] || stop "the clone failed (exit code $RC); its whole output is above"
  echo "FACT checkout=a fresh clone of $COMMIT"
else
  echo "FACT checkout=kept, moved to $COMMIT by git, nothing changed, untracked or ignored"
fi
OWNER=$(stat -c %U "$CHECKOUT" 2>/dev/null)
[ "$OWNER" = "$BUILDER" ] || stop "the checkout belongs to ${OWNER:-nobody known}, not to $BUILDER"
[ -f "$CHECKOUT/Cargo.lock" ] || stop "the checkout has no Cargo.lock"

# -- small things the later steps lean on -------------------------------------------------------------------------------
echo "== the host name and sshd's directory"
HOSTN=$(hostname)
# sudo warns "unable to resolve host" on every call if the host's own name does not resolve; the warning would be in the
# output of every call through the rule. The name is added to /etc/hosts only if it is missing.
if getent hosts "$HOSTN" >/dev/null 2>&1; then
  echo "the host name $HOSTN resolves"
elif printf '127.0.1.1 %s\n' "$HOSTN" >> /etc/hosts 2>/dev/null && getent hosts "$HOSTN" >/dev/null 2>&1; then
  echo "note: the host name $HOSTN did not resolve; added '127.0.1.1 $HOSTN' to /etc/hosts"
else
  echo "note: the host name $HOSTN does not resolve and /etc/hosts could not be changed: sudo will warn on every call"
fi
# sshd wants its privilege separation directory even for a test's own daemon; /run is empty in a fresh container.
install -d -o root -g root -m 0755 /run/sshd || stop "cannot make /run/sshd"

# -- what this Linux is ---------------------------------------------------------------------------------------------------
echo "== facts"
sh "$HERE/facts.sh" | tee "$OUT/facts.txt"
chmod 0644 "$OUT/facts.txt"
pass "prepared: $CHECKOUT at $COMMIT, owned by $BUILDER"
