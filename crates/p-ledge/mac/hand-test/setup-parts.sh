# Sourced by setup-run.sh and vpn-run.sh, after found.sh: the release and the bundle they find themselves, their pledge
# serve and the command beside it, and the question of a setup, which pledge asks in its window. It uses the script's own
# refuse, say, quote, differ and see, its $HERE, $ROOT, $WORK, $RECORD and $R, and descriptor 3, from which the person's
# answers are read.

GO_ON='Go on to the touch'
DECLINE='Decline'

# -- what a run finds ----------------------------------------------------------------------------------------------------------
# the_release: TAG, where --tag did not name one, is the release tag on the checkout's commit; COMMIT12 is that of TAG.
the_release() {
  git -C "$ROOT" diff --quiet HEAD 2> /dev/null || refuse "tracked files of the checkout are changed (git status): the run is for a commit"
  if [ -z "$TAG" ]; then
    git -C "$ROOT" tag --points-at HEAD --list 'release-*' > "$FOUND/tags" 2> /dev/null
    pick "$FOUND/tags" "release tags on this commit" \
      || refuse "no tag release-* is on this commit, or none was chosen: check out the release whose package is installed"
    TAG=$PICKED
  fi
  case "$TAG" in release-?*) ;; *) refuse "--tag is a tag release-*" ;; esac
  case "$TAG" in *[!A-Za-z0-9._-]*) refuse "--tag may hold letters, digits and . _ - only" ;; esac
  COMMIT12=$(git -C "$ROOT" rev-parse --verify --short=12 "refs/tags/$TAG^{commit}" 2> /dev/null) || refuse "this checkout has no tag $TAG"
}

# fact FILE NAME: of what bundle-facts.pl wrote to FILE, the value of NAME; nothing where the bundle does not have it.
fact() { sed -n "s/^$2 //p" "$1"; }

# bundle_for FILE: "PERSON SITE" of a bundle; fails where FILE is none.
bundle_for() {
  perl "$HERE/bundle-facts.pl" "$1" > "$FOUND/one" 2> /dev/null || return 1
  echo "$(fact "$FOUND/one" person) $(fact "$FOUND/one" site)"
}

# typed_path WHAT: PICKED is the path the person types or drags into the terminal, where the script found no file.
typed_path() {
  printf '%s\nType its full path, or drag the file here, then return: ' "$1" >&2
  read -r PICKED || PICKED=''
  # Terminal puts a backslash before a blank of a dragged file's path, and a blank behind it.
  PICKED=$(printf '%s' "$PICKED" | sed -e 's/\\\(.\)/\1/g' -e 's/ *$//')
  [ -f "$PICKED" ]
}

