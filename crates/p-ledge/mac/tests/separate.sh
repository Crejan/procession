#!/bin/sh
# separate.sh PROGRAM FAKE: the program holds nothing of the fake, the fake nothing of the Secure Enclave, the keychain
# or the presence prompt. Reads both files, starts neither.
program=$1 fake=$2
failed=0

ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; failed=1; }

# has FILE WORD
has() { LC_ALL=C grep -qa -- "$2" "$1"; }

for word in FakeSigner FakeKeychain FakeStep "FAKE: software keys" "listening Unix socket"; do
  if ! has "$fake" "$word"; then fail "the fake has no $word: this check looks for the wrong word"
  elif has "$program" "$word"; then fail "the_program_holds_nothing_of_the_fake: $word"
  else ok "the_program_holds_nothing_of_the_fake: $word"; fi
done
for word in SecItemAdd SecItemCopyMatching LAContext SecureEnclave xpc_connection_set_peer_code_signing_requirement; do
  if ! has "$program" "$word"; then fail "the program has no $word: this check looks for the wrong word"
  elif has "$fake" "$word"; then fail "the_fake_reaches_nothing_real: $word"
  else ok "the_fake_reaches_nothing_real: $word"; fi
done
exit $failed
