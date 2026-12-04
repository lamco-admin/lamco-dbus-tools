#!/bin/bash
# Stage 9 on fedora45-gnome: dbuskeep's two units, installed,
# used as the test user, and removed..
cd /var/tmp/keeptest || exit 1
export XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus PATH=/var/tmp/keeptest/bin:$PATH
G=lamco-dbus-monitor
. /etc/os-release; echo "== $PRETTY_NAME; $(dbussee --bus system bus | head -1); $(dbussee bus | head -1)"
sudo -n install -m 755 bin/dbuskeep /usr/bin/dbuskeep
echo "===== the system's service"
sudo -n cp system-dbuskeep.service /etc/systemd/system/dbuskeep.service
sudo -n systemctl daemon-reload && sudo -n systemctl start dbuskeep; sleep 2
systemctl is-active dbuskeep; ls -l /run/lamco-dbus-tools/keep/
echo "-- the user, not in its group"
dbuskeep --bus system status; echo "exit $?"
echo "-- the user, in the group $G"
sudo -n groupadd -f $G && sudo -n usermod -aG $G "$(id -un)"
sg $G -c "dbuskeep --bus system status"; echo "exit $?"
busctl call org.freedesktop.hostname1 /org/freedesktop/hostname1 org.freedesktop.DBus.Peer Ping >/dev/null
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
print("read through:", dict(s["map"])["program"] if isinstance(s, dict) else s, "| helper:", d.get("helper"))
print("messages:", sum(1 for r in c["records"] if r["mechanism_id"]=="bus-messages"))
PY
systemd-analyze security dbuskeep.service 2>/dev/null | tail -1
echo "===== the user's service"
mkdir -p ~/.config/systemd/user && cp user-dbuskeep.service ~/.config/systemd/user/dbuskeep.service
systemctl --user daemon-reload && systemctl --user start dbuskeep; sleep 2
systemctl --user is-active dbuskeep
dbuskeep status; echo "exit $?"
gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.GetId >/dev/null
start=$(date +%s.%N)
dbussee --quiet record --all --no-host --ring 60 --now --after 0 --out session-now.json; echo "exit $?"
echo "took $(python3 -c "import time; print(round(time.time()-$start, 2))") s"
dbustell health session-now.json | head -6
echo "===== remove it all"
systemctl --user stop dbuskeep; systemctl --user disable dbuskeep 2>/dev/null; rm -f ~/.config/systemd/user/dbuskeep.service; systemctl --user daemon-reload
sudo -n systemctl stop dbuskeep; sudo -n systemctl disable dbuskeep 2>/dev/null; sudo -n rm -f /etc/systemd/system/dbuskeep.service; sudo -n systemctl daemon-reload
sudo -n rm -f /usr/bin/dbuskeep
sudo -n gpasswd -d "$(id -un)" $G >/dev/null; sudo -n groupdel $G
ls /run/lamco-dbus-tools /run/user/$(id -u)/lamco-dbus-tools/keep 2>&1 | head -3
getent group $G || echo "group removed"; ls /usr/bin/dbuskeep 2>&1 | head -1
echo "-- what's left of dbuskeep: system units, system unit files, user units, user unit files"
systemctl list-units --all --no-legend 'dbuskeep*' | wc -l
systemctl list-unit-files --no-legend 'dbuskeep*' | wc -l
systemctl --user list-units --all --no-legend 'dbuskeep*' | wc -l
systemctl --user list-unit-files --no-legend 'dbuskeep*' | wc -l
[ -e /run/lamco-dbus-tools ] && echo "/run/lamco-dbus-tools is still there" || echo "/run/lamco-dbus-tools gone"
