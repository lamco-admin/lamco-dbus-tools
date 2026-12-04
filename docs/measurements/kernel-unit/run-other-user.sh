#!/bin/bash
# dbuskeep-kernel.service refusing a bus of another user's by its process:
# A private bus run by a temporary user in a directory of that user's, which
# the unit, as root with only CAP_BPF and CAP_PERFMON, can't look into. The
# test user asks for its events. Run as the test user with sudo on Debian 13,
# with the static binaries in $B and the repository in $R. The unit is started,
# not enabled; the temporary user and everything else are removed after.
set -u
B=${B:?the directory of the static binaries}
R=${R:?the repository}
D=/var/tmp/kunit-o
T=dbtest
sudo -n rm -rf $D; mkdir -p $D
for f in passwd group shadow subuid subgid; do sudo -n cat /etc/$f 2>/dev/null | sudo -n tee $D/$f.before > /dev/null; done
sudo -n find / -xdev -perm -4000 2>/dev/null | sort > $D/suid.before
echo "== before: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
sudo -n useradd --system --shell /usr/sbin/nologin $T
sudo -n install -d -o $T -g $T -m 700 $D/other
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/other/bus.sock</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
chmod 644 $D/bus.conf
sudo -n -u $T dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/other.pid
sleep 0.5
echo "-- the bus's process: $(ps -o user=,comm= -p "$(cat $D/other.pid)")"

sudo -n install -m 755 $B/dbuskeep /usr/bin/dbuskeep
sudo -n install -m 644 $R/packaging/systemd/system/dbuskeep-kernel.service /usr/lib/systemd/system/
sudo -n systemctl daemon-reload
sudo -n systemctl start dbuskeep-kernel
sleep 2
systemctl is-active dbuskeep-kernel

python3 - $D/other/bus.sock $T <<'PY'
import json, socket, subprocess, sys
path, user = sys.argv[1], sys.argv[2]
def ask(what):
    s = socket.socket(socket.AF_UNIX); s.connect("/run/lamco-dbus-tools/keep/kernel.sock")
    s.sendall(json.dumps({"ask": what, "bus_path": path}).encode() + b"\n")
    return s.makefile().readline().strip()
print("-- events before any traffic, as the user:", ask("events"))
print("-- watch, as the user:", ask("watch"))
for _ in range(3):
    subprocess.run(["sudo", "-n", "-u", user, "dbus-send", "--address=unix:path=" + path, "--print-reply",
                    "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus.GetId"],
                   capture_output=True)
print("-- events after the other user's calls, as the user:", ask("events"))
PY

sudo -n systemctl stop dbuskeep-kernel
sudo -n rm -f /usr/lib/systemd/system/dbuskeep-kernel.service /usr/bin/dbuskeep
sudo -n systemctl daemon-reload
sudo -n systemctl reset-failed dbuskeep-kernel 2>/dev/null
sudo -n rm -rf /run/lamco-dbus-tools
sudo -n kill "$(cat $D/other.pid)"
sleep 0.5
sudo -n userdel -r $T 2>/dev/null || sudo -n userdel $T
same=yes
for f in passwd group shadow subuid subgid; do sudo -n cat /etc/$f 2>/dev/null | cmp -s - $D/$f.before || { same=no; echo "   /etc/$f differs"; }; done
sudo -n find / -xdev -perm -4000 2>/dev/null | sort | cmp -s - $D/suid.before || { same=no; echo "   the setuid list differs"; }
echo "== after: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries, unit $(systemctl list-unit-files dbuskeep-kernel.service --no-legend | wc -l), /usr/bin/dbuskeep $(ls /usr/bin/dbuskeep 2>/dev/null | wc -l), accounts and setuid list as before: $same"
sudo -n rm -rf $D
