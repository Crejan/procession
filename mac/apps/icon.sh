#!/bin/sh
# The icon of one of the two apps, as the .icns the bundle holds, made on the Mac from the vector source with the system's own
# tools (swift draws, iconutil packs): bundle.sh calls it, so package.sh and the hand script lay the apps out alike.
#   sh mac/apps/icon.sh NAME ICNS
# NAME is the app's (pledge or preserve): its source is icons/NAME.svg beside this script. ICNS is the file to make, which is
# not there yet. Needs swift and iconutil, so a Mac with Xcode or the Command Line Tools; the guest has neither, and what only
# the Mac shows is in mac/apps/README.md.
set -u
umask 022
stop() { echo "STOP: icon.sh: $*" >&2; exit 1; }
[ "$#" = 2 ] || stop "usage: sh mac/apps/icon.sh NAME ICNS"
NAME=$1 ICNS=$2
HERE=$(cd "$(dirname "$0")" && pwd -P) || stop "cannot find its own directory"
case "$NAME" in ''|*[!a-z]*) stop "NAME is an app's name, in small letters" ;; esac
SVG=$HERE/icons/$NAME.svg
[ -f "$SVG" ] || stop "there is no $SVG: no icon for an app of the name $NAME"
[ ! -e "$ICNS" ] || stop "$ICNS is there already"
command -v swift > /dev/null 2>&1 || stop "swift is not there: the icon is drawn with it (Xcode or its Command Line Tools)"
command -v iconutil > /dev/null 2>&1 || stop "iconutil is not there: it makes the .icns (macOS has it)"
TMP=$(mktemp -d "${TMPDIR:-/tmp}/icon.XXXXXX") || stop "cannot make a temporary directory"
SET=$TMP/$NAME.iconset
mkdir "$SET" || stop "cannot make $SET"
if ! swift "$HERE/icons/render.swift" "$SVG" "$SET" > "$TMP/swift.log" 2>&1; then
  cat "$TMP/swift.log" >&2
  rm -rf "${TMP:?}"
  stop "swift did not draw $SVG"
fi
for f in 16x16 16x16@2x 32x32 32x32@2x 128x128 128x128@2x 256x256 256x256@2x 512x512 512x512@2x; do
  if [ ! -s "$SET/icon_$f.png" ]; then rm -rf "${TMP:?}"; stop "swift drew no icon_$f.png from $SVG"; fi
done
if ! iconutil -c icns -o "$ICNS" "$SET" > "$TMP/iconutil.log" 2>&1; then
  cat "$TMP/iconutil.log" >&2
  rm -rf "${TMP:?}"
  stop "iconutil did not make $ICNS"
fi
rm -rf "${TMP:?}"
[ -s "$ICNS" ] || stop "iconutil made no $ICNS"
