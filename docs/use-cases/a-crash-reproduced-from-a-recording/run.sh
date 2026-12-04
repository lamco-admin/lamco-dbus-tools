#!/bin/bash
# The page as run, on a private dbus-daemon that starts the settings service
# from its file: The application run behind the relay with a recording
# beside it, the crash replayed from the recording, the reproduction kept as
# a chain and as a script, and what the bug report takes from the service.
# Argument: The directory of the toolkit's binaries. Captures go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
D=$(mktemp -d /var/tmp/crash.XXXXXX)
mkdir -p $D/services
printf '[D-BUS Service]\nName=com.example.Settings\nExec=/usr/bin/python3 %s/settings.py\n' "$here" > $D/services/com.example.Settings.service
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<servicedir>$D/services</servicedir>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
cd $O
# The application behind the relay, and a recording of the whole bus beside
# it, its bodies kept as bytes for replay and the bus's counters polled.
dbussee --quiet record --all --no-host --bodies raw --stats 0.5 --duration 4 --out crash.json & R=$!
sleep 0.5
show dbusdo --out relay.json relay --bodies decoded -- python3 $here/app.py
wait $R
show dbustell names crash.json
show dbustell errors crash.json
# The crash again, from the recording: The application's calls sent again
# to the settings service, which the bus starts again.
show dbusdo replay --service com.example.Settings --speed 2 crash.json
# The reproduction as a chain the developers can run, recorded with its
# timing, played at twice the speed, and kept as a script.
show dbusdo --record repro.dbusdo soft retry 2 set com.example.Settings /settings com.example.Settings.Theme s dark pause 0.2 soft call com.example.Settings /settings com.example.Settings.Apply
show cat repro.dbusdo
show dbusdo play repro.dbusdo 2
show dbusdo convert repro.dbusdo repro.dbusdo-script
show cat repro.dbusdo-script
show dbusdo run repro.dbusdo-script
# What the bug report takes from the service: Its interface, started first.
dbusdo --quiet start com.example.Settings
show dbussee --out interface.json introspect com.example.Settings --path /settings --max-objects 10
show dbussee stats --count 2 --every 0.5 --top 3
kill "$(cat $D/bus.pid)"
pkill -f "$here/settings.py"
rm -rf $D