# the_bundle: BUNDLE_AT, the site bundle in Downloads (or the one --bundle named), and what it says in $FOUND/facts: PERSON,
# SITE, BROKER, VPN and BACKUP (0 or 1).
the_bundle() {
  if [ -z "$BUNDLE_AT" ]; then
    echo "macOS may ask now whether Terminal may access the Downloads folder." >&2
    for file in "$HOME"/Downloads/*.pledge; do
      [ -f "$file" ] && bundle_for "$file" > /dev/null && printf '%s\n' "$file"
    done > "$FOUND/bundles"
    if [ -s "$FOUND/bundles" ]; then
      pick "$FOUND/bundles" "site bundles in Downloads" || refuse "no bundle was chosen"
    else
      typed_path "No site bundle (a file *.pledge) is in Downloads: the file the administrator sent." || refuse "no site bundle"
    fi
    BUNDLE_AT=$PICKED
  fi
  { [ -f "$BUNDLE_AT" ] && [ ! -L "$BUNDLE_AT" ]; } || refuse "$BUNDLE_AT is no file"
  perl "$HERE/bundle-facts.pl" "$BUNDLE_AT" > "$FOUND/facts" || refuse "$BUNDLE_AT cannot be read as a site bundle"
  PERSON=$(fact "$FOUND/facts" person)
  SITE=$(fact "$FOUND/facts" site)
  printf '%s\n' "$PERSON" | grep -qx '[a-z][a-z0-9._-]*' || refuse "the bundle's person is not a name this script takes: $PERSON"
  printf '%s\n' "$SITE" | grep -qx '[a-z0-9][a-z0-9._-]*' || refuse "the bundle's site is not a name this script takes: $SITE"
  BROKER="$(fact "$FOUND/facts" broker) (TLS name $(fact "$FOUND/facts" server_name))"
  VPN=0 BACKUP=0
  [ -z "$(fact "$FOUND/facts" vpn_domain)" ] || VPN=1
  [ -z "$(fact "$FOUND/facts" backup_login)" ] || BACKUP=1
}

# anchors FILE: the fingerprints of the bundle, for the record: the one thing no script can check.
anchors() {
  see "compare with what the administrator published: TLS root $(fact "$1" tls_root)"
  see "compare: approvals CA $(fact "$1" approvals_ca)"
  see "compare: SSH CA $(fact "$1" ssh_ca)"
  [ -z "$(fact "$1" vpn_client_ca)" ] || see "compare: VPN client CA $(fact "$1" vpn_client_ca)"
  [ -z "$(fact "$1" backup_host_key)" ] || see "compare: backup host key $(fact "$1" backup_host_key)"
}

# requested_backup_key FILE: "TYPE BASE64" of the member backup_key of an enrolment request; fails where there is none.
requested_backup_key() {
  perl -MJSON::PP -MMIME::Base64 -e '
    local $/;
    open my $in, "<", $ARGV[0] or exit 1;
    my $doc = eval { decode_json(decode_base64(decode_json(<$in>)->{doc})) } or exit 1;
    my ($type, $blob) = split " ", ($doc->{backup_key} // "");
    defined $blob or exit 1;
    print "$type $blob\n";' "$1" 2> /dev/null
}

# -- pledge serve and what runs beside the script ---------------------------------------------------------------------------
# serve_start LINE: pledge serve in the background, with no terminal to ask at: on a Mac it asks in its window.
serve_start() {
  rm -f "$WORK/serve.rc"
  : > "$WORK/serve.out"
  SHOWN=0
  say "+ $1   (in the background)"
  { ( eval "$1" ) < /dev/null >> "$WORK/serve.out" 2>&1; echo "$?" > "$WORK/serve.rc"; } &
  SERVING=1
}

# serve_show: what pledge serve printed and the record does not have yet.
serve_show() {
  size=$(wc -c < "$WORK/serve.out" | tr -d ' ')
  : > "$WORK/serve.new"
  [ "$size" -le "$SHOWN" ] || tail -c "+$((SHOWN + 1))" "$WORK/serve.out" | head -c "$((size - SHOWN))" > "$WORK/serve.new"
  if [ -s "$WORK/serve.new" ]; then
    say "-- from pledge serve:"
    quote "$WORK/serve.new"
    [ -z "$(tail -c 1 "$WORK/serve.new")" ] || say ""
  fi
  SHOWN=$size
}

# await FILE WORDS SECONDS ENDED: until FILE holds WORDS; not once ENDED is there or the time is up.
await() {
  waited=0
  until grep -qF -- "$2" "$1"; do
    { [ ! -s "$4" ] && [ "$waited" -lt "$3" ]; } || return 1
    sleep 1
    waited=$((waited + 1))
  done
}

# serve_pattern: this run's pledge serve alone, by its state directory; the path is matched as it is written.
serve_pattern() { printf 'serve --state-dir %s/state ' "$(printf '%s' "$R" | sed 's/[.+]/\\&/g')"; }

serve_end() {
  pattern=$(serve_pattern)
  if pgrep -f "$pattern" > /dev/null 2>&1; then
    pkill -f "$pattern"
    waited=0
    while pgrep -f "$pattern" > /dev/null 2>&1; do
      [ "$waited" -lt 10 ] || { pkill -9 -f "$pattern"; break; }
      sleep 1
      waited=$((waited + 1))
    done
  fi
}
serve_stop() {
  [ -n "$R" ] || return 0
  serve_end
  if [ "$SERVING" = 1 ]; then SERVING=0; serve_show; fi
}

# beside IN LINE: runs LINE while the script goes on, with IN as its standard input; ended waits for it. What the command
# printed is in $WORK/beside.out, and, where IN is the terminal, on the terminal as it comes: the person reads the prompt
# for the code there.
beside() {
  rm -f "$WORK/beside.rc"
  : > "$WORK/beside.out"
  if [ "$1" = "$TTY" ]; then
    say "+ $2   (in the background; the terminal is its standard input)"
    { { ( eval "$2" ) < "$1" 2>&1; echo "$?" > "$WORK/beside.rc"; } | tee -a "$RECORD" "$WORK/beside.out"; } &
  else
    say "+ $2   (in the background)"
    { ( eval "$2" ) < "$1" > "$WORK/beside.out" 2>&1; echo "$?" > "$WORK/beside.rc"; } &
  fi
}
# ended SECONDS PATTERN [quiet]: waits for the command beside the script; one that does not end in time, or outlives pledge
# serve, is a difference, and the command that matches PATTERN is ended.
ended() {
  waited=0
  until [ -s "$WORK/beside.rc" ]; do
    if [ "$waited" -ge "$1" ] || [ -s "$WORK/serve.rc" ]; then
      if [ -s "$WORK/serve.rc" ]; then differ "pledge serve ended while the command waited"
      else differ "the command did not end within $1 s"; fi
      pkill -f "$2"
      break
    fi
    sleep 1
    waited=$((waited + 1))
  done
  sleep 1
  cp "$WORK/beside.out" "$WORK/out"
  [ "${3:-}" = quiet ] || quote "$WORK/out"
  RC=$(cat "$WORK/beside.rc" 2> /dev/null || echo 255)
  say "(exit $RC)"
  serve_show
}

# -- the person and the window -------------------------------------------------------------------------------------------------
# drop_typed: takes away what was typed and not yet read, so that it is not taken for the next answer. On what is no
# terminal (the file of a test) it does nothing.
drop_typed() { perl -MPOSIX -e 'tcflush(0, TCIFLUSH)' <&3 2> /dev/null || true; }

# answer: one line typed at the terminal, into ANSWER and the record.
answer() {
  ANSWER=''
  read -r ANSWER <&3 || ANSWER='(no answer)'
  printf 'answered: %s\n' "$ANSWER" >> "$RECORD"
}

# asked_after QUESTION: one thing about what is over already; anything else than y is a difference.
asked_after() {
  printf '%s\n' "$1" >> "$RECORD"
  drop_typed
  printf '%s\nType y if so, otherwise what you saw, then return: ' "$1"
  answer
  [ "$ANSWER" = y ] || differ "$1 -- answered: $ANSWER"
}

# window_of_serve: the process of the dialog program that this run's pledge serve has started, if there is one.
window_of_serve() {
  server=$(pgrep -f "$(serve_pattern)" 2> /dev/null | head -n 1)
  [ -z "$server" ] || pgrep -P "$server" -f pledge-dialog 2> /dev/null | head -n 1
}
window_up() { [ -n "$WINDOW" ] && kill -0 "$WINDOW" 2> /dev/null; }

# await_window SECONDS: WINDOW, once it is there; not once the command beside the script has ended.
await_window() {
  WINDOW='' waited=0
  while [ "$waited" -lt "$1" ] && [ ! -s "$WORK/beside.rc" ]; do
    WINDOW=$(window_of_serve)
    [ -z "$WINDOW" ] || return 0
    sleep 1
    waited=$((waited + 1))
  done
}

# ask_up QUESTION HOW: one thing about the window that is up. The answer counts only if the window was still up when it
# arrived; once it is gone nothing more is asked about it. WRONG: do not go on to the touch.
ask_up() {
  [ "$GONE" = 0 ] || return 0
  if ! window_up; then
    GONE=1 WRONG=1
    differ "the window ended before it was asked about: $1"
    return 0
  fi
  printf '%s\n' "$1" >> "$RECORD"
  drop_typed
  printf '%s\n%s' "$1" "$2"
  answer
  if ! window_up; then GONE=1 WRONG=1; differ "the window ended before the answer: $1 -- answered: $ANSWER"
  elif [ "$ANSWER" != y ]; then WRONG=1; differ "$1 -- answered: $ANSWER"
  fi
}

# setup_question LINE PATTERN BUNDLE TITLE LABELS PROMPT: runs pledge setup (LINE; PATTERN finds its process) for the bundle
# at BUNDLE. It asks for the code here, then pledge serve asks in its window, which pledge itself closes after 60 seconds.
# The script says first what to look at, asks one thing at a time while the window is up, and only then says what to press.
setup_question() {
  say "pledge asks here for the one-time code of the bundle $3, not shown as it is typed: type it, then return."
  say "Then a window named pledge opens. pledge closes it by itself after 60 seconds. Look at:"
  say "  1  its title, in bold: \"$4\""
  say "  2  these labels, in this order, each with its value below it: $5"
  say "  3  two buttons: $GO_ON, and $DECLINE"
  say "Do not click into the window: two questions come here while it is up, and then this script says what to press."
  say "After $GO_ON the Mac asks for your touch or password; that prompt names: $6"
  beside "$TTY" "$1"
  await_window 240
  GONE=0 WRONG=0
  if ! window_up; then
    differ "no window of this run's pledge serve came: the question of the setup was not seen"
  else
    ask_up "Is the title the one at 1?" "Without clicking anywhere, type y and return here, or what the title says.
If nothing appears here as you type, press $DECLINE in the window, click here and press return: "
    ask_up "Are the labels as at 2, each with its value below it?" "Type y if so, otherwise what you see, then return: "
    if ! window_up; then say "the window is gone: there is nothing to press"
    elif [ "$WRONG" = 0 ]; then say "NOW: press $GO_ON in the window, then give your touch or password where the Mac asks."
    else say "NOW: press $DECLINE in the window: nothing is made."
    fi
  fi
  ended 180 "$2" quiet
}
