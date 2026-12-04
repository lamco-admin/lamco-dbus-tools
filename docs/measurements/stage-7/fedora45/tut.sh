#!/bin/sh
cd /var/tmp/lamco
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus PATH=/var/tmp/lamco:$PATH
N="org.freedesktop.Notifications /org/freedesktop/Notifications"
echo "== 2"; dbusdo call $N org.freedesktop.Notifications.GetServerInformation
echo "== 3"; dbusdo --out acts.json call --repeat 200 $N org.freedesktop.Notifications.GetServerInformation
echo "== 4"; dbussee --quiet record --service org.freedesktop.Notifications --duration 6 --out trec.json & R=$!; sleep 1
dbusdo --quiet --out acts.json call --repeat 200 $N org.freedesktop.Notifications.GetServerInformation; wait $R
dbustell timing trec.json --caller acts.json
echo "== 5"; dbussee --quiet record --service org.freedesktop.Notifications --bodies raw --duration 5 --out raw.json & R=$!; sleep 1
dbusdo --quiet call --repeat 5 $N org.freedesktop.Notifications.GetCapabilities; wait $R
dbusdo replay raw.json
echo "== 6"; dbusdo --out relayed.json relay notify-send "Relayed" "This went through the relay" 2>&1 | cut -c1-160
dbustell timing relayed.json | tail -4
