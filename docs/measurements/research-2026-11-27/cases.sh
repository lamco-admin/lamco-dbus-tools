#!/bin/bash
# The same policy files given to dbus-daemon and to dbus-broker, with the same probes.
# usage: cases.sh daemon|broker BIN WORKDIR
KIND=$1; BIN=$2; W=$3; mkdir -p "$W"; cd "$W" || exit 1
SOCK=$W/case.sock; ADDR=unix:path=$SOCK
export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
export DBUS_SESSION_BUS_ADDRESS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}
conf() { # $1 = own rule, $2 = extra rules
cat > case.conf <<XML
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>$ADDR</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    $1
    $2
  </policy>
</busconfig>
XML
}
up() {
  rm -f "$SOCK"
  if [ "$KIND" = daemon ]; then dbus-daemon --config-file=case.conf --nofork > bus.log 2>&1 & BP=$!
  else systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l "$SOCK" dbus-broker-launch --scope user --config-file "$W/case.conf" > bus.log 2>&1 & BP=$!; fi
  sleep 0.7; $BIN svc $ADDR > svc.log 2>&1 & SP=$!; sleep 0.8
}
down() { kill $SP 2>/dev/null; pkill -P $BP 2>/dev/null; kill $BP 2>/dev/null; wait $SP $BP 2>/dev/null; sleep 0.2; }
p() { printf '  %-58s %s\n' "$1" "$(timeout 8 $BIN $2 2>&1 | head -1 | cut -c1-110)"; }
OWNALL='<allow own="*"/>'

echo "== case 0: control, everything allowed"; conf "$OWNALL" ""; up
p "call with interface" "probe $ADDR com.example.Svc com.example.Svc Echo"
p "call without interface" "probe $ADDR com.example.Svc - Echo"; down

echo "== case 1: deny send_interface=com.example.Svc"; conf "$OWNALL" '<deny send_interface="com.example.Svc"/>'; up
p "call with interface" "probe $ADDR com.example.Svc com.example.Svc Echo"
p "call without interface" "probe $ADDR com.example.Svc - Echo"; down

echo "== case 1b: only deny send_destination=com.example.Svc"; conf "$OWNALL" '<deny send_destination="com.example.Svc"/>'; up
p "call Echo to com.example.Svc" "probe $ADDR com.example.Svc com.example.Svc Echo"; down

echo "== case 2: deny send_destination=Svc, then allow send_destination_prefix=com.other send_member=Echo"
conf "$OWNALL" '<deny send_destination="com.example.Svc"/><allow send_destination_prefix="com.other" send_interface="com.example.Svc"/>'; up
p "call Echo to com.example.Svc" "probe $ADDR com.example.Svc com.example.Svc Echo"; head -3 bus.log | cut -c1-200; down

echo "== case 3: deny send_destination=Svc, then allow send_error=com.example.Err"
conf "$OWNALL" '<deny send_destination="com.example.Svc"/><allow send_error="com.example.Err"/>'; up
p "call Echo to com.example.Svc" "probe $ADDR com.example.Svc com.example.Svc Echo"; down

echo "== case 4: allow own=com.example.Svc only"; conf '<allow own="com.example.Svc"/>' ""; up
p "own com.example.Svc.Sub" "own $ADDR com.example.Svc.Sub"
p "own com.example.Other" "own $ADDR com.example.Other"; down

echo "== case 5: policy block for an unknown user holding a deny"
cat > extra.xml <<XML
XML
conf "$OWNALL" '</policy><policy user="no-such-user-xyz"><deny send_destination="com.example.Svc"/></policy><policy context="mandatory"><allow own="*"/>'; up
p "call Echo to com.example.Svc" "probe $ADDR com.example.Svc com.example.Svc Echo"; grep -i -m2 "user\|unknown" bus.log | cut -c1-160; down
rm -f "$SOCK"
