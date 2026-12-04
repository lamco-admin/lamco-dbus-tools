#!/bin/bash
# dbuskeep-kernel.service again, with the check of a user's bus by the bus's
# own process (2026-12-02): The user's session bus recorded with --kernel and
# split, and a private bus run as root refused to the user. Run as the test
# user with sudo on Debian 13, with the static binaries in $B and the
# repository in $R. Started, not enabled; everything removed after.
set -u
B=${B:?the directory of the static binaries}
R=${R:?the repository}
D=/var/tmp/kunit-s
rm -rf $D; mkdir -p $D
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
echo "== before: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
sudo -n install -m 755 $B/dbuskeep /usr/bin/dbuskeep
sudo -n install -m 644 $R/packaging/systemd/system/dbuskeep-kernel.service /usr/lib/systemd/system/
sudo -n systemctl daemon-reload
sudo -n systemctl start dbuskeep-kernel
sleep 2
systemctl is-active dbuskeep-kernel

echo "== the user's session bus, split"
$B/dbussee --quiet record --all --kernel --no-host --duration 5 --out $D/rec.json &
REC=$!
sleep 1.5
$B/dbusdo --quiet --out $D/sd.json call --repeat 100 org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.DBus.Peer.Ping > /dev/null
$B/dbusdo --quiet --out $D/gd.json call --repeat 100 org.freedesktop.Notifications /org/freedesktop/Notifications org.freedesktop.DBus.Peer.Ping > /dev/null
wait $REC
python3 -c "
import json, sys
for d in json.load(open(sys.argv[1]))['dissectors']:
    if d['mechanism_id'] == 'kernel-sockets': print(d['status'], '-', d['detail'])" $D/rec.json
echo "-- the user's service manager, sd-bus:"
$B/dbustell timing $D/rec.json --caller $D/sd.json --split | grep -A3 'Split by'
echo "-- the desktop's notification service, Qt:"
$B/dbustell timing $D/rec.json --caller $D/gd.json --split | grep -A3 'Split by'

echo "== a bus of root's, asked for by the user"
sudo -n mkdir -m 700 $D/root
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/root/bus.sock</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
sudo -n dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/root.pid
sleep 0.5
python3 - $D/root/bus.sock <<'PY'
import json, socket, subprocess, sys
path = sys.argv[1]
def ask(what):
    s = socket.socket(socket.AF_UNIX); s.connect("/run/lamco-dbus-tools/keep/kernel.sock")
    s.sendall(json.dumps({"ask": what, "bus_path": path}).encode() + b"\n")
    return s.makefile().readline().strip()
print("-- watch, as the user:", ask("watch"))
for _ in range(3):
    subprocess.run(["sudo", "-n", "dbus-send", "--address=unix:path=" + path, "--print-reply",
                    "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus.GetId"],
                   capture_output=True)
print("-- events, as the user:", ask("events"))
PY
sudo -n kill "$(cat $D/root.pid)"

sudo -n systemctl stop dbuskeep-kernel
sudo -n rm -f /usr/lib/systemd/system/dbuskeep-kernel.service /usr/bin/dbuskeep
sudo -n systemctl daemon-reload
sudo -n systemctl reset-failed dbuskeep-kernel 2>/dev/null
sudo -n rm -rf /run/lamco-dbus-tools $D
echo "== after: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries, unit $(systemctl list-unit-files dbuskeep-kernel.service --no-legend | wc -l), /usr/bin/dbuskeep $(ls /usr/bin/dbuskeep 2>/dev/null | wc -l)"
