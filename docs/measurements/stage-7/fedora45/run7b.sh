#!/bin/sh
cd /var/tmp/lamco
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
rm -f inv2.json rec2.json *.out2
./dbussee --quiet record --all --no-host --duration 20 --out rec2.json &
REC=$!
sleep 1
flatpak run --command=/var/tmp/lamco/dbusdo --filesystem=/var/tmp/lamco io.lamco.rdp-server soft call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Peer.Ping own io.lamco.rdp-server.Probe 25 > app.out2 2>&1 &
APP=$!
sleep 6
./dbussee sandbox list > list.out2 2>&1
./dbussee sandbox list --out inv2.json > /dev/null 2>&1
./dbussee sandbox show io.lamco.rdp-server > show.out2 2>&1
wait $REC
./dbustell sandbox inv2.json --traffic rec2.json > lens.out2 2>&1
wait $APP
echo done
