#!/bin/sh
# The flow of setup-run.sh and vpn-run.sh, against stand-ins for pledge, its window and the tools of macOS they call. It
# runs on Linux. It shows nothing of a window, of pledge or of macOS. It shows that the scripts find the release, the
# bundles, the signer's files and the segments themselves, ask about the setup's window while it is up, say to press Decline
# after an answer that is not y, count an answer that comes after the window ended as a difference, ask nothing on the
# terminal of pledge serve, go through to their ends and leave nothing behind. The answers come from a file or a pipe: that
# typed-ahead letters are dropped at a terminal is not shown here.
#   sh crates/p-ledge/mac/hand-test/tests/setup-run-test.sh
set -u
LC_ALL=C
export LC_ALL

HERE=$(cd "$(dirname "$0")" && pwd -P) || exit 2
HAND=$(cd "$HERE/.." && pwd -P) || exit 2
CRATE=$(cd "$HAND/../.." && pwd -P) || exit 2
. "$CRATE/../../ci/hand-test/tests/time-limit.sh" || exit 2
signals_default "$@"
. "$HAND/found.sh" || exit 2
export HANG_GUARD
export STANDIN_HELPERS=$HAND/found.sh
T=$(mktemp -d "${TMPDIR:-/tmp}/setup-run-test.XXXXXX") || exit 2
trap 'pkill -f "$T/stubs/" 2> /dev/null; rm -rf "${T:?}"' EXIT
# A signal ends the test through that trap too, so that its directory does not outlive a test that was interrupted.
trap 'exit 1' HUP INT TERM

FAILS=0
ok() { printf 'ok: %s\n' "$1"; }
bad() { printf 'FAILED: %s\n' "$1"; FAILS=$((FAILS + 1)); }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

REAL_PGREP=$(command -v pgrep) || exit 2

# A checkout the scripts can look at, on a commit with a release tag.
REPO=$T/repo/crates/p-ledge
mkdir -p "$REPO/mac/hand-test" "$REPO/doc" "$T/stubs" || exit 2
for file in setup-run.sh vpn-run.sh found.sh setup-parts.sh bundle-facts.pl chain-pem.pl agent-ask.pl; do cp "$HAND/$file" "$REPO/mac/hand-test/"; done
(
  cd "$T/repo" && git init -q . && git config user.email t@example.org && git config user.name t \
    && git add -A && git commit -q -m one && git tag release-test
) || exit 2
C12=$(git -C "$T/repo" rev-parse --short=12 HEAD)
cp "$HAND/bundle-facts.pl" "$T/stubs/facts.pl"

# -- the stand-ins -------------------------------------------------------------------------------------------------------------
cat > "$T/stubs/pledge" <<'STUB'
#!/bin/sh
S='' D='' words=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --state-dir) S=$2; shift 2 ;;
    --socket-dir) D=$2; shift 2 ;;
    *) words="$words $1"; shift ;;
  esac
