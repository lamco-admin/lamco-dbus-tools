#!/bin/bash
# Stage 5 on a VM: Install the helper, record the system bus as the test user, check
# the helper's promises, read the result unprivileged, and remove it all.
# usage: run.sh FLAW   (FLAW is "yes" where the bus is dbus-daemon < 1.16.4)
cd /var/tmp/dbus-stage5 || exit 1
FLAW=$1
G=lamco-dbus-monitor
echo "== the machine"; . /etc/os-release; echo "$PRETTY_NAME"; ./dbussee --bus system bus | head -2
echo "== install"; sudo -n ./install-helper ./dbussee-monitor || exit 1
sudo -n usermod -aG $G "$(id -un)"
ls -l /usr/libexec/lamco-dbus-tools/dbussee-monitor
echo "== someone outside the group can't run it"
sudo -n -u nobody /usr/libexec/lamco-dbus-tools/dbussee-monitor listen --bus system --all </dev/null 2>&1 | head -1; echo "exit ${PIPESTATUS[0]}"
if [ "$FLAW" = yes ]; then
  echo "== the known flaw is refused"
  sg $G -c "./dbussee --bus system record --all --duration 5 --no-host" 2>&1 | tail -1 | cut -c1-140; echo "exit ${PIPESTATUS[0]}"
  ACCEPT=--accept-known-flaw
fi
echo "== record the system bus as the user, 20 s"
sg $G -c "./dbussee --bus system record --all --duration 20 $ACCEPT --out sys.json" > rec.out 2>&1 &
sleep 5
HP=$(pgrep -x dbussee-monitor | head -1)
echo "helper pid $HP, uids: $(awk '/^Uid:/{print $2,$3,$4}' /proc/$HP/status)"
kill -STOP "$HP" 2>&1 | head -1; echo "the user's SIGSTOP to the helper: exit $?"
grep -q 'T (stopped)' /proc/$HP/status && echo "THE HELPER IS STOPPED" || echo "the helper runs on"
wait; cat rec.out | tail -2
echo "== read it unprivileged"
./dbustell health sys.json | head -8
./dbustell timing sys.json --top 5 | tail -7
echo "== remove it all"
sudo -n ./install-helper --uninstall
sudo -n gpasswd -d "$(id -un)" $G >/dev/null; sudo -n groupdel $G
getent group $G || echo "group removed"; ls /usr/libexec/lamco-dbus-tools 2>&1 | head -1
