#!/bin/bash
# Snap and Firejail live, on ubuntu-24.04-sway. Installs a hand-packed
# test snap and the firejail
# package, compares the toolkit's reading of each grant with what calls
# from inside get, and removes both.
cd /var/tmp/sbx || exit 1
export XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus PATH=/var/tmp/sbx/bin:$PATH
. /etc/os-release; echo "== $PRETTY_NAME, snapd $(snap version | awk '/^snapd/{print $2}'), $(dbussee bus | head -1)"
mkdir -p ~/lamco-probe && cp bin/dbussee ~/lamco-probe/
echo "===== Snap"
snap pack lamco-dbus-probe . >/dev/null && sudo -n snap install --dangerous ./lamco-dbus-probe_0.1_amd64.snap
snap connections lamco-dbus-probe
echo "== the toolkit's reading"
dbussee sandbox show lamco-dbus-probe 2>&1 | tee snap-show.txt
dbussee sandbox list 2>&1 > sandbox-list.txt; grep -iE 'snap|firefox|lamco-dbus-probe' sandbox-list.txt | head -20
echo "== from inside"
lamco-dbus-probe.probe 2>&1 | tee snap-calls.txt
lamco-dbus-probe.probe inside 2>&1 | tee snap-inside.txt
echo "== what AppArmor logged"
sudo -n journalctl --since "-2min" --no-pager -o cat | grep -E 'apparmor="DENIED".*dbus' | grep lamco-dbus-probe | cut -c1-400 | tee snap-denials.txt
echo "===== Firejail"
NEW=$(apt-get -s install firejail 2>/dev/null | awk '/^Inst /{print $2}' | tr '\n' ' '); echo "firejail brings: $NEW"
sudo -n apt-get install -y -q firejail >/dev/null 2>&1; firejail --version | head -1
mkdir -p ~/.config/firejail && cp firejail-probe.profile ~/.config/firejail/
echo "== the toolkit's reading"
dbussee sandbox show firejail-probe 2>&1 | tee firejail-show.txt
echo "== from inside"
{
  echo "-- dbus-send: the portal's settings version, which the profile grants"
  firejail --quiet --profile=firejail-probe dbus-send --session --print-reply --dest=org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Properties.Get string:org.freedesktop.portal.Settings string:version 2>&1
  echo "-- dbus-send: the user's service manager, which it doesn't"
  firejail --quiet --profile=firejail-probe dbus-send --session --print-reply --dest=org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.DBus.Peer.Ping 2>&1
  echo "-- busctl: the portal's settings version"
  firejail --quiet --profile=firejail-probe busctl --user call org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.DBus.Properties Get ss org.freedesktop.portal.Settings version 2>&1
} | tee firejail-calls.txt
echo "== the same grant asked of the proxy by the toolkit"
OPTS=$(awk -F'through the proxy with ' '/The session bus: through the proxy with/{print $2}' firejail-show.txt); echo "options: $OPTS"
timeout 200 dbusdo sandbox probe -- $OPTS > firejail-probe.txt 2>&1; echo "probe exit $?"; head -3 firejail-probe.txt; grep -E 'portal.Desktop|systemd1|calls as' firejail-probe.txt | head -8
echo "===== remove it all"
sudo -n snap remove --purge lamco-dbus-probe
sudo -n apt-get purge -y -q $NEW >/dev/null 2>&1; echo "purged: $NEW"
rm -rf ~/lamco-probe ~/.config/firejail ~/snap/lamco-dbus-probe
snap list | grep -c lamco-dbus-probe; dpkg -l firejail 2>/dev/null | grep -c '^ii'
