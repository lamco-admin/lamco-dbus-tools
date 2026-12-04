#!/bin/bash
# dbuskeep-kernel.service on another distribution, as the how-to installs it:
# Started (not enabled), the system bus and the user's session bus recorded
# with --kernel and split, then stopped and removed. Run as the test user with
# sudo, logged in at a desktop, with the static binaries in $B and the unit
# file in $R. On SELinux machines the files are given their policy labels.
set -u
B=${B:?the directory of the static binaries}
R=${R:?the repository}
D=/var/tmp/kunit-d
sudo -n rm -rf $D; mkdir -p $D
. /etc/os-release
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
echo "== $PRETTY_NAME, kernel $(uname -r)"
echo "== active security modules: $(cat /sys/kernel/security/lsm)"
command -v getenforce >/dev/null && echo "== SELinux: $(getenforce)"
echo "== /sys/fs/bpf before: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
START=$(date '+%Y-%m-%d %H:%M:%S')
sudo -n install -m 755 $B/dbuskeep /usr/bin/dbuskeep
sudo -n install -m 644 $R/packaging/systemd/system/dbuskeep-kernel.service /usr/lib/systemd/system/
command -v restorecon >/dev/null && sudo -n restorecon -v /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service
sudo -n systemctl daemon-reload
sudo -n systemctl start dbuskeep-kernel
sleep 2
echo "== the unit: $(systemctl is-active dbuskeep-kernel)"
systemctl status dbuskeep-kernel --no-pager -n 3 2>&1 | grep -E 'Active|Main PID|dbuskeep kernel:' | head -4
PID=$(systemctl show -p MainPID --value dbuskeep-kernel)
[ "$PID" != 0 ] && echo "== the process: $(ps -o user=,label= -p $PID 2>/dev/null || ps -o user= -p $PID) $(grep CapEff /proc/$PID/status)"
split() {
  local label=$1 rec=$2 acts=$3
  echo "-- $label:"
  $B/dbustell timing $rec --caller $acts --split 2>&1 | grep -A3 'Split by\|needs the kernel'
}
echo "== the system bus, as root"
# A dbus-daemon before 1.16.4 has the flaw BUS-003 names; a recording of
# seconds on a test machine accepts it, as the system bus how-to says.
sudo -n $B/dbussee --quiet record --bus system --all --kernel --no-host --duration 5 --accept-known-flaw --out $D/sys.json &
REC=$!; sleep 1.5
sudo -n $B/dbusdo --quiet --bus system --out $D/sys-acts.json call --repeat 100 org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Peer.Ping > /dev/null
wait $REC
sudo -n chmod a+r $D/sys.json $D/sys-acts.json
split "logind" $D/sys.json $D/sys-acts.json
echo "== the user's session bus"
$B/dbussee --quiet record --all --kernel --no-host --duration 5 --out $D/rec.json &
REC=$!; sleep 1.5
$B/dbusdo --quiet --out $D/sd.json call --repeat 100 org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.DBus.Peer.Ping > /dev/null
# The notification service, where one runs: A desktop without one has the
# bus answer each call with an error, and there's nothing to split.
if busctl --user status org.freedesktop.Notifications > /dev/null 2>&1; then
  $B/dbusdo --quiet --out $D/nt.json call --repeat 100 org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.DBus.Peer.Ping > /dev/null 2>&1
else
  echo "-- no notification service runs on this desktop"
fi
wait $REC
split "the user's service manager" $D/rec.json $D/sd.json
[ -s $D/nt.json ] && split "the notification service" $D/rec.json $D/nt.json
echo "== kernel-status"
$B/dbuskeep kernel-status
sudo -n systemctl stop dbuskeep-kernel
sudo -n rm -f /usr/lib/systemd/system/dbuskeep-kernel.service /usr/bin/dbuskeep
sudo -n systemctl daemon-reload
sudo -n systemctl reset-failed dbuskeep-kernel 2>/dev/null
sudo -n rm -rf /run/lamco-dbus-tools $D
if command -v ausearch >/dev/null; then
  echo "== SELinux denials in the last ten minutes: $(sudo -n ausearch -m AVC -ts recent 2>/dev/null | grep -c 'avc:')"
  sudo -n ausearch -m AVC -ts recent 2>/dev/null | grep -o 'avc:.*' | head -5
fi
echo "== after: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries, unit $(systemctl list-unit-files dbuskeep-kernel.service --no-legend | wc -l), /usr/bin/dbuskeep $(ls /usr/bin/dbuskeep 2>/dev/null | wc -l), process $(pgrep -c dbuskeep)"
