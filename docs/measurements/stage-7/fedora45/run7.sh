#!/bin/sh
cd /var/tmp/lamco
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
rm -f inv.json rec.json *.out
./dbussee --quiet record --all --no-host --duration 25 --out rec.json &
REC=$!
sleep 1
flatpak run --command=sleep io.lamco.rdp-server 40 > app.out 2>&1 &
APP=$!
sleep 6
./dbussee sandbox list > list.out 2>&1
./dbussee sandbox list --out inv.json > /dev/null 2>&1
./dbussee sandbox show io.lamco.rdp-server > show.out 2>&1
ID=$(ls -t $XDG_RUNTIME_DIR/.flatpak | head -1)
echo "instance $ID" > instance.out
cat $XDG_RUNTIME_DIR/.flatpak/$ID/info >> instance.out 2>&1
timeout 150 ./dbusdo --out probe-inst.json sandbox probe --instance "$ID" > probe-inst.out 2>&1
echo "probe exit $?" >> probe-inst.out
flatpak run --command=/var/tmp/lamco/dbussee --filesystem=/var/tmp/lamco io.lamco.rdp-server sandbox inside > inside.out 2>&1
echo "inside exit $?" >> inside.out
wait $REC
./dbustell sandbox inv.json --traffic rec.json > lens.out 2>&1
./dbustell findings inv.json > findings.out 2>&1
wait $APP
echo done
