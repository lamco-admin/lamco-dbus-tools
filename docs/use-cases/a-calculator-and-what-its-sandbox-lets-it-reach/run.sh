#!/bin/bash
# The page as run on Fedora 45 as the test user, with GNOME logged in at the
# console: GNOME Calculator installed from Flathub for the user, started in
# the session, its bus traffic recorded while it starts, its grant and its
# running instance read, and its proxy probed with that instance's own
# options. Then it's closed and uninstalled. Argument: The directory of the
# toolkit's binaries. Captures go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
APP=org.gnome.Calculator
export PATH=$B:$PATH XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
ADDED=0
# Flatpak's own services, which running an application starts. Only these,
# and the application's own unit, are stopped at the end, by name and only
# if the run started them: A desktop's other services are never touched.
FLATPAK_UNITS="flatpak-session-helper.service flatpak-portal.service"
started_here=""
for u in $FLATPAK_UNITS; do systemctl --user is-active -q $u || started_here="$started_here $u"; done
# What's installed now: The run removes what it adds and nothing else, so a
# runtime another application needs is never taken.
refs() { { flatpak list --user --all --columns=ref; flatpak list --system --all --columns=ref; } | sort; }
refs > /var/tmp/uc-calc-refs.before
if ! flatpak remotes --user | grep -q '^flathub'; then
  flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo && ADDED=1
fi
flatpak install --user --noninteractive -y flathub $APP > /dev/null 2>&1
echo "== $(flatpak info --user $APP | grep -E 'Version|Runtime' | tr -s ' ' | tr '\n' ';')"
dbussee --quiet record --all --no-host --duration 12 --out $O/rec.json & R=$!
sleep 1
# Started by the user's service manager, which holds the session's display,
# as a desktop's launcher starts it; the unit is collected when it ends.
systemd-run --user --collect --quiet --unit=uc-calculator flatpak run $APP
for i in $(seq 1 40); do flatpak ps --columns=application | grep -qx $APP && break; sleep 0.25; done
sleep 4
show flatpak ps --columns=instance,application
INST=$(flatpak ps --columns=instance,application | awk -v a=$APP '$2==a{print $1; exit}')
show dbussee sandbox list --out $O/inventory.json
show dbussee sandbox show $APP
show dbusdo --out $O/probe.json sandbox probe --instance $INST --no-names --stand-in org.freedesktop.portal.Desktop,org.gtk.vfs.Daemon
wait $R
show dbustell sandbox $O/inventory.json --traffic $O/rec.json
show dbustell findings $O/inventory.json
flatpak kill $APP 2>/dev/null; systemctl --user stop uc-calculator 2>/dev/null
for u in $started_here; do
  systemctl --user is-active -q $u && systemctl --user stop $u && echo "== stopped $u, started by the run"
done
flatpak uninstall --user --noninteractive -y --no-related --delete-data $APP > /dev/null 2>&1
for r in $(comm -13 /var/tmp/uc-calc-refs.before <(refs)); do flatpak uninstall --user --noninteractive -y --no-related "$r" > /dev/null 2>&1; done
rm -f /var/tmp/uc-calc-refs.before
[ $ADDED = 1 ] && flatpak remote-delete --user flathub
echo "== left: $(flatpak list --user --columns=application | grep -cx $APP) of the application, $(flatpak list --user --runtime --columns=application | grep -c org.gnome.Platform) of its runtime, $(flatpak ps --columns=application | grep -cx $APP) running, $(systemctl --user list-units --all --no-legend 'uc-calculator*' | wc -l) units"
