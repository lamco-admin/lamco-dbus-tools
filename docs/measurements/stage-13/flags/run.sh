#!/bin/bash
# The flags the how-tos show without a run of their own, as run on
# 2026-12-01: A policy probed on one daemon, the busiest connections by
# messages waiting, a service's interfaces from one path and with a limit,
# and drift for one service of a capture of several. Argument: The
# directory of the toolkit's binaries.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
lamp=$here/../drive/lamp.py
export PATH=$B:$PATH
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
cd $here
show dbusdo policy probe --implementation broker --probe "call com.example.Svc - Echo" mine.conf
D=$(mktemp -d /var/tmp/flags.XXXXXX)
mkdir -p $D/services
printf '[D-BUS Service]\nName=com.example.Lamp\nExec=/usr/bin/python3 %s\n' "$lamp" > $D/services/com.example.Lamp.service
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<servicedir>$D/services</servicedir>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
dbusdo --quiet start com.example.Lamp
show dbussee stats --count 1 --top 3
show dbussee introspect com.example.Lamp --path /com/example
show dbussee introspect com.example.Lamp --max-objects 2
dbussee --quiet --out $D/lamp.json introspect com.example.Lamp
show dbustell drift $D/lamp.json $D/lamp.json --service com.example.Lamp
kill "$(cat $D/bus.pid)"
rm -rf $D
