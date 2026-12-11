# Sourced by the hand scripts beside it and by ci/package/mac-values.sh: what they find themselves, so that the operator
# types no value. Nothing here writes a file; the one thing it asks is a number, where there are several to choose from.

# The operator's own values of the build scripts (ci/package/mac-values.sh writes them), and the place that
# doc/mvp-install.md, section 2, keeps the key holder's provisioning profile.
VALUES=${HOME:-}/procession-archives/mac-release.values
KEPT_PROFILE=${HOME:-}/procession-archives/profiles/pledge-holder-release.provisionprofile

# The hang guard of the hand scripts and of their tests, in seconds: the one ceiling on a wait for what a program or the
# person does. It only turns a wait that would never end into a named failure.
HANG_GUARD=120

# hang_wait COMMAND: for the stand-ins of the hand scripts' tests: waits until COMMAND succeeds, for at most the hang
# guard's time. With /bin/sleep: a test may put a clock of its own in the place of `sleep`.
hang_wait() {
  hang_n=0
  until ( eval "$1" ) > /dev/null 2>&1; do
    [ "$hang_n" -lt "$((HANG_GUARD * 10))" ] || return 1
    /bin/sleep 0.1
    hang_n=$((hang_n + 1))
  done
}

# stand_while COMMAND: a stand-in for a program that runs on: stays, running COMMAND again and again, until it fails.
stand_while() { while eval "$1"; do /bin/sleep 0.1; done; }

# kept_value KEY: what VALUES says of KEY; nothing where there is no file or no such line.
kept_value() { if [ -f "$VALUES" ]; then sed -n "s/^$1=//p" "$VALUES" | head -n 1; fi; }

# plain_file PATH: an absolute path of a readable file that is no link.
plain_file() { case "$1" in /*) [ -f "$1" ] && [ ! -L "$1" ] && [ -r "$1" ] ;; *) return 1 ;; esac; }

# kept_holder_profile: PICKED is the key holder's profile that VALUES names, else the one at KEPT_PROFILE. 1: neither is
# there. A line of VALUES that names no file is said on standard error.
kept_holder_profile() {
  PICKED=$(kept_value holder_profile)
  if [ -n "$PICKED" ]; then
    ! plain_file "$PICKED" || return 0
    echo "holder_profile= in $VALUES names no readable file (a link is none): $PICKED" >&2
  fi
  PICKED=$KEPT_PROFILE
  ! plain_file "$PICKED" || return 0
  PICKED=''
  return 1
}

# pick FILE WHAT: PICKED is the one line of FILE. With several, they are listed on standard error and one question asks
# for a number, read from standard input. 1: FILE has no line, or the answer names none of them.
pick() {
  PICKED=''
  count=$(grep -c . "$1")
  [ "$count" != 0 ] || return 1
  if [ "$count" = 1 ]; then PICKED=$(grep . "$1"); return 0; fi
  echo "There are several $2:" >&2
  grep . "$1" | awk '{ print "  " NR ") " $0 }' >&2
  printf 'Type the number of the one to take, then return: ' >&2
  read -r number || return 1
  case "$number" in ''|0*|*[!0-9]*) return 1 ;; esac
  PICKED=$(grep . "$1" | sed -n "${number}p")
  [ -n "$PICKED" ]
}

# developer_identities FILE: of what `security find-identity -v -p codesigning` wrote to FILE, one line for each valid
# Developer ID Application identity: its 40 hex digits, a blank, its name.
developer_identities() {
  awk '!match($0, /"Developer ID Application: [^"]*"$/) { next }
    length($2) == 40 && $2 ~ /^[0-9A-Fa-f]+$/ { print $2 " " substr($0, RSTART + 1, RLENGTH - 2) }' "$1" | sort -u
}

# team_of NAME: the team's ten characters at the end of an identity's name; nothing where there are none.
team_of() { printf '%s\n' "$1" | sed -n 's/.*(\([A-Z0-9]\{10\}\))$/\1/p'; }

# profile_app FILE: the application identifier a provisioning profile is for; nothing where it cannot be read.
profile_app() {
  security cms -D -i "$1" 2> /dev/null | tr -d '\n\t' \
    | sed -n 's/.*application-identifier<\/key> *<string>\([^<]*\)<\/string>.*/\1/p'
}

# downloaded_profiles: for each provisioning profile in the Downloads folder, its application identifier, a blank, its
# path. A second download of the same file is not listed again.
downloaded_profiles() {
  seen=''
  for file in "$HOME"/Downloads/*.provisionprofile; do
    [ -f "$file" ] || continue
    sum=$(cksum < "$file")
    case "$seen" in *"|$sum|"*) continue ;; esac
    seen="$seen|$sum|"
    app=$(profile_app "$file")
    [ -z "$app" ] || printf '%s %s\n' "$app" "$file"
  done
}
