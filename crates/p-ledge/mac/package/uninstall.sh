#!/bin/sh
# Takes the package of a release away, as root: sudo sh /usr/local/libexec/pledge/uninstall.sh
# Ends pledge serve and the key holder's two services of the person logged in, removes the three property lists, the key
# holder, the dialog program and the three programs in /usr/local/bin, and makes the system forget the package. It removes
# no key and no state: the keys lie in the keychain under the holder's group, which only this holder reaches, and pledge's
# state lies in the person's own directory. It asks nothing.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
HOLDER=de.c-it-work.procession.pledge.holder
SERVE=de.c-it-work.procession.pledge.serve
LIBEXEC=/usr/local/libexec/pledge
if [ "$(id -u)" != 0 ]; then echo "STOP: this is run as root: sudo sh $0" >&2; exit 2; fi
USER_ID=$(stat -f %u /dev/console 2> /dev/null)
# pledge serve first: it holds the connections to the key holder.
for label in "$SERVE" "$HOLDER.asking" "$HOLDER.automatic"; do
  case "$USER_ID" in ''|0|*[!0-9]*) ;; *) launchctl bootout "gui/$USER_ID/$label" > /dev/null 2>&1 ;; esac
  rm -f "/Library/LaunchAgents/$label.plist" || { echo "STOP: cannot remove the property list of $label" >&2; exit 1; }
done
rm -rf "$LIBEXEC/pledge-key-holder.app" "$LIBEXEC/pledge-dialog" || { echo "STOP: cannot remove the key holder and the dialog" >&2; exit 1; }
rm -f /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve || { echo "STOP: cannot remove the programs" >&2; exit 1; }
# This script is the last of the directory.
rm -f "$LIBEXEC/uninstall.sh"
rmdir "$LIBEXEC" 2> /dev/null
pkgutil --forget de.c-it-work.procession.pkg > /dev/null 2>&1
echo "pledge package: removed. The keys in the keychain and pledge's state directory are untouched."
exit 0
