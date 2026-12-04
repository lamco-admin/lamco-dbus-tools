#!/bin/bash
# A running Flatpak proxy's options read back under each kernel.yama.ptrace_scope,
# 0 to 3, on Fedora with GNOME logged in: GNOME Calculator installed for the
# user and run, then read with `sandbox show`, the inventory's findings, and a
# probe of the instance. The setting is changed with sysctl -w only; 3 can't be
# lowered, and the machine is rebooted after to restore its own. Argument: The
# static binaries. The app and what it pulled in are removed after.
set -u
B=${1:?the binaries}
D=/var/tmp/ptrace; rm -rf $D; mkdir -p $D
APP=org.gnome.Calculator
export PATH=$B:$PATH XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
refs() { { flatpak list --user --all --columns=ref; flatpak list --system --all --columns=ref; } | sort; }
refs > $D/refs.before
FLATPAK_UNITS="flatpak-session-helper.service flatpak-portal.service"
started_here=""
for u in $FLATPAK_UNITS; do systemctl --user is-active -q $u || started_here="$started_here $u"; done
flatpak install --user --noninteractive -y flathub $APP > /dev/null 2>&1
echo "== $(flatpak info --user $APP | grep -E 'Version|Runtime' | tr -s ' ' | tr '\n' ';')"
systemd-run --user --collect --quiet --unit=pt-calculator flatpak run $APP
for i in $(seq 1 60); do flatpak ps --columns=application | grep -qx $APP && break; sleep 0.25; done
sleep 4
INST=$(flatpak ps --columns=instance,application | awk -v a=$APP '$2==a{print $1; exit}')
PROXY=$(pgrep -u "$(id -u)" -f "xdg-dbus-proxy" | head -1)
echo "== instance $INST, its proxy $PROXY"
for scope in 0 1 2 3; do
  sudo -n sysctl -qw kernel.yama.ptrace_scope=$scope
  echo "==== ptrace_scope $(sysctl -n kernel.yama.ptrace_scope)"
  dbussee sandbox show $APP 2>&1 | grep -A4 '^Running' | cut -c1-220
  dbussee --quiet sandbox list --out $D/inv-$scope.json
  dbustell findings $D/inv-$scope.json 2>&1 | grep -A1 'SBX-005' | cut -c1-260
  dbusdo sandbox probe --instance $INST 2>&1 | grep -E '^xdg-dbus-proxy|calls as the evaluator|agree|couldn|read' | head -4 | cut -c1-220
  echo "(probe exit ${PIPESTATUS[0]})"
done
flatpak kill $APP 2>/dev/null; systemctl --user stop pt-calculator 2>/dev/null
sleep 1
for u in $started_here; do systemctl --user is-active -q $u && systemctl --user stop $u && echo "== stopped $u, started by the run"; done
flatpak uninstall --user --noninteractive -y --no-related --delete-data $APP > /dev/null 2>&1
for r in $(comm -13 $D/refs.before <(refs)); do flatpak uninstall --user --noninteractive -y --no-related "$r" > /dev/null 2>&1; echo "== removed $r, added by the run"; done
echo "== flatpak list as before: $(diff -q $D/refs.before <(refs) > /dev/null && echo yes || echo NO)"
rm -rf $D
