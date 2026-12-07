# Sourced by build-mac.sh and sign-mac.sh, after they set TOP (the checkout), HOME and stop(): the values of a run that
# they find themselves, so that the operator types none. A value given on the command line wins, and is not written down.
#   the release's tag    the one tag release-* on the checked-out commit
#   the repository       the one repository on github.com that a remote of the checkout names
#   the operator's own   the team, the key holder's provisioning profile and the notary profile's name: read from VALUES,
#                        one file in the operator's home, outside every checkout, mode 0600, a line key=value each. A value
#                        it lacks is found (the team of the keychain's Developer ID Application identity; the profile where
#                        doc/mvp-install.md, section 2, keeps it) or asked for, one question each, and written there.
# Each *_value function leaves its value checked, or stops. The team and the notary profile's name are never printed by
# what is here (the team only in the list to choose from, where the keychain has more than one).
. "$TOP/crates/p-ledge/mac/hand-test/found.sh" || stop "cannot read $TOP/crates/p-ledge/mac/hand-test/found.sh"

VALUES=$HOME/procession-archives/mac-release.values
KEPT_PROFILE=$HOME/procession-archives/profiles/pledge-holder-release.provisionprofile

# away DIR: the command that moves DIR to the first free name beside it.
away() {
  n=1
  while [ -e "$1-$n" ] || [ -L "$1-$n" ]; do n=$((n + 1)); done
  echo "mv '$1' '$1-$n'"
}

tag_value() {
  if [ -z "$TAG" ]; then
    head=$(git -C "$TOP" rev-parse --verify --quiet --short=12 HEAD) || stop "the checkout $TOP has no commit"
    tags=$(git -C "$TOP" tag --points-at HEAD --list 'release-*') || stop "git cannot list the tags of $TOP"
    case "$tags" in
      '')
        newest=$(git -C "$TOP" tag --sort=-creatordate --list 'release-*' | head -n 3 | tr '\n' ' ')
        stop "no tag release-* is on the checked-out commit $head of $TOP: check out the release first. The newest release tags of this checkout: ${newest:-none}" ;;
      *"
"*)
        echo "More than one release tag is on the checked-out commit $head. The command for each:" >&2
        for t in $tags; do echo "    sh $0 $t" >&2; done
        stop "more than one tag release-* is on the checked-out commit $head: $(printf '%s\n' "$tags" | tr '\n' ' ')" ;;
    esac
    TAG=$tags
    echo "   release $TAG: the tag on the checked-out commit $head"
  fi
  case "$TAG" in
    *[!A-Za-z0-9._-]*) stop "TAG may hold letters, digits and . _ - only" ;;
    release-?*) ;;
    *) stop "TAG is a tag release-* (what starts $WORKFLOW)" ;;
  esac
  [ "${#TAG}" -le 64 ] || stop "TAG has more than 64 characters: no site could pin it"
}

# github_name URL: OWNER/NAME where URL is a repository on github.com; nothing otherwise. A URL can hold a token before the
# host: it is never printed.
github_name() {
  printf '%s\n' "$1" | sed -n \
    -e 's|^https://github\.com/\(.*\)$|\1|p' \
    -e 's|^https://[^/@]*@github\.com/\(.*\)$|\1|p' \
    -e 's|^git@github\.com:\(.*\)$|\1|p' \
    -e 's|^ssh://git@github\.com/\(.*\)$|\1|p' | sed -e 's|/*$||' -e 's|\.git$||'
}

repo_value() {
  if [ -z "$REPO" ]; then
    repos=$(for r in $(git -C "$TOP" remote); do github_name "$(git -C "$TOP" remote get-url "$r" 2> /dev/null)"; done | sort -u)
    case "$repos" in
      '') stop "no remote of $TOP names a repository on github.com: give the repository with --repo" ;;
      *"
