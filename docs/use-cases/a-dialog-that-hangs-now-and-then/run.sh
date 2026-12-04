#!/bin/bash
# The page as run, on a private dbus-daemon: dbuskeep keeping the bus, the
# dialog service, and a program asking it three questions, the third of
# which hangs; then the ring of the last minute taken at once, the live
# views, and a long recording ended by a file. Argument: The directory of
# the toolkit's binaries. Captures go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
D=$(mktemp -d /var/tmp/dialog.XXXXXX)
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH BUS=unix:path=$D/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
echo "\$ dbuskeep run --window 120 --held-cap 16 &"
dbuskeep run --window 120 --held-cap 16 & K=$!
sleep 1
python3 $here/dialogs.py & S=$!
sleep 0.5
show dbuskeep status
# The program asks three questions; the third hangs until its 2 s are up.
for q in 1 2 3; do dbusdo --quiet call --timeout 2 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question $q" 2>/dev/null; done
show dbussee --quiet record --service com.example.Dialogs --ring 60 --now --after 0 --out $O/ring.json
show dbustell pending $O/ring.json
show dbustell timing $O/ring.json --top 3
# The live views, while the program asks again.
( sleep 0.5; for q in 4 5 6; do dbusdo --quiet call --timeout 1 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question $q" 2>/dev/null; done ) & ASKER=$!
show dbussee watch --service com.example.Dialogs --bodies decoded --duration 3
wait $ASKER
( sleep 0.5; dbusdo --quiet call --timeout 1 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question 7" 2>/dev/null; dbusdo --quiet call --timeout 3 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question 8" 2>/dev/null; dbusdo --quiet call --timeout 3 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question 9" 2>/dev/null ) & ASKER=$!
show dbussee pending --match "interface='com.example.Dialogs'" --duration 3
wait $ASKER
# A recording left running until something touches a file: Streamed to disk
# as it's taken, up to 8 MiB.
rm -f $D/stop
( sleep 2; touch $D/stop ) & TOUCH=$!
show dbussee --quiet record --all --stream --size-cap 8 --budget 4 --max-messages 100000 --until-file $D/stop --out $O/long.json
wait $TOUCH
show dbustell health $O/long.json
kill $S $K; wait $K 2>/dev/null
kill "$(cat $D/bus.pid)"
rm -rf $D
