#!/bin/bash
# The tutorials "Your first recording" and "Driving a service" run again on
# the final build, step by step as written, on Fedora 45 as the test
# user with GNOME logged in. Two notifications appear on the screen; nothing
# else changes. Argument: The directory of the static binaries.
set -u
B=${1:?the binaries}
D=$(mktemp -d /var/tmp/tutorials.XXXXXX)
cd $D
export PATH=$B:$PATH XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
N=org.freedesktop.Notifications P=/org/freedesktop/Notifications

echo "==== Your first recording"
echo "== 2"
show dbussee bus
dbussee names > names.txt; echo "(names exit $?)"; head -1 names.txt; grep "^$N " names.txt
echo "== 3"
dbussee record --service $N --duration 15 --out notify.json > rec3.txt 2>&1 & R=$!
sleep 2; show notify-send "Hello" "from my first recording"; wait $R; echo "(record exit $?)"; cat rec3.txt
echo "== 4"
show dbustell health notify.json
jq -c '.records[] | select(.mechanism_id == "bus-messages") | .payload.map
       | map({(.[0]): .[1]}) | add | {type: .type.map[1][1].str?, sender: .sender.str?,
         destination: .destination.str?, member: .member.str?}' notify.json
echo "text in the file without --bodies decoded: $(grep -c 'from my first recording' notify.json)"
dbussee --quiet record --service $N --bodies decoded --duration 6 --out decoded.json & R=$!
sleep 2; notify-send "Hello" "from my first recording"; wait $R
echo "text in the file with --bodies decoded: $(grep -c 'from my first recording' decoded.json)"
echo "== 5"
( sleep 2; notify-send "Watched" "live" ) & timeout -s INT 5 dbussee watch --service $N; echo "(watch exit $?)"
echo "== 6"
dbussee record --all --ring 60 --on-error --duration 0 --out caught.json > rec6.txt 2>&1 & R=$!
sleep 3
show busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s no.such.name
wait $R; echo "(record exit $?)"; cat rec6.txt
jq -c '.records[-1] | {mechanism_id, member, payload}' caught.json | cut -c1-400

echo "==== Driving a service"
echo "== 2"
show dbusdo call $N $P $N.GetServerInformation
echo "== 3"
show dbusdo --out acts.json call --repeat 200 $N $P $N.GetServerInformation
echo "== 4"
dbussee --quiet record --service $N --duration 10 --out rec.json & R=$!
sleep 2; dbusdo --out acts.json call --repeat 200 $N $P $N.GetServerInformation > /dev/null; wait $R
show dbustell timing rec.json --caller acts.json
echo "== 5"
dbussee --quiet record --service $N --bodies raw --duration 10 --out raw.json & R=$!
sleep 2; show dbusdo call --repeat 5 $N $P $N.GetCapabilities; wait $R
show dbusdo replay raw.json
echo "== 6"
show dbusdo --out relayed.json relay notify-send "Relayed" "This went through the relay"
show dbustell timing relayed.json
cd /; rm -rf $D
