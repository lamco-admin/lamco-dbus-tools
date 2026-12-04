#!/bin/bash
# The sandbox how-tos run again on the final build, on Fedora 45 as
# the test user with GNOME logged in: List what applications may reach, look
# from inside a sandbox, test a grant. GNOME Calculator is installed from
# Flathub for the user for it and removed after; another application that was
# installed is read in the list and nothing more. Everything the run adds,
# runtimes included, is removed by comparing flatpak list before and after.
# Argument: The directory of the static binaries. Outputs go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
APP=org.gnome.Calculator
export PATH=$B:$PATH XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
export WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-wayland-0}
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
refs() { { flatpak list --user --all --columns=ref; flatpak list --system --all --columns=ref; } | sort; }
# Flatpak's own services, which running an application starts. Only these,
# and the application's own unit, are stopped at the end, by name and only
# if the run started them: A desktop's other services are never touched.
FLATPAK_UNITS="flatpak-session-helper.service flatpak-portal.service"
started_here=""
for u in $FLATPAK_UNITS; do systemctl --user is-active -q $u || started_here="$started_here $u"; done
refs > $O/refs.before
flatpak install --user --noninteractive -y flathub $APP > /dev/null 2>&1
echo "== $(flatpak info --user $APP | grep -E 'Version|Runtime' | tr -s ' ' | tr '\n' ';')"

dbussee --quiet record --all --no-host --duration 20 --out $O/rec.json & R=$!
sleep 1
systemd-run --user --collect --quiet --unit=uc-calculator flatpak run $APP
for i in $(seq 1 40); do flatpak ps --columns=application | grep -qx $APP && break; sleep 0.25; done
sleep 4
INST=$(flatpak ps --columns=instance,application | awk -v a=$APP '$2==a{print $1; exit}')
echo "== list what applications may reach"
show dbussee sandbox list
show dbussee sandbox show $APP
show dbussee sandbox list --out $O/inventory.json
echo "== look from inside"
mkdir -p /var/tmp/lamco && cp $B/dbussee /var/tmp/lamco/
show flatpak run --command=/var/tmp/lamco/dbussee --filesystem=/var/tmp/lamco $APP sandbox inside
echo "== test a grant"
show dbusdo sandbox probe --app $APP
show dbusdo sandbox probe --instance $INST
show dbusdo sandbox probe --filter --talk=org.freedesktop.Notifications '--call=org.example.Svc=org.example.Svc.Get@/obj/*'
wait $R
show dbustell sandbox $O/inventory.json --traffic $O/rec.json

flatpak kill $APP 2>/dev/null; systemctl --user stop uc-calculator 2>/dev/null
sleep 1
for u in $started_here; do
  systemctl --user is-active -q $u && systemctl --user stop $u && echo "== stopped $u, started by the run"
done
flatpak uninstall --user --noninteractive -y --no-related --delete-data $APP > /dev/null 2>&1
for r in $(comm -13 $O/refs.before <(refs)); do flatpak uninstall --user --noninteractive -y --no-related "$r" > /dev/null 2>&1; echo "== removed $r, added by the run"; done
rm -rf /var/tmp/lamco
echo "== flatpak list as before: $(diff -q $O/refs.before <(refs) > /dev/null && echo yes || echo NO)"
