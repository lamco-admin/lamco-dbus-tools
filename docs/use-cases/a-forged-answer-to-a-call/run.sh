#!/bin/bash
# A call answered by a service that first sends its caller three messages
# carrying the call's serial that aren't the answer (forger.py), on three
# buses: dbus-daemon as installed, dbus-daemon 1.16.4 built from its release
# tarball, and dbus-broker. Each bus is recorded while dbusdo, a libdbus
# 1.16.4 client and a libdbus client as installed call the service, and
# dbustell says what the recording holds. Arguments: The directory of the
# toolkit's binaries, and a meson build of dbus 1.16.4 with its tools
# (-Dtools=true), whose dbus-daemon and dbus-send run on its own libdbus.
set -u
B=${1:?the binaries}
OLD=${2:?a build of dbus 1.16.4}
here=$(cd "$(dirname "$0")" && pwd)
D=$(mktemp -d /var/tmp/a-forged-answer.XXXXXX)
export PATH=$B:$PATH
USER_BUS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}

conf() {
  mkdir -p $D/$1
  cat > $D/$1/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type>$2<auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
}

# The service called three ways on the bus in $BUS, recorded, then what the
# recording holds of it.
calls() {
  python3 $here/forger.py & F=$!
  sleep 1
  dbussee --quiet --address $BUS record --all --no-host --duration 6 --out $D/$1.json & R=$!
  sleep 1
  echo '$ dbusdo call com.example.Forged /forged com.example.Forged.Ask'
  dbusdo --address $BUS call --timeout 2 com.example.Forged /forged com.example.Forged.Ask 2>&1
  echo "(exit $?)"
  echo '$ dbus-send --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask   # libdbus 1.16.4'
  $OLD/tools/dbus-send --bus=$BUS --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask 2>&1
  echo "(exit $?)"
  echo "\$ dbus-send ... the same, libdbus $(dpkg-query -W -f '${Version}' libdbus-1-3 2>/dev/null) as installed"
  dbus-send --bus=$BUS --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask 2>&1
  echo "(exit $?)"
  wait $R
  kill $F
  echo '$ dbustell findings'
  dbustell findings $D/$1.json | awk '/^[^ ]/ { on = /^(BUS|CALL)-/ } on'
}

echo "== dbus-daemon as installed"
conf installed "<listen>unix:path=$D/installed/bus.sock</listen>"
dbus-daemon --version | head -1
dbus-daemon --config-file=$D/installed/bus.conf --fork --print-pid > $D/installed/bus.pid
export BUS=unix:path=$D/installed/bus.sock
calls installed
kill "$(cat $D/installed/bus.pid)"

echo "== dbus-daemon 1.16.4"
conf old "<listen>unix:path=$D/old/bus.sock</listen>"
$OLD/bus/dbus-daemon --version | head -1
$OLD/bus/dbus-daemon --config-file=$D/old/bus.conf --fork --print-pid > $D/old/bus.pid
export BUS=unix:path=$D/old/bus.sock
calls old
kill "$(cat $D/old/bus.pid)"

echo "== dbus-broker"
# Installed, or unpacked where LAMCO_DBUS_BROKER_DIR says, and started as the
# tests start it: Its launcher takes its socket from its parent.
conf broker ""
export DBUS_SESSION_BUS_ADDRESS=$USER_BUS
if [ -n "${LAMCO_DBUS_BROKER_DIR:-}" ]; then
  $LAMCO_DBUS_BROKER_DIR/dbus-broker --version | head -1
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/broker/bus.sock \
    bwrap --dev-bind / / --overlay-src /usr/bin --tmp-overlay /usr/bin \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker /usr/bin/dbus-broker \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker-launch /usr/bin/dbus-broker-launch \
    /bin/sh -c "LISTEN_PID=\$\$ exec /usr/bin/dbus-broker-launch --scope user --config-file '$D/broker/bus.conf'" \
    > $D/broker/bus.log 2>&1 &
else
  dbus-broker --version | head -1
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/broker/bus.sock \
    dbus-broker-launch --scope user --config-file $D/broker/bus.conf > $D/broker/bus.log 2>&1 &
fi
BROKER=$!
sleep 1
export BUS=unix:path=$D/broker/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/broker/bus.sock
calls broker
kill $BROKER 2>/dev/null; wait $BROKER 2>/dev/null
