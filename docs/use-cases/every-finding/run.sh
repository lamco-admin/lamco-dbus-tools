#!/bin/bash
# Every finding the catalog names, made to happen where it can be: On private
# buses with made-up programs (actors.py), from crafted interface
# descriptions (old.xml, new.xml) and a crafted policy tree, and through the
# older proxies built from their tags. Each section prints the findings it made, as
# dbustell prints them. Arguments: The directory of the toolkit's binaries,
# and a directory of xdg-dbus-proxy 0.1.6 for the proxy's flaws.
set -u
B=${1:?the binaries}
OLD_PROXY=${2:-}
here=$(cd "$(dirname "$0")" && pwd)
D=$(mktemp -d /var/tmp/every-finding.XXXXXX)
export PATH=$B:$PATH
# The user's own session bus, which dbus-broker's launcher reaches the
# service manager through; the private buses below take the variable over.
USER_BUS=${DBUS_SESSION_BUS_ADDRESS:-unix:path=$XDG_RUNTIME_DIR/bus}
# The findings of a capture whose ids match $2, each with its indented lines.
lines() { dbustell findings "$1" | awk -v want="^($2) " '/^[^ ]/ { on = ($0 ~ want) } on'; }

# A private bus: dbus-daemon, or another program given as $2, with extra
# policy rules as $3 and other configuration, such as limits, as $4.
bus() {
  local name=$1 program=${2:-dbus-daemon} rules=${3:-} extra=${4:-}
  mkdir -p $D/$name
  cat > $D/$name/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/$name/bus.sock</listen><auth>EXTERNAL</auth>$extra
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/><allow eavesdrop="true"/>$rules</policy></busconfig>
CONF
  $program --config-file=$D/$name/bus.conf --fork --print-pid > $D/$name/bus.pid
  export BUS=unix:path=$D/$name/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/$name/bus.sock
}
stop_bus() { kill "$(cat $D/$1/bus.pid)" 2>/dev/null; }

echo "== BUS-001: No bus answered"
dbussee --quiet --address unix:path=$D/nothing-here --out $D/nobus.json observe
lines $D/nobus.json BUS-001

echo "== BUS-002: A bus run by a program this build doesn't know"
cp "$(command -v dbus-daemon)" $D/a-bus
bus other $D/a-bus
dbussee --quiet --out $D/other.json observe
lines $D/other.json BUS-002
stop_bus other

echo "== NAME-001: A bus that won't say who is behind a connection"
# The rule refuses everyone the bus's credentials of a connection, the bus's
# own among them, so BUS-002 comes too.
bus nocreds dbus-daemon '<deny send_destination="org.freedesktop.DBus" send_interface="org.freedesktop.DBus" send_member="GetConnectionCredentials"/>'
python3 $here/actors.py queue & Q=$!
sleep 1
dbussee --quiet --out $D/nocreds.json observe
lines $D/nocreds.json 'NAME-001|BUS-002'
kill $Q; stop_bus nocreds

echo "== NAME-002: Connections waiting for a name"
bus queue
python3 $here/actors.py queue & Q=$!
sleep 1
dbussee --quiet --out $D/queue.json observe
lines $D/queue.json NAME-002
kill $Q; stop_bus queue

echo "== NAME-003, NAME-004, CALL-003, CALL-005, SIG-001: One recording"
bus busy
python3 $here/actors.py slow & S=$!
python3 $here/actors.py leaver & L=$!
sleep 1
dbussee --quiet record --all --no-host --duration 7 --out $D/busy.json & R=$!
sleep 1
# A call answered after 1.2 s; a call whose service leaves without
# answering; the slow service's name taken and then given up; a storm.
dbusdo --quiet call com.example.Slow / com.example.Slow.Wait >/dev/null 2>&1
dbusdo --quiet call com.example.Leaver / com.example.Leaver.Go >/dev/null 2>&1
dbusdo --quiet own --replace com.example.Slow 1 >/dev/null 2>&1
dbusdo --quiet load 300 1
wait $R
lines $D/busy.json 'NAME-003|NAME-004|CALL-003|CALL-005|SIG-001'
kill $S $L 2>/dev/null; stop_bus busy

echo "== NAME-005: A connection that stopped reading"
bus deaf
python3 $here/actors.py deaf & F=$!
sleep 1
kill -STOP $F
dbussee --quiet record --all --no-host --stats 0.5 --duration 5 --out $D/deaf.json & R=$!
sleep 0.5
dbusdo --quiet load --size 2048 5000 3
wait $R
lines $D/deaf.json NAME-005
kill -CONT $F; kill $F; stop_bus deaf

