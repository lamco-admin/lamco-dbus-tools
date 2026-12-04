#!/bin/bash
# The how-to "Change a service's state" as run: A private dbus-daemon that can
# start the made-up lamp, a recording beside it, and dbusdo starting the lamp,
# setting its brightness, reading it back, taking its name and broadcasting.
# Argument: The directory of the toolkit's binaries.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
D=$(mktemp -d /var/tmp/drive.XXXXXX)
mkdir -p $D/services
printf '[D-BUS Service]\nName=com.example.Lamp\nExec=/usr/bin/python3 %s/lamp.py\n' "$here" > $D/services/com.example.Lamp.service
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<servicedir>$D/services</servicedir>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/><allow eavesdrop="true"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
dbussee --quiet record --all --no-host --duration 6 --out $D/rec.json &
REC=$!
sleep 1
show dbusdo --out $D/acts.json start com.example.Lamp
show dbusdo set com.example.Lamp /com/example/Lamp com.example.Lamp.Brightness u 7
show dbusdo call com.example.Lamp /com/example/Lamp org.freedesktop.DBus.Properties.Get ss com.example.Lamp Brightness
show dbusdo own com.example.Lamp 1
show dbusdo own --replace com.example.Lamp 1
show dbusdo emit - /com/example/Lamp com.example.Lamp.Flicker u 3
wait $REC
show dbustell names $D/rec.json
show dbustell signals $D/rec.json
kill "$(cat $D/bus.pid)"
rm -rf $D
