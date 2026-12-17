#!/bin/sh
# The app bundle of one of the two apps, unsigned, from a built program: package.sh makes the release's with it and the
# hand script the one a person looks at, so that both are laid out alike.
#   sh mac/apps/bundle.sh NAME PROGRAM DIR
# NAME is the app's (pledge or preserve), PROGRAM the built product NAME-app, DIR an existing or new directory: DIR/NAME.app is made,
# with bundle/NAME.plist as its Info.plist, PROGRAM as Contents/MacOS/NAME-app and the icon icon.sh makes from icons/NAME.svg
# as Contents/Resources/NAME.icns (the plist names it as CFBundleIconFile). A DIR/NAME.app that is there is not touched.
# Nothing in the bundle comes from the apps' sources but the program and the icon.
set -u
umask 022
stop() { echo "STOP: bundle.sh: $*" >&2; exit 1; }
[ "$#" = 3 ] || stop "usage: sh mac/apps/bundle.sh NAME PROGRAM DIR"
NAME=$1 PROGRAM=$2 DIR=$3
HERE=$(cd "$(dirname "$0")" && pwd -P) || stop "cannot find its own directory"
case "$NAME" in ''|*[!a-z]*) stop "NAME is an app's name, in small letters" ;; esac
PLIST=$HERE/bundle/$NAME.plist
[ -f "$PLIST" ] || stop "there is no $PLIST: no app of the name $NAME"
[ -f "$PROGRAM" ] || stop "$PROGRAM is no file: the product $NAME-app was not built"
APP=$DIR/$NAME.app
[ ! -e "$APP" ] || stop "$APP is there already"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" || stop "cannot make $APP"
cp "$PLIST" "$APP/Contents/Info.plist" && cp "$PROGRAM" "$APP/Contents/MacOS/$NAME-app" || stop "cannot copy into $APP"
sh "$HERE/icon.sh" "$NAME" "$APP/Contents/Resources/$NAME.icns" || { rm -rf "${APP:?}"; stop "the icon of $NAME.app was not made, and $APP is removed"; }
chmod 755 "$APP" "$APP/Contents" "$APP/Contents/MacOS" "$APP/Contents/MacOS/$NAME-app" "$APP/Contents/Resources" \
  && chmod 644 "$APP/Contents/Info.plist" "$APP/Contents/Resources/$NAME.icns" \
  || stop "cannot set the modes of $APP"
