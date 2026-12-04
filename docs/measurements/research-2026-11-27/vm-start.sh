#!/bin/bash
# Starts a private dbus-broker on its own socket, then the echo service. Prints the broker's pid.
cd /var/tmp/busbench || exit 1
export XDG_RUNTIME_DIR=/run/user/$(id -u)
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
pkill -f "busbench svc" ; pkill -f "systemd-socket-activate -l /var/tmp/busbench" ; sleep 0.5
rm -f bus.sock
nohup systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l /var/tmp/busbench/bus.sock dbus-broker-launch --scope user --config-file /var/tmp/busbench/bus.conf > launch.log 2>&1 &
echo $! > launch.pid
sleep 1
nohup ./busbench svc unix:path=/var/tmp/busbench/bus.sock > svc.log 2>&1 &
echo $! > svc.pid
sleep 2
cat svc.log
LP=$(cat launch.pid)
pgrep -P "$LP" -x dbus-broker > broker.pid || { echo "no private broker"; tail -8 launch.log; exit 1; }
echo "launcher $LP broker $(cat broker.pid)"
ps -o pid,ppid,rss,args -p "$LP" -p "$(cat broker.pid)"
tail -5 launch.log
