#!/bin/bash
# Starts a private bus that allows everything and prints "ADDRESS BUS_PID TOP_PID".
# usage: bus.sh daemon|broker DIR
# For the broker, LAMCO_DBUS_BROKER_DIR may name an unpacked dbus-broker, run
# over /usr/bin with bwrap as the test harness runs it.
set -eu
KIND=$1; DIR=$2
mkdir -p "$DIR"; rm -f "$DIR/bus.sock"
ADDR="unix:path=$DIR/bus.sock"
cat > "$DIR/bus.conf" <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>$ADDR</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
if [ "$KIND" = daemon ]; then
  dbus-daemon --config-file="$DIR/bus.conf" --nofork >/dev/null 2>"$DIR/bus.log" &
  TOP=$!; BUS=$TOP
else
  if [ -n "${LAMCO_DBUS_BROKER_DIR:-}" ]; then
    systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l "$DIR/bus.sock" \
      bwrap --dev-bind / / --overlay-src /usr/bin --tmp-overlay /usr/bin \
      --ro-bind "$LAMCO_DBUS_BROKER_DIR/dbus-broker" /usr/bin/dbus-broker \
      --ro-bind "$LAMCO_DBUS_BROKER_DIR/dbus-broker-launch" /usr/bin/dbus-broker-launch \
      /bin/sh -c "LISTEN_PID=\$\$ exec /usr/bin/dbus-broker-launch --scope user --config-file '$DIR/bus.conf'" \
      >/dev/null 2>"$DIR/bus.log" &
  else
    systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l "$DIR/bus.sock" \
      dbus-broker-launch --scope user --config-file "$DIR/bus.conf" >/dev/null 2>"$DIR/bus.log" &
  fi
  TOP=$!
fi
for _ in $(seq 100); do [ -S "$DIR/bus.sock" ] && break; sleep 0.05; done
# The broker starts when the first client connects, as a child of its launcher.
busctl --address="$ADDR" call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetId >/dev/null
if [ "$KIND" = broker ]; then
  BUS=$(pgrep -x dbus-broker -n)
fi
echo "$ADDR $BUS $TOP"
