#!/bin/sh
# STAND-INS for gh, security, codesign, pkgbuild, pkgutil, xcrun (notarytool, stapler), spctl, xcodebuild, cargo, rustc,
# mktemp, ci/package/package.sh and ci/package/wheel.sh, for tests/run-tests.sh only; the name it is called by says which one it is. They sign
# nothing, build nothing, reach no keychain and no network. THEY PROVE NOTHING ABOUT APPLE'S TOOLS, GITHUB, CARGO OR THE REAL
# package.sh: not their flags, not their output, not their exit codes. They let sign-mac.sh's and build-mac.sh's own flow run:
# its order, its arguments, what it refuses. productsign, curl and xcode-select are here only to be noticed: neither script
# calls them. mktemp makes build-mac.sh's temporary directory in the test's state, not under /tmp, and names it in
# $FAKE_STATE/tmp.
#
# Every call goes to $FAKE_STATE/calls, one line, each argument in brackets; xcodebuild, cargo and package.sh also say in
# $FAKE_STATE/env where they ran and what they were given: tmp is the mode of their TMPDIR if that is the directory mktemp
# made, stdin the number of bytes on their standard input. State: identities-codesigning and identities (what security lists),
# sig.NAME (how codesign signed NAME), pkg (how pkgbuild signed), payload (what it packed), repo/releases/TAG (assets, draft:
# true or false, target), repo/tags (lines: name type sha), repo/objects (lines: object sha type sha).
# What the test can ask for, through the environment:
#   FAKE_FAIL=call           that call fails: codesign-sign, codesign-verify, codesign-display, pkgbuild, check-signature,
#                            submit (with the status Accepted), staple, validate, spctl, gh-create, gh-edit, gh-tags,
#                            gh-releases, xcodebuild, cargo-fetch, cargo-test (a red test), package, maturin (it cannot be
#                            fetched), wheel
#   FAKE_SIG=NAME=VALUE      codesign --display says VALUE there instead (Identifier, TeamIdentifier, Authority, flags)
#   FAKE_NO_STAMP=sig|pkg    the signature shown has no trusted timestamp
#   FAKE_PKG_SIGNER=name     pkgutil names another signer
#   FAKE_NOTARY=status       the notary's status, with exit code 0 (default Accepted)
#   FAKE_SPCTL=source        Gatekeeper's source (default Notarized Developer ID)
#   FAKE_UPLOAD=changed      the package or the archive fetched back from mac-... is not the one uploaded
#   FAKE_LATE_RELEASE=tag    a release of that tag appears while the notary works
#   FAKE_RUSTC=x.y.z         the version rustc says (default 1.97.0)
#   FAKE_BUILT_COMMIT=sha    the commit package.sh's archive is of (default: the HEAD of the directory it runs in)
#   FAKE_BUILT_RELEASE=tag   the release its BUILD-INFO names (default: what --release names; none: no such line)
#   FAKE_PLEDGE=words        what its pledge says for --version (default: that release and commit)
#   FAKE_BUILT=tampered      its pledge was changed after the archive's own digests were taken
set -u
: "${FAKE_STATE:?the test sets FAKE_STATE}"
TOOL=${0##*/}
{ printf '%s' "$TOOL"; for a in "$@"; do printf ' [%s]' "$a"; done; echo; } >> "$FAKE_STATE/calls"
fails() { [ "${FAKE_FAIL:-}" = "$1" ]; }
# after NAME ARGS...: the argument after NAME. has NAME ARGS...: NAME is one of them. last ARGS...
after() { n=$1; shift; while [ "$#" -gt 1 ]; do if [ "$1" = "$n" ]; then printf '%s\n' "$2"; return; fi; shift; done; }
has() { n=$1; shift; for a in "$@"; do [ "$a" = "$n" ] && return 0; done; return 1; }
last() { for a in "$@"; do :; done; printf '%s\n' "$a"; }
unknown() { echo "stand-in: unknown call: $TOOL $*" >&2; exit 64; }
# given WORDS: a line of $FAKE_STATE/env.
given() {
  tmp="not the one mktemp made"
  if [ -n "${TMPDIR:-}" ] && [ "$TMPDIR" = "$(cat "$FAKE_STATE/tmp" 2> /dev/null)" ] && [ -d "$TMPDIR" ]; then tmp=$(stat -f %Lp "$TMPDIR"); fi
  echo "$* pwd=$PWD target=${CARGO_TARGET_DIR:-} developer=${DEVELOPER_DIR:-} locale=${LC_ALL-unset} tmp=$tmp stdin=$(wc -c | tr -d ' ')" >> "$FAKE_STATE/env"
}

case "$TOOL" in
  security)
    case "$*" in
      "find-identity -v -p codesigning") cat "$FAKE_STATE/identities-codesigning" ;;
      "find-identity -v") cat "$FAKE_STATE/identities" ;;
      *) unknown "$@" ;;
    esac ;;

  codesign)
    file=$(last "$@"); sig=$FAKE_STATE/sig.${file##*/}
    if has --sign "$@"; then
      fails codesign-sign && { echo "stand-in: codesign fails"; exit 1; }
      name=$(sed -n "s/.* $(after --sign "$@") \"\(.*\)\"/\1/p" "$FAKE_STATE/identities-codesigning")
      team=${name##*\(}; flags='0x0(none)'
      [ "$(after --options "$@")" = runtime ] && flags='0x10000(runtime)'
      {
        echo "Executable=$file"
        echo "Identifier=$(after --identifier "$@")"
        echo "CodeDirectory v=20500 size=1 flags=$flags hashes=1+1 location=embedded"
        echo "Authority=$name"
        echo "Authority=Developer ID Certification Authority"
        if has --timestamp "$@"; then echo "Timestamp=Nov 30, 2026 at 15:00:00"; else echo "Signed Time=Nov 30, 2026 at 15:00:00"; fi
        echo "TeamIdentifier=${team%\)}"
      } > "$sig"
      echo "# signed as $(after --identifier "$@")" >> "$file"
    elif has --verify "$@"; then
      fails codesign-verify && { echo "stand-in: invalid signature"; exit 1; }
      has --strict "$@" || { echo "stand-in: not strict"; exit 1; }
      [ -f "$sig" ] || { echo "stand-in: not signed at all"; exit 1; }
    elif has --display "$@"; then
      fails codesign-display && exit 1
      v=${FAKE_SIG:-none=}; k=${v%%=*}; v=${v#*=}
      case "$k" in flags) s="s/ flags=[^ ]* / flags=$v /" ;; *) s="s/^$k=.*/$k=$v/" ;; esac
      # The real one writes it to standard error.
      sed "$s" "$sig" | if [ "${FAKE_NO_STAMP:-}" = sig ]; then sed 's/^Timestamp=/Signed Time=/'; else cat; fi >&2
    else unknown "$@"
    fi ;;

  pkgbuild)
    fails pkgbuild && { echo "stand-in: pkgbuild fails"; exit 1; }
    root=$(after --root "$@"); out=$(last "$@")
    ( cd "$root" && find . -exec stat -f '%Lp %N' {} + | LC_ALL=C sort -k 2 ) > "$FAKE_STATE/payload"
    for f in pledge pact preserve; do tail -n 1 "$root/usr/local/bin/$f"; done > "$FAKE_STATE/payload-signed"
    { echo "name=$(after --sign "$@")"; if has --timestamp "$@"; then echo stamp; fi; } > "$FAKE_STATE/pkg"
    { echo "a package"; cat "$root"/usr/local/bin/*; } > "$out" ;;

  pkgutil)
    has --check-signature "$@" || unknown "$@"
    fails check-signature && { echo "   Status: no signature"; exit 1; }
    name=$(sed -n 's/^name=//p' "$FAKE_STATE/pkg")
    echo "Package \"$(last "$@")\":"
    echo "   Status: signed by a developer certificate issued by Apple for distribution"
    if grep -qx stamp "$FAKE_STATE/pkg" && [ "${FAKE_NO_STAMP:-}" != pkg ]; then echo "   Signed with a trusted timestamp on: 2026-11-30 14:00:00 +0000"; fi
    echo "   Certificate Chain:"
    echo "    1. ${FAKE_PKG_SIGNER:-$name}"
    echo "    2. Developer ID Certification Authority" ;;

  xcrun)
    case "${1:-} ${2:-}" in
      "--find notarytool"|"--find stapler") echo "/stand-in/$2" ;;
      "notarytool submit")
        [ -n "${FAKE_LATE_RELEASE:-}" ] && mkdir -p "$FAKE_STATE/repo/releases/$FAKE_LATE_RELEASE"
        # Without --wait there is no status yet.
        has --wait "$@" || { echo '{"id":"11111111-2222-3333-4444-555555555555","message":"uploaded"}'; exit 0; }
        printf '{"id":"11111111-2222-3333-4444-555555555555","message":"Processing complete","status":"%s"}\n' "${FAKE_NOTARY:-Accepted}"
        if fails submit; then exit 1; fi ;;
      "notarytool log") echo '{"issues": [{"message": "stand-in: what the notary found"}]}' ;;
      "stapler staple")
        fails staple && { echo "stand-in: no ticket"; exit 65; }
        echo "ticket" >> "$3" ;;
      "stapler validate")
        fails validate && { echo "stand-in: the ticket is bad"; exit 66; }
        [ "$(tail -n 1 "$3")" = ticket ] || { echo "stand-in: no ticket stapled"; exit 66; } ;;
      *) unknown "$@" ;;
    esac ;;

  spctl)
    fails spctl && { echo "$(last "$@"): rejected" >&2; exit 3; }
    [ "$(after --type "$@")" = install ] || { echo "stand-in: not assessed as a package" >&2; exit 3; }
    echo "$(last "$@"): accepted" >&2
    if has --verbose "$@"; then echo "source=${FAKE_SPCTL:-Notarized Developer ID}" >&2; fi ;;

  xcodebuild)
    [ "$*" = -version ] || unknown "$@"
    echo "xcodebuild developer=${DEVELOPER_DIR:-}" >> "$FAKE_STATE/env"
    fails xcodebuild && { echo "stand-in: xcodebuild cannot answer" >&2; exit 1; }
    echo "Xcode 0.0 (stand-in)"
    echo "Build version STANDIN" ;;

  mktemp)
    [ "$*" = "-d /tmp/pb.XXXXXX" ] || unknown "$@"
    /usr/bin/mktemp -d "$FAKE_STATE/pb.XXXXXX" | tee "$FAKE_STATE/tmp" ;;

  rustc)
    [ "$*" = --version ] || unknown "$@"
    echo "rustc ${FAKE_RUSTC:-1.97.0} (stand-in)" ;;

  cargo)
    given "cargo ${1:-}"
    case "${1:-}" in
      fetch)
        fails cargo-fetch && { echo "stand-in: nothing can be fetched"; exit 101; }
        echo "stand-in: fetched" ;;
      test)
        fails cargo-test && { echo "test result: FAILED. stand-in"; exit 101; }
        echo "test result: ok. stand-in" ;;
      *) unknown "$@" ;;
    esac ;;

  package.sh)
    given package.sh
    fails package && { echo "STOP: stand-in: package.sh stops" >&2; exit 2; }
    out=$(after --out "$@"); release=$(after --release "$@")
    # The clone's HEAD is detached: the file holds the commit.
    commit=${FAKE_BUILT_COMMIT:-$(cat .git/HEAD)}
    case "${FAKE_BUILT_RELEASE:-}" in '') ;; none) release='' ;; *) release=$FAKE_BUILT_RELEASE ;; esac
    short=$(printf '%s\n' "$commit" | cut -c 1-12)
    name=procession-$short-arm64-darwin
    if [ -n "${FAKE_PLEDGE:-}" ]; then says=$FAKE_PLEDGE
    elif [ -n "$release" ]; then says="pledge 0.0.0 (release $release, built from $short)"
    else says="pledge 0.0.0 (no release, built from $short)"
    fi
    work=$out/.work
    mkdir -p "$work/$name/bin" || exit 1
    for p in pledge pact preserve; do
      # shellcheck disable=SC2016
      printf '#!/bin/sh\necho "%s $*" >> "$FAKE_STATE/calls"\necho "%s"\n' "$p" "$says" > "$work/$name/bin/$p"
      chmod 0755 "$work/$name/bin/$p"
    done
    { echo "commit: $commit"; if [ -n "$release" ]; then echo "release: $release"; fi; } > "$work/$name/BUILD-INFO"
    ( cd "$work/$name" && shasum -a 256 BUILD-INFO bin/pact bin/pledge bin/preserve > SHA256SUMS ) || exit 1
    if [ "${FAKE_BUILT:-}" = tampered ]; then echo other >> "$work/$name/bin/pledge"; fi
    ( cd "$work" && tar -czf "$out/$name.tar.gz" "$name" ) || exit 1
    rm -rf "$work"
    ( cd "$out" && shasum -a 256 "$name.tar.gz" > SHA256SUMS ) || exit 1
    echo "stand-in: packaged $name.tar.gz" ;;

  wheel.sh)
    given wheel.sh
    if has --fetch "$@"; then
      fails maturin && { echo "FAIL: stand-in: no maturin" >&2; exit 1; }
      echo "stand-in: fetched maturin"
    else
      fails wheel && { echo "FAIL: stand-in: wheel.sh fails" >&2; exit 1; }
      out=$(after --out "$@")
      commit=${FAKE_BUILT_COMMIT:-$(cat .git/HEAD)}
      wheel=p_ermit-0.1.0+g$(printf '%s\n' "$commit" | cut -c 1-12)-cp312-abi3-macosx_11_0_arm64.whl
      echo "a wheel" > "$out/$wheel" || exit 1
      ( cd "$out" && shasum -a 256 "$wheel" > SHA256SUMS ) || exit 1
      echo "stand-in: made $wheel"
    fi ;;

  gh)
    R=$FAKE_STATE/repo/releases
    case "${1:-} ${2:-}" in
      "api --paginate")
        case "$3" in
          repos/*/releases\?*)
            fails gh-releases && { echo "stand-in: HTTP 502" >&2; exit 1; }
            ls "$R" ;;
          repos/*/git/matching-refs/tags/*)
            fails gh-tags && { echo "stand-in: HTTP 502" >&2; exit 1; }
            # Every tag that begins with it, as the real one.
            p=${3##*/tags/}
            while read -r name type sha; do case "$name" in "$p"*) echo "refs/tags/$name $type $sha" ;; esac; done < "$FAKE_STATE/repo/tags" ;;
          *) unknown "$@" ;;
        esac ;;
      "api repos/"*/git/tags/*) sed -n "s|^object ${2##*/} ||p" "$FAKE_STATE/repo/objects" ;;
      "release download")
        tag=$3; dir=$(after --dir "$@"); pattern=$(after --pattern "$@")
        [ -d "$R/$tag/assets" ] || { echo "stand-in: release not found"; exit 1; }
        if [ -n "$pattern" ]; then cp "$R/$tag/assets/$pattern" "$dir/" || exit 1; else cp "$R/$tag/assets/"* "$dir/" || exit 1; fi
        case "${FAKE_UPLOAD:-} $tag" in
          "changed mac-"*) for f in "$dir"/*.pkg "$dir"/*.tar.gz; do if [ -f "$f" ]; then echo changed >> "$f"; fi; done ;;
        esac ;;
      "release create")
        fails gh-create && { echo "stand-in: the upload fails"; exit 1; }
        tag=$3
        mkdir "$R/$tag" "$R/$tag/assets" || exit 1
        after --target "$@" > "$R/$tag/target"
        if has --draft "$@"; then echo true; else echo false; fi > "$R/$tag/draft"
        shift 3
        while [ "$#" -gt 0 ]; do case "$1" in -*) break ;; *) cp "$1" "$R/$tag/assets/" || exit 1; shift ;; esac; done ;;
      "release edit")
        fails gh-edit && { echo "stand-in: HTTP 422"; exit 1; }
        has --draft=false "$@" || unknown "$@"
        echo false > "$R/$3/draft" ;;
      "release view")
        [ -f "$R/$3/draft" ] || { echo "stand-in: release not found" >&2; exit 1; }
        case "$(after --json "$@")" in
          isDraft,url) echo "$(cat "$R/$3/draft") https://github.example/releases/tag/$3" ;;
          # The assets' names, sorted (the caller's LC_ALL is C).
          isDraft,assets) echo "$(cat "$R/$3/draft") $(cd "$R/$3/assets" && echo *)" ;;
          *) unknown "$@" ;;
        esac ;;
      *) unknown "$@" ;;
    esac ;;

  *) unknown "$@" ;;
esac
