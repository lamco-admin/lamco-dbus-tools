#!/bin/bash
# The use case's run, as the test user on Debian 13, with the
# toolkit's static binaries in $B and the repository's scripts in $S. It
# installs the helper and its group, adds the user to the group, runs the
# system's dbuskeep as root for a minute, and takes all of it away again.
# timedatectl's service, systemd-timedated, is started by the bus on demand
# and leaves when it has been idle for a while, which is the whole symptom.
set -u
B=${B:?the directory of the static binaries}
S=${S:?the scripts directory of the repository}
D=/var/tmp/slowfirst
rm -rf $D; mkdir -p $D
export PATH=$B:$PATH
G=lamco-dbus-monitor
as_member() { sg $G -c "$*"; }

idle() {
  # Until the service has left of itself, as it does when nobody asks.
  for i in $(seq 1 120); do
    systemctl is-active --quiet systemd-timedated || return 0
    sleep 1
  done
  echo "systemd-timedated didn't leave in two minutes"; return 1
}
timed() {
  local t0 t1
  t0=$(date +%s%N); timedatectl status > /dev/null; t1=$(date +%s%N)
  echo "timedatectl status: $(( (t1 - t0) / 1000000 )) ms"
}

echo "== the helper installed, and the user in its group"
sudo -n $S/install-helper $B/dbussee-monitor
sudo -n usermod -aG $G "$(id -un)"
ls -l /usr/libexec/lamco-dbus-tools/dbussee-monitor | cut -d' ' -f1,3,4,9

echo "== the symptom"
idle
timed; timed; timed

echo "== recorded through the helper"
idle
as_member "dbussee --quiet record --bus system --service org.freedesktop.timedate1 --duration 8 --accept-known-flaw --out $D/first.json" &
REC=$!
sleep 2
timed; timed
wait $REC
dbustell activation $D/first.json > $D/activation.txt
dbustell timing $D/first.json > $D/timing.txt
dbustell findings $D/first.json > $D/findings.txt
cat $D/activation.txt; cat $D/timing.txt; cat $D/findings.txt
jq -r '.records[] | select(.mechanism_id == "host-units") | .native.Id' $D/first.json 2>/dev/null | sort -u > $D/units.txt || true

echo "== the helper by itself"
( sleep 2; timedatectl status > /dev/null ) | as_member "/usr/libexec/lamco-dbus-tools/dbussee-monitor listen --bus system --accept-known-flaw --match \"type='signal',sender='org.freedesktop.DBus'\" --budget-bytes 65536" > $D/frames.bin
echo "frames: $(stat -c %s $D/frames.bin) bytes, starting $(head -c 6 $D/frames.bin | tr '\n' ' ')"

echo "== after the fact, from the system's service"
sudo -n $B/dbuskeep run --bus system --accept-known-flaw > $D/keep.log 2>&1 &
for i in $(seq 1 50); do as_member "dbuskeep --bus system status" > /dev/null 2>&1 && break; sleep 0.2; done
idle
timed
sleep 3
as_member "dbussee --quiet --bus system record --all --ring 60 --now --after 0 --out $D/after.json"
as_member "dbuskeep --bus system status" | tee $D/status.txt
dbustell activation $D/after.json > $D/after-activation.txt
cat $D/after-activation.txt
# This login began before the user joined the group, so it is still outside it.
echo "refused to a process outside the group (groups: $(id -Gn)):"
dbuskeep --bus system status 2>&1 | head -2
sudo -n pkill -TERM -f "$B/dbuskeep run --bus system"
sleep 1

echo "== taken away"
sudo -n $S/install-helper --uninstall
sudo -n gpasswd -d "$(id -un)" $G
sudo -n groupdel $G
sudo -n rm -rf /run/lamco-dbus-tools
echo "left: $(pgrep -f "$B/dbus" | wc -l) processes, helper $(ls /usr/libexec/lamco-dbus-tools 2>/dev/null | wc -l), group $(getent group $G | wc -l)"
