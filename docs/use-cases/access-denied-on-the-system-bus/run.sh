#!/bin/bash
# Use case: "Access denied" on the system bus, on deb13-gnome.
# Installs the made-up service, catches the refusal with the ring, names
# the rule, fixes it, and removes everything it installed.
cd /var/tmp/uc2 || exit 1
G=lamco-dbus-monitor
. /etc/os-release; echo "== $PRETTY_NAME, $(./dbussee --bus system bus | head -1)"
echo "== install the service"
sudo -n cp com.example.Backup.conf /etc/dbus-1/system.d/
sudo -n groupadd -f backup-operators
sudo -n busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
sudo -n python3 backup-service.py & SVC=$!
for i in $(seq 1 30); do busctl --system status com.example.Backup >/dev/null 2>&1 && break; sleep 0.5; done
sudo -n ./install-helper ./dbussee-monitor >/dev/null || exit 1
sudo -n usermod -aG $G "$(id -un)"
echo "== the symptom"
gdbus call --system --dest com.example.Backup --object-path /com/example/Backup --method com.example.Backup.Status 2>&1 | tee status.txt
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
gdbus call --system --dest com.example.Backup --object-path /com/example/Backup --method com.example.Backup.Start nightly 2>&1 | tee symptom.txt
echo "== the ring, then the same call"
sg $G -c "./dbussee --bus system record --all --ring 60 --on-error=org.freedesktop.DBus.Error.AccessDenied --after 1 --duration 60 --accept-known-flaw --out caught.json" > rec.txt 2>&1 & R=$!
sleep 4
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
gdbus call --system --dest com.example.Backup --object-path /com/example/Backup --method com.example.Backup.Start nightly >/dev/null 2>&1
wait $R
./dbustell errors caught.json > errors.txt 2>&1; cat errors.txt | head -20
./dbustell findings caught.json > findings.txt 2>&1; cat findings.txt | head -20
echo "== the bus's own log"
sudo -n journalctl --since "$SINCE" --no-pager -o short-iso | grep -i -E 'rejected|denied' | tee journal.txt | cut -c1-400
echo "== the rule"
./dbussee audit collect --no-score --out audit.json > audit-table.txt 2>&1
grep -E 'NAME|com.example.Backup' audit-table.txt
./dbustell policy audit.json --user "$(id -un)" --call com.example.Backup com.example.Backup Start 2>&1 | tee policy.txt
./dbustell policy audit.json --user "$(id -un)" --group backup-operators --call com.example.Backup com.example.Backup Start 2>&1 | tee policy-fixed.txt
echo "== the fix"
sudo -n usermod -aG backup-operators "$(id -un)"
sg backup-operators -c "gdbus call --system --dest com.example.Backup --object-path /com/example/Backup --method com.example.Backup.Start nightly" 2>&1 | tee fixed.txt
echo "== remove it all"
sudo -n kill $SVC 2>/dev/null; sudo -n pkill -f backup-service.py
sudo -n rm -f /etc/dbus-1/system.d/com.example.Backup.conf
sudo -n busctl call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
sudo -n gpasswd -d "$(id -un)" backup-operators >/dev/null; sudo -n groupdel backup-operators
sudo -n ./install-helper --uninstall >/dev/null
sudo -n gpasswd -d "$(id -un)" $G >/dev/null; sudo -n groupdel $G
getent group backup-operators $G || echo "groups removed"; ls /etc/dbus-1/system.d/com.example.Backup.conf 2>&1 | head -1