echo "== INS-002: A recording that ended before it was asked to"
# The recorder reads through its helper, and is held stopped while 20 MB of
# signals pass: The helper, still reading, holds them for it past the
# recorder's budget of 1 MiB and lets go, as it's there to.
bus detach
dbussee --quiet record --all --no-host --helper --budget 1 --duration 6 --out $D/detach.json & R=$!
sleep 1
kill -STOP $R
dbusdo --quiet load --size 4096 5000 1
sleep 1
kill -CONT $R
wait $R
lines $D/detach.json INS-002
stop_bus detach

echo "== INS-001, INS-004: A capture imported from a standard capture file"
bus pcap
dbussee --quiet record --all --no-host --duration 2 --pcap $D/bus.pcapng --out $D/pcap.json & R=$!
sleep 0.5
dbusdo --quiet emit - /x com.example.X.Ping u 1
wait $R
dbustell --quiet import $D/bus.pcapng --out $D/imported.json
lines $D/imported.json 'INS-001|INS-004'
stop_bus pcap

echo "== INS-003: Messages missing from a recording, a capture edited by hand"
# No test has seen the instrument lose a message, so the finding is shown on
# a capture with one message record taken out.
jq 'del(.records[[.records[] | .mechanism_id] | index("bus-messages") + 2])' $D/pcap.json > $D/edited.json
lines $D/edited.json INS-003

echo "== DRIFT-001, -003, -004, -006, -007, -008, -009, -012: Two descriptions of one interface"
dbustell drift $here/old.xml $here/new.xml

echo "== DRIFT-010: An object removed, between two live readings"
bus shelves
python3 $here/actors.py shelves 2 & S=$!
sleep 1
dbussee --quiet --out $D/two.json introspect com.example.Shelves
kill $S; sleep 0.5
python3 $here/actors.py shelves 1 & S=$!
sleep 1
dbussee --quiet --out $D/one.json introspect com.example.Shelves
dbustell drift $D/two.json $D/one.json --objects
kill $S; stop_bus shelves

echo "== POL-002, POL-005, POL-006, POL-007, AUD-004: A crafted policy tree"
R=$D/root
mkdir -p $R/usr/share/dbus-1/system.d $R/usr/share/dbus-1/system-services $R/etc
# The machine's own system.conf includes system.d, as on a real system, and
# the tree's users are root and messagebus, which the files name.
cp /usr/share/dbus-1/system.conf $R/usr/share/dbus-1/
cp $here/policy/passwd $here/policy/group $R/etc/
cp $here/policy/*.conf $R/usr/share/dbus-1/system.d/
cp $here/policy/*.service $R/usr/share/dbus-1/system-services/
dbussee --quiet audit collect --root $R --no-bus --out $D/audit.json
dbustell audit $D/audit.json | grep -E -A2 '^(POL-002|POL-005|POL-006|POL-007|AUD-004) ' | grep -v -- '^--$'

echo "== BUS-004: --service on dbus-broker"
# dbus-broker, installed or unpacked where LAMCO_DBUS_BROKER_DIR says, started
# as the tests start it: Its launcher takes its socket from its parent.
mkdir -p $D/broker
cat > $D/broker/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
export DBUS_SESSION_BUS_ADDRESS=$USER_BUS
if [ -n "${LAMCO_DBUS_BROKER_DIR:-}" ]; then
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/broker/bus.sock \
    bwrap --dev-bind / / --overlay-src /usr/bin --tmp-overlay /usr/bin \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker /usr/bin/dbus-broker \
    --ro-bind $LAMCO_DBUS_BROKER_DIR/dbus-broker-launch /usr/bin/dbus-broker-launch \
    /bin/sh -c "LISTEN_PID=\$\$ exec /usr/bin/dbus-broker-launch --scope user --config-file '$D/broker/bus.conf'" \
    > $D/broker/bus.log 2>&1 &
else
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $D/broker/bus.sock \
    dbus-broker-launch --scope user --config-file $D/broker/bus.conf > $D/broker/bus.log 2>&1 &
fi
BROKER=$!
sleep 1
export BUS=unix:path=$D/broker/bus.sock DBUS_SESSION_BUS_ADDRESS=unix:path=$D/broker/bus.sock
python3 $here/actors.py slow & S=$!
sleep 1
dbussee record --service com.example.Slow --no-host --duration 2 --out $D/broker.json 2>&1 | grep -v '^capture written'
lines $D/broker.json BUS-004
kill $S; kill $BROKER 2>/dev/null; wait $BROKER 2>/dev/null

if [ -n "$OLD_PROXY" ]; then
  echo "== SBX-003, SBX-006: A proxy with known flaws"
  bus proxy
  dbusdo --quiet --out $D/probe.json sandbox probe --proxy $OLD_PROXY/xdg-dbus-proxy -- --filter --talk=com.example.Allowed
  lines $D/probe.json 'SBX-003|SBX-006'
  stop_bus proxy
fi

rm -rf $D
