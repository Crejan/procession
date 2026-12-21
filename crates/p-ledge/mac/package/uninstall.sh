#!/bin/sh
# Takes the package of a release away, as root: sudo sh /usr/local/libexec/pledge/uninstall.sh
# Ends preserve serve, pledge serve and the key holder's two services of the person logged in, removes the four property
# lists, the key holder, the dialog program, the three programs in /usr/local/bin and pledge's app in /Applications (only
# where it is that app, by its identifier; one that is running is not ended), and makes the system forget the package. It removes no key and no state: the keys lie in the keychain under the holder's group, which only this holder
# reaches, and the state of pledge and of preserve (its configuration, ledger and repository password) lies in the person's
# own directories. It asks nothing.
# preserve's snapshot helper goes too: it is ended, every snapshot its record still names is unmounted and removed by its exact
# name (Time Machine's own snapshots are never named there), then its record, its mount directory, its property list and its
# program go, and Full Disk Access of preserve and of the helper is reset. A failure of one of these is said and stops nothing.
# It refuses first, before it changes anything, while another account has a graphical session in which one of the package's agents
# is loaded or one of its programs runs (busy_accounts, the same text as in preinstall): the removal ends only the agents of the
# person in front, and an account in the background would go on running from deleted programs. The refusal names each such account
# and says to log it out; exit code 1. Ending another account's agents from here is not built.
PATH=/usr/bin:/bin:/usr/sbin:/sbin
HOLDER=de.c-it-work.procession.pledge.holder
SERVE=de.c-it-work.procession.pledge.serve
LIBEXEC=/usr/local/libexec/pledge
PRESERVE=de.c-it-work.procession.preserve
PRESERVE_SERVE=$PRESERVE.serve
PRESERVE_HELPER=$PRESERVE.helper
PRESERVE_LIBEXEC=/usr/local/libexec/preserve
RECORD_DIR=/private/var/db/$PRESERVE_HELPER
RUN_DIR=/private/var/run/$PRESERVE_HELPER
if [ "$(id -u)" != 0 ]; then echo "STOP: this is run as root: sudo sh $0" >&2; exit 2; fi
# The accounts other than the one in front that have a graphical session (a loginwindow process) in which one of the
# package's agents is loaded or one of its programs runs: one line each, the short name first. It changes nothing. An account
# without a graphical session has none of the agents loaded; what it runs from a terminal is not asked here.
busy_accounts() {
  front=$(stat -f %u /dev/console 2> /dev/null)
  procs=$(ps -axo uid=,comm= 2> /dev/null)
  dscl . -list /Users UniqueID 2> /dev/null | while read -r name uid; do
    case "$uid" in ''|*[!0-9]*) continue ;; esac
    if [ "$uid" -lt 500 ] || [ "$uid" = "$front" ]; then continue; fi
    printf '%s\n' "$procs" | awk -v u="$uid" '$1 == u && $2 ~ /loginwindow$/ { f = 1 } END { exit !f }' || continue
    loaded=
    for label in "$SERVE" "$HOLDER.asking" "$HOLDER.automatic" "$PRESERVE_SERVE"; do
      if launchctl print "gui/$uid/$label" > /dev/null 2>&1; then loaded="$loaded${loaded:+, }$label"; fi
    done
    running=$(printf '%s\n' "$procs" | awk -v u="$uid" '$1 == u {
      sub(/^ *[0-9]+ +/, "")
      if (($0 ~ "^/usr/local/bin/(pledge|pact|preserve)$" || $0 ~ "^/usr/local/libexec/pledge/" || $0 ~ "^/Applications/(pledge|preserve)[.]app/") && !seen[$0]++) out = out (out == "" ? "" : ", ") $0
    } END { print out }')
    if [ -n "$loaded" ] || [ -n "$running" ]; then echo "$name (agents loaded: ${loaded:-none}; programs running: ${running:-none})"; fi
  done
}
BUSY=$(busy_accounts)
if [ -n "$BUSY" ]; then
  echo "STOP: another account is logged in with the package's agents or programs:" >&2
  echo "$BUSY" | sed 's/^/  /' >&2
  echo "STOP: log each of these accounts out (Apple menu, Log Out, in that account), then run this again: sudo sh $0. Nothing was changed." >&2
  exit 1
