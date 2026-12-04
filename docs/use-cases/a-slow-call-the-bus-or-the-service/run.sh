#!/bin/bash
# The use case's run, as the test user on Debian 13, with the toolkit's
# static binaries in $B and the kernel part started as its measurements' run does,
# with only CAP_BPF and CAP_PERFMON. Two runs of the same 300 calls: Against a
# service that's slow one call in ten, then against a fast service on a bus
# kept busy by a flood of signals. Everything it starts it stops.
set -u
B=${B:?the directory of the static binaries}
D=/var/tmp/slowcall
here=$(cd "$(dirname "$0")" && pwd)
rm -rf $D; mkdir -p $D
export PATH=$B:$PATH BUS=unix:path=$D/bus.sock
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>$BUS</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/><allow eavesdrop="true"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
  --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
  --no-new-privs $B/dbuskeep kernel --socket $D/kernel.sock > $D/kernel.log 2>&1 &
KERNEL=$!
for i in $(seq 1 100); do [ -S $D/kernel.sock ] && break; sleep 0.1; done
export LAMCO_DBUS_TOOLS_KERNEL_SOCKET=$D/kernel.sock

one() {
  local name=$1
  dbussee --quiet --address $BUS record --all --kernel --no-host --duration 6 --out $D/$name-rec.json &
  local rec=$!
  sleep 1
  dbusdo --quiet --address $BUS --out $D/$name-acts.json call --repeat 300 com.example.Lookup /lookup com.example.Lookup.Find s x
  wait $rec
  dbustell timing $D/$name-rec.json --caller $D/$name-acts.json --split > $D/$name.txt
}

echo "== a slow service"
SLOW=1 python3 $here/lookup.py & SERVICE=$!
sleep 1
one slow-service
kill $SERVICE; wait $SERVICE 2>/dev/null

echo "== a busy bus"
SLOW=0 python3 $here/lookup.py & SERVICE=$!
FLOOD_SECONDS=8 python3 $here/flood.py > $D/flood.txt & FLOOD=$!
sleep 1.5
one busy-bus
wait $FLOOD
kill $SERVICE; wait $SERVICE 2>/dev/null

kill -TERM $KERNEL 2>/dev/null; pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $D/kernel.sock"
kill "$(cat $D/bus.pid)"
sleep 1
for f in slow-service busy-bus; do echo "== $f"; grep -A6 'Split by' $D/$f.txt; done
cat $D/flood.txt
echo "== left: $(pgrep -u "$(id -u)" -f "dbuskeep kernel|$D/bus|lookup.py|flood.py" | wc -l) processes"