done
set -- $words
of() { sed -n "s/^$1 //p" "$S/facts"; }
case "$1" in
  --version) echo "pledge 0.1 (release release-test, built from $(cat "$STUBS/commit"))" ;;
  serve)
    echo "pledge: use these directories with every command: --state-dir $S --socket-dir $D"
    echo "pledge: the keys are held by the key holder built into this release, and a presence check is its prompt."
    mkdir -p "$D"
    rm -f "$D/agent.sock"
    # An agent socket that lists no key and signs nothing; with a file "$STUBS/offers" it lists the key and signs.
    perl "$STUBS/agent.pl" "$D/agent.sock" "$STUBS/offers" "$S/asked" > /dev/null 2>&1 &
    . "$STANDIN_HELPERS"
    hang_wait '[ -S "$D/agent.sock" ]'
    echo "pledge: serving. SSH agent socket: $D/agent.sock"
    open_window() { if [ -e "$STUBS/ask" ]; then rm "$STUBS/ask"; sh "$STUBS/pledge-dialog"; fi; }
    stand_while 'open_window; true' ;;
  setup)
    printf 'One-time code (it is not shown): \n'
    rm -f "$STUBS/chosen"
    : > "$STUBS/ask"
    . "$STANDIN_HELPERS"
    hang_wait '[ -s "$STUBS/chosen" ]' || exit 3
    [ "$(cat "$STUBS/chosen")" = go ] || { echo "pledge: presence denied. Nothing was made"; exit 1; }
    perl "$STUBS/facts.pl" "$2" > "$S/facts" || exit 3
    person=$(of person) site=$(of site) dir=$(dirname "$2")
    # The request, as pledge writes it: the document in base64, with preserve's key where the bundle has a backup. A file
    # "$STUBS/other-key" makes it name another key than the one the holder lists.
    named=AAAAbound
    [ ! -e "$STUBS/other-key" ] || named=AAAAother
    # The signer's files there already are older than this request, and what the signer saves from now on is newer: the
    # times are set, not waited for.
    for f in "$HOME"/Downloads/*.vpn; do [ ! -e "$f" ] || touch -t 200001010000 "$f"; done
    (umask 077; perl -MJSON::PP -MMIME::Base64 -e '
       my %doc = (person => $ARGV[0]);
       $doc{backup_key} = "ecdsa-sha2-nistp256 $ARGV[2]" if $ARGV[1];
       print encode_json({ doc => encode_base64(encode_json(\%doc), "") });' \
       "$person" "$(of backup_login)" "$named" > "$dir/$person-$site.enrolment")
    touch -t 200101010000 "$dir/$person-$site.enrolment"
    case "$dir" in
      */second)
        echo "pledge: the keys of $person are there already, and the request names the four keys there are."
        echo "Send this file to the administrator, who enrols you again: $dir/$person-$site.enrolment"
        echo signer > "$HOME/Downloads/$person-$site (1).vpn" ;;
      *)
        printf 'confirmed SHA256:c presence\nautomatic SHA256:a none\ndelegation SHA256:d presence\nconnection SHA256:o none\n' > "$S/keys"
        [ -z "$(of backup_login)" ] || echo "bound SHA256:b none" >> "$S/keys"
        echo '{}' > "$S/own-keys.json"
        if [ -n "$(of vpn_domain)" ]; then
          mkdir -m 700 "$S/vpn"; (umask 077; echo opaque > "$S/vpn/key.pk8")
          [ ! -e "$STUBS/signer" ] || echo signer > "$HOME/Downloads/$person-$site.vpn"
        fi
        echo "pledge is set up for $person at the site $site."
        echo "Send this file to the administrator: $dir/$person-$site.enrolment"
        echo "    IdentityAgent \"$D/agent.sock\""
        echo "To register pact with Claude Code, run:" ;;
    esac ;;
  status)
    if [ ! -e "$S/keys" ]; then printf 'person: not set\nbroker: not configured\n'; exit 0; fi
    printf 'person: %s\nsite: %s\nbroker: not reached\nkeys:\n' "$(of person)" "$(of site)"
    awk '{ print "  " $1 "  " $2 }' "$S/keys"
    if [ -e "$S/vpn/$(of site).mobileconfig" ]; then
      echo "vpn: $(of site): profile written now: $(of person)@admins.$(of vpn_domain), $(of person)@users.$(of vpn_domain)"
      echo "vpn: renewal at later; the certificate ends later still"
    elif [ -e "$S/vpn/key.pk8" ]; then echo "vpn: no certificate taken yet"
    fi ;;
  keys)
    case "$2" in
      list)
        while read -r purpose print protection; do
          public='ssh x'
          [ "$purpose" != bound ] || public='ecdsa-sha2-nistp256 AAAAbound'
          printf '%-7s %s  %s\n        %s, usable\n' "$purpose" "$print" "$public" "$protection"
        done < "$S/keys"
        printf 'shared  SHA256:other  ssh y\n        none, not-own\n'
        [ ! -e "$S/vpn/key.pk8" ] || echo "vpn     no certificate" ;;
      retire)
        if [ -e "$STUBS/refuse" ]; then echo "pledge: presence denied"; exit 1; fi
        if [ "$3" = vpn ]; then rm -f "$S"/vpn/*; echo "pledge: the VPN key is deleted; the profile is removed in System Settings"
        else grep -v " $3 " "$S/keys" > "$S/keys.new"; mv "$S/keys.new" "$S/keys"; fi ;;
    esac ;;
  history)
    [ ! -e "$S/asked" ] || [ -e "$STUBS/offers" ] \
      || echo "now #4 signing-request refused (only-over-bound-key-service) program=apple:perl sshsig namespace=bound-run-agent-sock"
    while read -r purpose _; do echo "now #1 event key-created $purpose"; done < "$S/keys"
    echo "now #2 event setup"
    [ ! -e "$S/vpn/key.pk8" ] || echo "now #3 event vpn-key-created"
    echo "pledge: the record verified" ;;
  vpn)
    if [ "$2" = profile ]; then : > "$STUBS/trusted"; exit 0; fi
    person=$(of person) site=$(of site) domain=$(of vpn_domain)
    (umask 077; echo profile > "$S/vpn/$site.mobileconfig")
    cp "$STUBS/root.pem" "$S/vpn/tls-root.pem"
    echo "profile: written"
    echo "identity: $person@admins.$domain"
    case "$3" in
      */in2/*) ;;
      *) echo "identity: $person@users.$domain" ;;
    esac
    echo "trusted: no"
    echo "pledge: the profile waits in System Settings"
    : > "$STUBS/installed" ;;
esac
STUB
cat > "$T/stubs/agent.pl" <<'STUB'
use strict;
use IO::Socket::UNIX;
use IO::Select;
use MIME::Base64;
my ($path, $offers, $asked) = @ARGV;
# It ends with the stand-in that started it, however that one was ended: a signal may be ignored here.
my $parent = getppid;
my $listener = IO::Socket::UNIX->new(Local => $path, Listen => 4) or die "$!";
sub string { pack("N", length $_[0]) . $_[0] }
my $waiting = IO::Select->new($listener);
while (getppid == $parent) {
    next unless $waiting->can_read(1);
    my $client = $listener->accept or next;
    while (read($client, my $head, 4) == 4) {
        read($client, my $body, unpack("N", $head));
        my $answer;
        if (ord($body) == 11) {
            $answer = -e $offers ? chr(12) . pack("N", 1) . string(decode_base64("AAAAbound")) . string("c") : chr(12) . pack("N", 0);
        } else {
            open my $mark, ">", $asked;
            $answer = -e $offers ? chr(14) . string("s") : chr(5);
        }
        print $client string($answer);
        $client->flush;
    }
}
STUB
# The window: it ends as soon as the script has said what to press.
cat > "$T/stubs/pledge-dialog" <<'STUB'
. "$STANDIN_HELPERS"
told() {
  said=$(awk '/^\+ .* setup /{ t = "" } /^NOW: press/{ t = $0 } END { print t }' "$HOME"/procession-archives/hand-checks/*.log)
  case "$said" in
    *"press Go on to the touch"*) echo go > "$STUBS/chosen" ;;
    *"press Decline"*) echo decline > "$STUBS/chosen" ;;
    *) return 1 ;;
  esac
}
hang_wait told || echo none > "$STUBS/chosen"
STUB
cat > "$T/stubs/codesign" <<'STUB'
#!/bin/sh
case "$1" in
  --verify) echo "pledge: valid on disk"; echo "pledge: satisfies its Designated Requirement" ;;
  *) printf 'Identifier=de.c-it-work.procession.pledge\nCodeDirectory flags=0x10000(runtime)\nTeamIdentifier=STANDIN\n' ;;
esac
STUB
printf '#!/bin/sh\necho "    program = /usr/local/libexec/pledge/pledge-key-holder.app/Contents/MacOS/pledge-key-holder"\n' > "$T/stubs/launchctl"
cat > "$T/stubs/pgrep" <<STUB
#!/bin/sh
if [ "\$*" = "-fl pledge-key-holder" ]; then echo "1 pledge-key-holder asking"; echo "2 pledge-key-holder automatic"; exit 0; fi
exec $REAL_PGREP "\$@"
STUB
# The waits of a VPN connection are not waited for.
quick_pauses "$T/stubs" '[ "$1" = 20 ] && exit 0' || exit 2
printf '#!/bin/sh\necho 0\n' > "$T/stubs/sw_vers"
cat > "$T/stubs/security" <<'STUB'
#!/bin/sh
case "$1" in
  find-identity)
    echo "  1) 0000000000000000000000000000000000000000 \"another\""
    [ ! -e "$STUBS/installed" ] || echo "  2) 1111111111111111111111111111111111111111 \"this run's\"" ;;
  verify-cert) [ -e "$STUBS/trusted" ] ;;
  # The export of M8 is denied; the person then removes the profile (step 29).
  export) rm -f "$STUBS/installed"; exit 1 ;;
esac
STUB
# What `profiles list` and `ifconfig` print on macOS 27.3 is not known to this test: the lines below are modelled, after the
# form of the tool's manual page and what a Mac showed on 2026-12-22 (the profile is listed, and the tunnel is ipsec0 with an
# address). Other profiles and other interfaces, among them one of another VPN, stand beside them and are to be left alone.
# `scutil` is not here: it lists no service of a profile there, and a run that asked it would not find it.
cat > "$T/stubs/profiles" <<'STUB'
#!/bin/sh
[ "$1" = list ] || exit 2
if [ -e "$STUBS/profiles-fail" ]; then echo "profiles: the list cannot be read"; exit 1; fi
echo "_computerlevel[1] attribute: profileIdentifier: com.example.corp.wifi"
echo "_computerlevel[2] attribute: profileIdentifier: pledge.vpn.laboratory"
if [ -e "$STUBS/installed" ] || [ -e "$STUBS/own-profile" ]; then
  echo "_computerlevel[3] attribute: profileIdentifier: pledge.vpn.lab"
fi
STUB
# The person switches a service on at the second reading and off at the third, once the root is trusted: a tunnel is read
# three times for each dial (none before it, up after the switch, none after the switch off). Before the trust none comes.
cat > "$T/stubs/ifconfig" <<'STUB'
#!/bin/sh
printf 'lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384\n\tinet 127.0.0.1 netmask 0xff000000\n'
printf 'utun3: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1380\n\tinet 10.9.0.2 --> 10.9.0.2 netmask 0xffffffff\n'
[ -e "$STUBS/trusted" ] || exit 0
n=$(($(cat "$STUBS/reads" 2> /dev/null || echo 0) + 1))
echo "$n" > "$STUBS/reads"
[ $((n % 3)) = 2 ] || exit 0
printf 'ipsec0: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1400\n\tinet 192.168.63.13 --> 192.168.63.13 netmask 0xffffffff\n'
STUB
cat > "$T/stubs/plutil" <<'STUB'
#!/bin/sh
[ "$1" != -lint ] || { echo "$2: OK"; exit 0; }
case "$2" in
  PayloadIdentifier) echo pledge.vpn.lab ;;
  PayloadContent.1.IKEv2.LocalIdentifier) echo eva@admins.vpn.lab.example ;;
  PayloadContent.2.IKEv2.LocalIdentifier) echo eva@users.vpn.lab.example ;;
  *SecurityAssociationParameters.DiffieHellmanGroup) echo 31 ;;
  *IKESecurityAssociationParameters.EncryptionAlgorithm) echo AES-256-GCM ;;
  # A classical profile names no post-quantum key exchange: plutil finds nothing there and fails.
  *PostQuantumKeyExchangeMethods*|*AllowPostQuantumKeyExchangeFallback) exit 1 ;;
  *RemoteIdentifier) echo gate.lab.example ;;
  *RemoteAddress) echo vpn.lab.example ;;
  *UUID) echo one-identity ;;
  PayloadContent) echo 2 ;;
esac
STUB
chmod +x "$T/stubs"/*

# fresh: a person's home with nothing of an earlier run.
fresh() {
  rm -rf "$T/home" "$T/tmp"
  rm -f "$T/stubs/ask" "$T/stubs/chosen" "$T/stubs/trusted" "$T/stubs/installed" "$T/stubs/reads" "$T/stubs/signer" "$T/stubs/refuse" "$T/stubs/own-profile" "$T/stubs/profiles-fail"
  mkdir -p "$T/home/Downloads" "$T/tmp"
  echo "$C12" > "$T/stubs/commit"
  awk '/BEGIN CERTIFICATE/,/END CERTIFICATE/' "$CRATE/testdata/tls_root.pem" > "$T/stubs/root.pem" 2> /dev/null
}

# go SCRIPT ANSWERS [ARGS]: runs the scripts' copy with the stand-ins first on PATH; its output in $T/out, status in RC. A run
# that does not end is ended and fails.
go() {
  script=$1 answers=$2
  shift 2
  (
    ulimit -t 60
    ulimit -f 20000
    export PATH="$T/stubs:$PATH" HOME="$T/home" TMPDIR="$T/tmp" STUBS="$T/stubs" SETUP_RUN_TTY="$answers" VPN_RUN_TTY="$answers"
    time_limit "$((2 * HANG_GUARD))" sh "$REPO/mac/hand-test/$script" --any-os --pledge "$T/stubs/pledge" "$@" > "$T/out" 2>&1
  )
  RC=$?
}
record() { cat "$T"/home/procession-archives/hand-checks/*.log 2> /dev/null; }
said() { grep -qF -- "$1" "$T/out"; }
nothing_left() { [ -z "$(find "$T/home/procession-archives/hand-checks" -name '*.state')" ] && [ -z "$(ls "$T/tmp")" ] && ! $REAL_PGREP -f "$T/stubs/pledge serve" > /dev/null; }
show_on_failure() { [ "$FAILS" = "$1" ] || { echo "--- the output of that run:"; tail -n 60 "$T/out"; }; }

for script in setup-run.sh vpn-run.sh; do
  check "$script: the syntax" "sh -n '$HAND/$script'"
done

echo "== setup: every answer y, a bundle with a VPN found in Downloads"
before=$FAILS
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/eva-lab.pledge"
printf 'y\ny\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
check "exit 0" '[ "$RC" = 0 ]'
check "names whom the bundle is for" 'said "The bundle is for eva at the site lab"'
check "says the title before the window" 'said "its title, in bold: \"set up pledge for eva at the site lab: make the keys confirmed, automatic, delegation and connection, and the VPN key\""'
check "says what to press after the questions" 'said "NOW: press Go on to the touch"'
check "four keys retired, each with its prompt named" '[ "$(record | grep -c "the prompt names: retire the key SHA256:")" = 4 ]'
check "the anchors are in the record to compare" 'said "compare with what the administrator published: TLS root CC:D6:"'
check "nothing is left" 'nothing_left'
show_on_failure "$before"

echo "== setup: a bundle with a backup, whose name has a blank"
before=$FAILS
fresh
cp "$CRATE/contrib/noa-lab.pledge" "$T/home/Downloads/noa-lab (1).pledge"
printf 'y\ny\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
check "exit 0" '[ "$RC" = 0 ]'
check "the title and the labels name the backup" 'said "and the VPN key, and preserve'"'"'s backup key\"" && said "VPN client CA, preserve'"'"'s backup key logs in as, backup host key"'
check "five keys retired" '[ "$(record | grep -c "the prompt names: retire the key SHA256:")" = 5 ]'
check "nothing is left" 'nothing_left'
check "the request names the bound key" 'said "mac_backup_key_is_the_enrolled_bound_key: the request names the key of the line \"bound\""'
check "the bound key is not on agent.sock, and the record says why" 'said "bound_key_not_on_agent_sock: not listed, refused, and the record says only-over-bound-key-service"'
show_on_failure "$before"

echo "== setup: a request that names another key than the bound one"
before=$FAILS
fresh
cp "$CRATE/contrib/noa-lab.pledge" "$T/home/Downloads/"
: > "$T/stubs/other-key"
printf 'y\ny\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
rm "$T/stubs/other-key"
check "another key in the request is a difference" '[ "$RC" = 1 ] && said "differs: mac_backup_key_is_the_enrolled_bound_key: the request names"'
check "the keys are retired nevertheless" 'nothing_left'
show_on_failure "$before"

echo "== setup: a pledge that offers preserve's bound key on agent.sock"
before=$FAILS
fresh
cp "$CRATE/contrib/noa-lab.pledge" "$T/home/Downloads/"
: > "$T/stubs/offers"
printf 'y\ny\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
rm "$T/stubs/offers"
check "a pledge that offers the bound key on agent.sock is a difference" '[ "$RC" = 1 ] && said "differs: bound_key_not_on_agent_sock: agent.sock lists the key or signs with it"'
check "the keys are retired nevertheless" 'nothing_left'
show_on_failure "$before"

echo "== setup: a title that is not the one: Decline, nothing is made"
before=$FAILS
fresh
cp "$CRATE/contrib/kim-harbor.pledge" "$T/home/Downloads/"
printf 'another title\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
check "exit 1" '[ "$RC" = 1 ]'
check "the answer is a difference" 'said "differs: Is the title the one at 1? -- answered: another title"'
check "says to press Decline" 'said "NOW: press Decline in the window: nothing is made." && ! said "NOW: press Go on"'
check "stops" 'said "the setup did not go as the bundle says"'
check "nothing is left" 'nothing_left'
show_on_failure "$before"

echo "== setup: the window ends before the answer"
before=$FAILS
fresh
cp "$CRATE/contrib/kim-harbor.pledge" "$T/home/Downloads/"
rm -f "$T/pipe"
mkfifo "$T/pipe" || exit 2
exec 9<> "$T/pipe"
(
  hang_wait 'record | grep -q "^Is the title the one at 1"' 
  window=$(pgrep -f "$T/stubs/pledge-dialog")
  kill $window
  echo none > "$T/stubs/chosen"
  # The answer arrives only once the window is gone.
  hang_wait '! kill -0 $window' 
  echo y >&9
) &
driver=$!
go setup-run.sh "$T/pipe" < /dev/null
wait "$driver"
exec 9>&-
check "exit 1" '[ "$RC" = 1 ]'
check "a late answer is a difference" 'said "differs: the window ended before the answer: Is the title the one at 1? -- answered: y"'
check "nothing more is asked about the window" '! said "Are the labels as at 2"'
check "no button is named for a window that is gone" 'said "there is nothing to press" && ! said "NOW: press"'
check "nothing is left" 'nothing_left'
show_on_failure "$before"

echo "== setup: a key that is not retired stays, and --undo retires it"
before=$FAILS
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/"
: > "$T/stubs/refuse"
printf 'y\ny\ny\n' > "$T/answers"
go setup-run.sh "$T/answers" < /dev/null
check "exit 1, and it says what is still there and how it goes" '[ "$RC" = 1 ] && said "STILL THERE: keys of this run" && said "sh crates/p-ledge/mac/hand-test/setup-run.sh --undo"'
rm "$T/stubs/refuse"
go setup-run.sh /dev/null --undo < /dev/null
check "--undo: exit 0, the keys and the VPN key retired" '[ "$RC" = 0 ] && said "the prompt names: retire the key SHA256:c (it is deleted)" && said "the prompt names: retire the VPN key for the site lab (it is deleted)"'
check "nothing is left" 'nothing_left'
show_on_failure "$before"

echo "== vpn: a whole run, with a second bundle and the signer's files from Downloads"
before=$FAILS
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/eva-lab.pledge"
perl -MJSON::PP -MMIME::Base64 -0e '
  my $e = JSON::PP->new->decode(<>);
  my $d = decode_base64($e->{doc});
  $d =~ s/2bd37a85/3bd37a85/ or die;
  $e->{doc} = encode_base64($d, q());
  print JSON::PP->new->canonical->encode($e), "\n"' "$CRATE/contrib/eva-lab.pledge" > "$T/home/Downloads/eva-lab-second.pledge"
: > "$T/stubs/signer"
{
  printf 'y\ny\ny\n'                                           # step 9: title, labels, the touch came
  printf '\n'                                                  # 11: the signer's file is there
  printf '\ny\nGeneral, Device Management\ny\n'                 # 17: the install, no password, the panes, the services listed
  printf '\nthe connection failed\n'                          # 18: the person switched it on; what System Settings said
  printf 'eva@admins.vpn.lab.example\nadmins-connection\nAES_GCM_16_256 PRF_HMAC_SHA2_256 CURVE_25519\n' # 21
  printf 'eva@users.vpn.lab.example\nusers-connection\nAES_GCM_16_256 PRF_HMAC_SHA2_256 CURVE_25519\n'   # 22
  printf 'y\ny\ny\n'                                           # 23
  printf '\n'                                                  # 24
  printf '\ny\n'                                               # 25: the new profile installed, its one service listed
  printf '\ny\ny\nthe VPN key\n'                               # 28
  printf '\n'                                                  # 29
} > "$T/answers"
# One question: which of the two bundles in Downloads is the first. The names sort the second one first.
echo 2 > "$T/stdin"
go vpn-run.sh "$T/answers" < "$T/stdin"
check "exit 0" '[ "$RC" = 0 ]'
check "asks which bundle is first" 'said "There are several site bundles in Downloads"'
check "takes the segments from the certificate" 'said "the certificate'"'"'s segments: admins and users"'
check "the second setup is asked in the window too" '[ "$(record | grep -c "^NOW: press Go on to the touch")" = 2 ]'
check "the second file, whose name has a blank, is taken" 'said "the signer'"'"'s second file: $T/home/Downloads/eva-lab (1).vpn"'
check "every step ran" 'said "== step 36" && said "every step as expected, or to see"'
check "nothing is left" 'nothing_left'
show_on_failure "$before"

echo "== vpn: a_part_that_needs_the_administrator_can_be_left_owed (no file today at step 11)"
before=$FAILS
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/eva-lab.pledge"
rm -f "$T/stubs/signer"
{
  printf 'y\ny\ny\n'   # step 9
  printf '\n'          # 11: the signer's file would be there
  printf '\n'          # the file asked for: none today
  printf '\n\n\n\n'   # whatever the undo asks
} > "$T/answers"
go vpn-run.sh "$T/answers" < /dev/null
check "a_part_that_needs_the_administrator_can_be_left_owed: no file at step 11 ends the run as a stop" \
  '[ "$RC" = 1 ] && said "STOP: step 11: the administrator has no file to hand over today" && said "NOT DONE (steps): 12" && ! said "== step 12"'
check "a_part_that_needs_the_administrator_can_be_left_owed: nothing was sent and nothing is left" \
  'said "No enrolment file was handed to the administrator: nothing is left at the site." && nothing_left'
show_on_failure "$before"

echo "== vpn: hand_test_never_replaces_the_persons_own_profile (the person's profile of the site is installed already)"
before=$FAILS
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/eva-lab.pledge"
: > "$T/stubs/own-profile"
: > "$T/answers"
go vpn-run.sh "$T/answers" < /dev/null
check "hand_test_never_replaces_the_persons_own_profile: an installed profile of the site stops the run before any setup" \
  '[ "$RC" = 1 ] && said "STOP: remove the profile lab VPN in System Settings first: this run would replace it" && ! said "== step 8"'
check "hand_test_never_replaces_the_persons_own_profile: the person's profile is not asked about nor left to remove, and nothing is left" \
  '! said "Press return once it is removed" && ! said "STILL THERE" && nothing_left'
fresh
cp "$CRATE/contrib/eva-lab.pledge" "$T/home/Downloads/eva-lab.pledge"
: > "$T/stubs/profiles-fail"
go vpn-run.sh "$T/answers" < /dev/null
check "hand_test_never_replaces_the_persons_own_profile: where profiles list cannot be read the run stops too" \
  '[ "$RC" = 1 ] && said "STOP: profiles list cannot be read" && ! said "== step 8" && nothing_left'
show_on_failure "$before"

if [ "$FAILS" = 0 ]; then echo "all as expected"; exit 0; fi
echo "$FAILS failed"
exit 1
