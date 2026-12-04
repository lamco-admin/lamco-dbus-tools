#!/bin/bash
# dbuskeep-kernel.service run as the unit it is, once: Installed as the how-to
# says, started (not enabled), asked, used by a recording of the user's own
# session bus, stopped and removed. Run as the test user with sudo on Debian 13
#, with the static binaries in $B and the repository in $R.
set -u
B=${B:?the directory of the static binaries}
R=${R:?the repository}
D=/var/tmp/kunit
rm -rf $D; mkdir -p $D
echo "== before: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries, unit $(systemctl list-unit-files dbuskeep-kernel.service --no-legend | wc -l)"
sudo -n install -m 755 $B/dbuskeep /usr/bin/dbuskeep
sudo -n install -m 644 $R/packaging/systemd/system/dbuskeep-kernel.service /usr/lib/systemd/system/
sudo -n systemctl daemon-reload
sudo -n systemctl start dbuskeep-kernel
sleep 2
systemctl status dbuskeep-kernel --no-pager -n 5 | grep -v '^ *CGroup\|└─'
PID=$(systemctl show -p MainPID --value dbuskeep-kernel)
echo "== the process: $(ps -o user=,group= -p $PID) $(grep -E 'CapEff|CapBnd|NoNewPrivs' /proc/$PID/status | tr '\n' ' ')"
echo "== kernel-status as the user"
dbuskeep_status() { $B/dbuskeep kernel-status; }
dbuskeep_status; echo "exit $?"
echo "== kernel-status as root"
sudo -n $B/dbuskeep kernel-status; echo "exit $?"
echo "== a recording of the user's session bus, split"
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
$B/dbussee --quiet record --all --kernel --no-host --duration 4 --out $D/rec.json &
REC=$!
sleep 1
$B/dbusdo --quiet --out $D/acts.json call --repeat 100 org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.DBus.Peer.Ping > /dev/null
wait $REC
$B/dbustell timing $D/rec.json --caller $D/acts.json --split | grep -A3 'Split by'
jq -r '.dissectors[] | select(.mechanism_id=="kernel-sockets") | .status + " - " + .detail' $D/rec.json
echo "== a recording of the system bus, as root, split"
sudo -n $B/dbussee --quiet record --bus system --all --kernel --no-host --accept-known-flaw --duration 4 --out $D/sys.json &
REC=$!
sleep 1.5
sudo -n $B/dbusdo --quiet --bus system --out $D/sys-acts.json call --repeat 100 org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Peer.Ping > /dev/null
wait $REC
sudo -n $B/dbustell timing $D/sys.json --caller $D/sys-acts.json --split | grep -A3 'Split by'
sudo -n jq -r '.dissectors[] | select(.mechanism_id=="kernel-sockets") | .status + " - " + .detail' $D/sys.json
$B/dbuskeep kernel-status
sudo -n systemctl stop dbuskeep-kernel
sudo -n rm -f /usr/lib/systemd/system/dbuskeep-kernel.service /usr/bin/dbuskeep
sudo -n systemctl daemon-reload
sudo -n systemctl reset-failed dbuskeep-kernel 2>/dev/null
# The unit keeps its runtime directory, which dbuskeep.service shares.
sudo -n rm -rf /run/lamco-dbus-tools
echo "== after: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries, unit $(systemctl list-unit-files dbuskeep-kernel.service --no-legend | wc -l), /usr/bin/dbuskeep $(ls /usr/bin/dbuskeep 2>/dev/null | wc -l), process $(pgrep -fc 'dbuskeep kernel')"
sudo -n rm -rf $D
