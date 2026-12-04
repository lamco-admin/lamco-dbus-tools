#!/bin/sh
# Inside the snap: Make a call its desktop plug allows and calls it doesn't,
# as a desktop application would through libdbus, and with "inside" run the
# toolkit's view. One call is made with busctl too, for comparison.
case "$1" in
inside) exec "$SNAP_REAL_HOME/lamco-probe/dbussee" sandbox inside ;;
esac
call() { echo "-- dbus-send $2 $3"; dbus-send --session --print-reply --dest="$1" "$2" "$3" ${4:+"$4"} ${5:+"$5"} 2>&1; }
echo "== a call the desktop plug allows: the portal's settings version"
call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Properties.Get string:org.freedesktop.portal.Settings string:version
echo "== a call nothing grants: the user's service manager"
call org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.DBus.Peer.Ping
echo "== the secrets service, which needs a plug it doesn't have"
call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.DBus.Peer.Ping
echo "== the same allowed call with busctl"
busctl --user call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Properties Get ss org.freedesktop.portal.Settings version 2>&1