fi
USER_ID=$(stat -f %u /dev/console 2> /dev/null)
# preserve serve first, so that no backup of it holds a snapshot or asks for one while they are removed.
case "$USER_ID" in ''|0|*[!0-9]*) ;; *) launchctl bootout "gui/$USER_ID/$PRESERVE.serve" > /dev/null 2>&1 ;; esac
rm -f "/Library/LaunchAgents/$PRESERVE.serve.plist" || { echo "STOP: cannot remove the property list of $PRESERVE.serve" >&2; exit 1; }
launchctl bootout "system/$PRESERVE_HELPER" > /dev/null 2>&1
RECORD=$RECORD_DIR/holds.json
if [ -f "$RECORD" ]; then
  count=$(plutil -extract holds raw -o - "$RECORD" 2> /dev/null)
  case "$count" in ''|*[!0-9]*) count=0; echo "pledge package: the helper's record of snapshots cannot be read: $RECORD stays" ;; esac
  i=0
  while [ "$i" -lt "$count" ]; do
    date=$(plutil -extract "holds.$i.date" raw -o - "$RECORD" 2> /dev/null)
    at=$(plutil -extract "holds.$i.path" raw -o - "$RECORD" 2> /dev/null)
    # Only what the helper itself makes: a date as tmutil writes it, a path under the helper's own mount directory.
    case "$date" in [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]-[0-9][0-9][0-9][0-9][0-9][0-9]) ;; *) date= ;; esac
    case "$at" in "$RUN_DIR"/*/*) case "$at" in *..*) at= ;; esac ;; *) at= ;; esac
    if [ -n "$at" ]; then umount "$at" > /dev/null 2>&1; fi
    if [ -n "$date" ]; then
      if tmutil deletelocalsnapshots "$date" > /dev/null 2>&1; then echo "pledge package: removed the snapshot $date"
      else echo "pledge package: could not remove the snapshot $date"; fi
    fi
    i=$((i + 1))
  done
fi
rm -rf "$RECORD_DIR" "$RUN_DIR" 2> /dev/null
rm -f "/Library/LaunchDaemons/$PRESERVE_HELPER.plist" "$PRESERVE_LIBEXEC/preserve-helper" 2> /dev/null
rmdir "$PRESERVE_LIBEXEC" 2> /dev/null
for identifier in "$PRESERVE" "$PRESERVE_HELPER"; do tccutil reset SystemPolicyAllFiles "$identifier" > /dev/null 2>&1; done
# pledge serve first: it holds the connections to the key holder.
for label in "$SERVE" "$HOLDER.asking" "$HOLDER.automatic"; do
  case "$USER_ID" in ''|0|*[!0-9]*) ;; *) launchctl bootout "gui/$USER_ID/$label" > /dev/null 2>&1 ;; esac
  rm -f "/Library/LaunchAgents/$label.plist" || { echo "STOP: cannot remove the property list of $label" >&2; exit 1; }
done
rm -rf "$LIBEXEC/pledge-key-holder.app" "$LIBEXEC/pledge-dialog" || { echo "STOP: cannot remove the key holder and the dialog" >&2; exit 1; }
rm -f /usr/local/bin/pledge /usr/local/bin/pact /usr/local/bin/preserve || { echo "STOP: cannot remove the programs" >&2; exit 1; }
# The apps (ci/package/package.sh: MAC_APPS). /Applications is not the package's: only a bundle that says it is the app goes.
for app in pledge preserve; do
  bundle=/Applications/$app.app
  [ -e "$bundle" ] || continue
  is=$(plutil -extract CFBundleIdentifier raw -o - "$bundle/Contents/Info.plist" 2> /dev/null)
  if [ "$is" = "de.c-it-work.procession.$app.app" ]; then
    rm -rf "/Applications/$app.app" || { echo "STOP: cannot remove $bundle" >&2; exit 1; }
  else
    echo "pledge package: $bundle stays: it does not say that it is $app's app"
  fi
done
# This script is the last of the directory.
rm -f "$LIBEXEC/uninstall.sh"
rmdir "$LIBEXEC" 2> /dev/null
pkgutil --forget de.c-it-work.procession.pkg > /dev/null 2>&1
echo "pledge package: removed. The keys in the keychain and pledge's state directory are untouched."
exit 0
