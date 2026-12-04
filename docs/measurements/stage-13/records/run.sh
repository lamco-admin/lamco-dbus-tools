#!/bin/bash
# A capture of each mechanism the measurements didn't already hold, for the
# how-to "Read a capture's records by hand": A private dbus-daemon with the
# made-up lamp of drive/, and this machine's own policy and sandboxes, read
# from files. Argument: The directory of the toolkit's binaries. The captures
# are written beside this script.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
lamp=$here/../drive/lamp.py
D=$(mktemp -d /var/tmp/records.XXXXXX)
mkdir -p $D/services
printf '[D-BUS Service]\nName=com.example.Lamp\nExec=/usr/bin/python3 %s\n' "$lamp" > $D/services/com.example.Lamp.service
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<servicedir>$D/services</servicedir>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
dbusdo --quiet start com.example.Lamp
dbussee --quiet record --all --stats 1 --duration 3 --out $here/stats.json
dbussee --quiet --out $here/introspect.json introspect com.example.Lamp
dbusdo --quiet --out $here/relay.json relay -- busctl --user --no-pager get-property com.example.Lamp /com/example/Lamp com.example.Lamp Brightness
dbussee --quiet --out $here/sandbox.json sandbox list
dbussee --quiet --out $here/audit.json audit collect
kill "$(cat $D/bus.pid)"
rm -rf $D
ls -l $here/*.json | awk '{print $5, $NF}'
