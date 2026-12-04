#!/bin/bash
# The use case's run, as the test user on Debian 13, with the
# toolkit's static binaries in $B. A private bus stands for the bus to be
# protected, and a slice of the user's service manager for where the
# untrusted programs run. The kernel part runs as the user with only CAP_BPF
# and CAP_PERFMON, through setpriv, as the how-to shows. Everything it starts
# it stops, and the last lines show nothing of it is left.
set -u
B=${B:?the directory of the static binaries}
D=/var/tmp/keepoff
rm -rf $D; mkdir -p $D
export PATH=$B:$PATH BUS=unix:path=$D/bus.sock
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>$BUS</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/><allow eavesdrop="true"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
echo "== /sys/fs/bpf before: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"

# The slice the untrusted programs run in, held open by a program that waits.
systemd-run --user --quiet --scope --slice=untrusted --unit=untrusted-holder -- sleep 300 &
sleep 1
CG=$(systemctl --user show -p ControlGroup --value untrusted.slice)
echo "== the slice: $CG"

sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
  --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
  --no-new-privs $B/dbuskeep kernel --socket $D/kernel.sock --window 120 --max-events 50000 \
  --refuse "$CG=$D/bus.sock" > $D/kernel.log 2>&1 &
for i in $(seq 1 100); do [ -S $D/kernel.sock ] && break; sleep 0.1; done
export LAMCO_DBUS_TOOLS_KERNEL_SOCKET=$D/kernel.sock
cat $D/kernel.log

echo "== kernel-status"
dbuskeep kernel-status | tee $D/status-before.txt

echo "== a program outside the slice"
dbusdo --address $BUS call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId > $D/outside.txt 2>&1
echo "exit $?"; cat $D/outside.txt

echo "== the same program inside it"
systemd-run --user --quiet --scope --slice=untrusted -- $B/dbusdo --address $BUS call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId > $D/inside.txt 2>&1
echo "exit $?"; cat $D/inside.txt
echo "and the bus's own client:"
systemd-run --user --quiet --scope --slice=untrusted -- busctl --address=$BUS list > /dev/null 2> $D/busctl.txt
echo "exit $?"; cat $D/busctl.txt

echo "== a recording with the kernel's stamps, while both try"
dbussee --quiet --address $BUS record --all --kernel --no-host --duration 5 --out $D/rec.json &
REC=$!
sleep 1
dbusdo --quiet --address $BUS call --repeat 50 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId > /dev/null
systemd-run --user --quiet --scope --slice=untrusted -- $B/dbusdo --quiet --address $BUS call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId > /dev/null 2>&1
wait $REC
python3 - $D/rec.json <<'PY' | tee $D/rec-kernel.txt
import json, sys, collections
c = json.load(open(sys.argv[1]))
for d in c["dissectors"]:
    if d["mechanism_id"] == "kernel-sockets":
        print("kernel-sockets:", d["status"], "-", d["detail"])
kinds = collections.Counter()
for r in c["records"]:
    if r["mechanism_id"] == "kernel-sockets":
        kinds[r.get("member") or "?"] += 1
print("kernel-sockets records by member:", dict(sorted(kinds.items())))
PY
dbustell findings $D/rec.json > $D/findings.txt; cat $D/findings.txt

echo "== kernel-status after"
dbuskeep kernel-status | tee $D/status-after.txt

pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $D/kernel.sock"
sleep 1
systemctl --user stop untrusted-holder.scope untrusted.slice 2>/dev/null
kill "$(cat $D/bus.pid)"
sleep 0.5
echo "== /sys/fs/bpf after: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
echo "== left: $(pgrep -u "$(id -u)" -f "dbuskeep kernel|$D/bus" | wc -l) processes"
