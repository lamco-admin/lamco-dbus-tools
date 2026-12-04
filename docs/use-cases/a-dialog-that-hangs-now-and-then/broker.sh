#!/bin/bash
# The page's last section as run: The same dialog service on dbus-broker 37,
# started as the tests start it, with dbuskeep keeping it, and --service
# given to the bus and to the service as the specification reads rules.
# Argument: The directory of the toolkit's binaries; LAMCO_DBUS_BROKER_DIR
# names an unpacked dbus-broker when it isn't installed. Captures go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
mkdir -p $O
D=$(mktemp -d /var/tmp/dialog-broker.XXXXXX)
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
if [ -n "${LAMCO_DBUS_BROKER_DIR:-}" ]; then
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/bus.sock \
    bwrap --dev-bind / / --overlay-src /usr/bin --tmp-overlay /usr/bin \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker /usr/bin/dbus-broker \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker-launch /usr/bin/dbus-broker-launch \
    /bin/sh -c "LISTEN_PID=\$\$ exec /usr/bin/dbus-broker-launch --scope user --config-file '$D/bus.conf'" \
    > $D/bus.log 2>&1 &
else
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/bus.sock \
    dbus-broker-launch --scope user --config-file $D/bus.conf > $D/bus.log 2>&1 &
fi
BROKER=$!
sleep 1
export PATH=$B:$PATH BUS=unix:path=$D/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
dbuskeep run --window 120 > /dev/null & K=$!
sleep 1
python3 $here/dialogs.py & S=$!
sleep 0.5
# Another program's traffic, which has nothing to do with the dialogs.
( sleep 1; for i in 1 2 3; do dbusdo --quiet emit - /clock com.example.Clock.Tick u $i; done
  dbusdo --quiet call --timeout 1 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question 1" ) & OTHER=$!
show dbussee record --service com.example.Dialogs --no-keep --no-host --duration 3 --out $O/broker-bus.json
wait $OTHER
( sleep 1; for i in 4 5 6; do dbusdo --quiet emit - /clock com.example.Clock.Tick u $i; done
  dbusdo --quiet call --timeout 1 com.example.Dialogs /dialogs com.example.Dialogs.Ask s "question 2" ) & OTHER=$!
show dbussee record --service com.example.Dialogs --rules-as-specified --no-host --duration 3 --out $O/broker-specified.json
wait $OTHER
for f in broker-bus broker-specified; do
  echo "\$ dbustell signals $f.json"
  dbustell signals $O/$f.json | grep -E 'Tick|signals in'
done
kill $S $K; wait $K 2>/dev/null
kill $BROKER 2>/dev/null; wait $BROKER 2>/dev/null
rm -rf $D