"*) stop "the remotes of $TOP name more than one repository on GitHub: $(printf '%s\n' "$repos" | tr '\n' ' '): give the one that has the release with --repo" ;;
    esac
    REPO=$repos
    echo "   repository $REPO: the checkout's remote on GitHub"
  fi
  case "$REPO" in
    */*/*|/*|*/|-*|*/-*|*[!A-Za-z0-9._/-]*) stop "--repo takes OWNER/NAME" ;;
    */*) ;;
    *) stop "--repo takes OWNER/NAME" ;;
  esac
}

# values_file: a STOP unless VALUES is not there, or is a plain file of mode 0600.
values_file() {
  [ -e "$VALUES" ] || [ -L "$VALUES" ] || return 0
  if [ -L "$VALUES" ] || [ ! -f "$VALUES" ]; then stop "$VALUES is no plain file"; fi
  # macOS may add @ or + after the ten characters.
  case "$(ls -ld "$VALUES")" in
    -rw-------*) ;;
    *) stop "$VALUES is not of mode 0600: chmod 600 '$VALUES', then start again" ;;
  esac
}

# kept_value KEY: what VALUES says of KEY; nothing where there is no file or no such line.
kept_value() { if [ -f "$VALUES" ]; then sed -n "s/^$1=//p" "$VALUES" | head -n 1; fi; }

# keep KEY VALUE: VALUES says it from now on; its other lines stay.
keep() {
  (
    umask 077
    mkdir -p "$HOME/procession-archives" || exit 1
    {
      if [ -f "$VALUES" ]; then grep -v "^$1=" "$VALUES"
      else echo "# The operator's own values for ci/package/build-mac.sh and sign-mac.sh. In no repository."
      fi
      printf '%s=%s\n' "$1" "$2"
    } > "$VALUES.new" && chmod 0600 "$VALUES.new" && mv "$VALUES.new" "$VALUES"
  ) || stop "cannot write $VALUES"
  echo "   $1: written to $VALUES"
}

# ask QUESTION: ANSWER is the line typed.
ask() {
  printf '%s, then return: ' "$1" >&2
  ANSWER=''
  read -r ANSWER || { echo >&2; stop "no answer to: $1"; }
}

# team_value: sets TEAM. The keychain's teams are those of its Developer ID Application identities.
team_value() {
  FROM=--team NEW_VALUE=0
  if [ -z "$TEAM" ]; then
    values_file
    TEAM=$(kept_value team) FROM="team= in $VALUES"
  fi
  if [ -z "$TEAM" ]; then
    NEW_VALUE=1 FROM="your answer"
    teams=$(security find-identity -v -p codesigning 2> /dev/null | developer_identities /dev/stdin | cut -d ' ' -f 2- \
      | while IFS= read -r name; do team_of "$name"; done | sort -u)
    case "$teams" in
      '')
        ask "The keychain has no Developer ID Application identity. Type the team's ten characters"
        TEAM=$ANSWER ;;
      *"
"*)
        mkdir -p "$HOME/procession-archives" && printf '%s\n' "$teams" > "$VALUES.teams" || stop "cannot write $VALUES.teams"
        pick "$VALUES.teams" "teams with a Developer ID Application identity in the keychain" || { echo >&2; rm -f "$VALUES.teams"; stop "no team was chosen"; }
        rm -f "$VALUES.teams"
        TEAM=$PICKED ;;
      *) TEAM=$teams ;;
    esac
  fi
  case "$TEAM" in
    ''|*[!A-Z0-9]*) stop "$FROM takes a team's id: capital letters and digits only" ;;
  esac
  [ "$NEW_VALUE" = 0 ] || keep team "$TEAM"
}

# holder_profile_value: sets HOLDER_PROFILE.
holder_profile_value() {
  FROM=--holder-profile NEW_VALUE=0
  if [ -z "$HOLDER_PROFILE" ]; then
    values_file
    HOLDER_PROFILE=$(kept_value holder_profile) FROM="holder_profile= in $VALUES"
  fi
  if [ -z "$HOLDER_PROFILE" ]; then
    NEW_VALUE=1 FROM="the key holder's profile"
    if [ -f "$KEPT_PROFILE" ]; then
      HOLDER_PROFILE=$KEPT_PROFILE
    else
      ask "No key holder's provisioning profile is at $KEPT_PROFILE (doc/mvp-install.md, section 2). Drag the file here, or type its full path"
      # What Terminal puts in for a dragged file: a backslash before a blank, and a blank at the end.
      HOLDER_PROFILE=$(printf '%s\n' "$ANSWER" | sed -e 's/\\\(.\)/\1/g' -e 's/ *$//')
    fi
  fi
  case "$HOLDER_PROFILE" in
    /*) ;;
    *) stop "$FROM takes an absolute path" ;;
  esac
  [ -f "$HOLDER_PROFILE" ] && [ ! -L "$HOLDER_PROFILE" ] && [ -r "$HOLDER_PROFILE" ] \
    || stop "$FROM is no readable file (a link is none): $HOLDER_PROFILE"
  [ "$NEW_VALUE" = 0 ] || keep holder_profile "$HOLDER_PROFILE"
}

# notary_value: sets PROFILE, the notary profile's name, and PROFILE_FROM, where it was taken from. Nothing lists the
# profiles the keychain holds, so it is asked for.
notary_value() {
  FROM=--profile NEW_VALUE=0
  if [ -z "$PROFILE" ]; then
    values_file
    PROFILE=$(kept_value notary_profile) FROM="notary_profile= in $VALUES"
  fi
  if [ -z "$PROFILE" ]; then
    NEW_VALUE=1 FROM="notary_profile= in $VALUES"
    ask "The name of the notary profile in the keychain (the name given to xcrun notarytool store-credentials)"
    PROFILE=$ANSWER
  fi
  case "$PROFILE" in
    ''|-*|*[[:cntrl:]]*) stop "$FROM takes the name of a notary profile" ;;
  esac
  PROFILE_FROM=$FROM
  [ "$NEW_VALUE" = 0 ] || keep notary_profile "$PROFILE"
}
