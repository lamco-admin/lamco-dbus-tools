#!/bin/bash
# The system's dbuskeep on dbus-daemon, on deb13-gnome, with the known
# flaw of BUS-003 accepted for the run.
cd /var/tmp/keeptest || exit 1
export PATH=/var/tmp/keeptest/bin:$PATH
G=lamco-dbus-monitor
. /etc/os-release; echo "== $PRETTY_NAME; $(dbussee --bus system bus | head -1)"
sudo -n install -m 755 bin/dbuskeep /usr/bin/dbuskeep
sudo -n cp system-dbuskeep.service /etc/systemd/system/dbuskeep.service
echo "== the unit as shipped, which refuses this bus"
sudo -n systemctl daemon-reload; sudo -n systemctl start dbuskeep; sleep 2
systemctl is-active dbuskeep
sudo -n journalctl -u dbuskeep --no-pager -n 3 -o cat | tail -2
echo "== with the flaw accepted, by a drop-in"
sudo -n mkdir -p /etc/systemd/system/dbuskeep.service.d
printf '[Service]\nExecStart=\nExecStart=/usr/bin/dbuskeep --bus system run --accept-known-flaw\n' | sudo -n tee /etc/systemd/system/dbuskeep.service.d/accept-flaw.conf >/dev/null
sudo -n systemctl daemon-reload; sudo -n systemctl reset-failed dbuskeep 2>/dev/null; sudo -n systemctl start dbuskeep; sleep 2
systemctl is-active dbuskeep; ls -l /run/lamco-dbus-tools/keep/
echo "-- the user, not in the group"
dbuskeep --bus system status; echo "exit $?"
sudo -n groupadd -f $G && sudo -n usermod -aG $G "$(id -un)"
echo "-- the user, in the group"
sg $G -c "dbuskeep --bus system status"; echo "exit $?"
busctl call org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Peer Ping >/dev/null
sleep 1
start=$(date +%s.%N)
sg $G -c "dbussee --quiet --bus system record --all --no-host --ring 60 --now --after 0 --out sys-now.json"; echo "exit $?"
echo "took $(python3 -c "import time; print(round(time.time()-$start, 2))") s"
dbustell health sys-now.json | head -6
python3 - <<'PY'
import json
c=json.load(open("sys-now.json"))
m=[r for r in c["records"] if r["mechanism_id"]=="instrument" and r["member"]=="monitor"][0]
d=dict(m["payload"]["map"]); s=d.get("service")
print("read through:", dict(s["map"])["program"]["str"] if isinstance(s, dict) else s, "| helper:", d.get("helper"))
print("messages:", sum(1 for r in c["records"] if r["mechanism_id"]=="bus-messages"))
PY
echo "===== remove it all"
sudo -n systemctl stop dbuskeep; sudo -n systemctl disable dbuskeep 2>/dev/null
sudo -n rm -rf /etc/systemd/system/dbuskeep.service /etc/systemd/system/dbuskeep.service.d
sudo -n systemctl daemon-reload; sudo -n systemctl reset-failed dbuskeep 2>/dev/null
sudo -n rm -f /usr/bin/dbuskeep
sudo -n gpasswd -d "$(id -un)" $G >/dev/null; sudo -n groupdel $G
getent group $G || echo "group removed"
systemctl list-units --all --no-legend 'dbuskeep*' | wc -l
systemctl list-unit-files --no-legend 'dbuskeep*' | wc -l
[ -e /run/lamco-dbus-tools ] && echo "/run/lamco-dbus-tools is still there" || echo "/run/lamco-dbus-tools gone"
