#!/bin/bash
export XDG_RUNTIME_DIR=/run/user/$(id -u); export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
W=/var/tmp/fl; B=$W/busbench; APP=org.gnome.TextEditor; cd $W
A=$(ls args.*.txt | head -1)
awk 'NR>3 && /^unix:path=/{exit} NR>3{print}' $A > px/grant.txt; echo "session grant replayed:"; cat px/grant.txt
rm -f px/bus.sock px/proxy.sock
systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $W/px/bus.sock dbus-broker-launch --scope user --config-file $W/px/bus.conf > px/bus.log 2>&1 & BP=$!
sleep 0.7; $B svc unix:path=$W/px/bus.sock > px/svc.log 2>&1 & SP=$!; sleep 0.8
xdg-dbus-proxy unix:path=$W/px/bus.sock $W/px/proxy.sock $(tr '\n' ' ' < px/grant.txt) > px/proxy.log 2>&1 & XP=$!; sleep 1
PA=unix:path=$W/px/proxy.sock
for t in "names $PA" "probe $PA com.example.Svc com.example.Svc Echo" "own $PA $APP.Probe" "own $PA com.example.NotMine"; do printf '  %-40s %s\n' "$(echo $t | cut -d' ' -f1,3-)" "$(timeout 8 $B $t 2>&1 | head -2 | tr '\n' ' ' | cut -c1-120)"; done
kill $XP $SP 2>/dev/null; pkill -P $BP; kill $BP 2>/dev/null; wait 2>/dev/null
