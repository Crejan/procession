# Sourced by the hand scripts beside it: what they find themselves, so that the operator types no value. Nothing here
# writes a file; the one thing it asks is a number, where there are several to choose from.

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
