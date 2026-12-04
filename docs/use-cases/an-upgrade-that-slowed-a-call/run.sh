#!/bin/bash
# The page as run: The catalog service, version 1 then version 2, each
# recorded during 40 calls on a private dbus-daemon; the two recordings
# compared; then the second made ready for a bug report. Argument: The
# directory of the toolkit's binaries. Everything it writes is in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
D=$(mktemp -d /var/tmp/upgrade.XXXXXX)
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH BUS=unix:path=$D/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
for v in 1 2; do
  VERSION=$v python3 $here/catalog.py & S=$!
  sleep 1
  # Version 2's bodies are kept as their bytes, which export needs.
  bodies=decoded; [ $v = 2 ] && bodies=raw
  dbussee --quiet record --all --no-host --bodies $bodies --max-messages 5000 --duration 4 --out $O/v$v.json & R=$!
  sleep 0.5
  show dbusdo --quiet call --repeat 40 --interval 0.02 --timeout 2 --no-auto-start com.example.Catalog /catalog com.example.Catalog.Find s "Middlemarch"
  wait $R
  kill $S; sleep 0.5
done
cd $O
show dbustell compare v1.json v2.json --timing --junit compare.xml
show grep -c '<failure' compare.xml
show dbustell scrub v2.json --out v2-scrubbed.json
show dbustell bundle v2-scrubbed.json --out bundle
show ls bundle
# For a look in Wireshark here: The recording as it was, bodies and all.
# Scrubbing takes the bodies out, so a scrubbed capture can't be exported
# whole.
show dbustell export v2.json --out v2.pcapng
show dbustell export v2-scrubbed.json --out v2-scrubbed.pcapng
show dbustell import v2.pcapng --bodies decoded --out v2-imported.json
show dbustell timing v2-imported.json --top 3
kill "$(cat $D/bus.pid)"
rm -rf $D
