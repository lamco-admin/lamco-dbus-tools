#!/bin/bash
# Use case: A Flatpak application that can't reach a service, on
# fedora45-gnome. Builds and installs a one-file test application,
# com.example.Notifier, whose grant leaves out the notification service,
# finds why, shows the fix for one run, and removes the application.
cd /var/tmp/uc3 || exit 1
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus PATH=/var/tmp/uc3/bin:$PATH
A=com.example.Notifier
. /etc/os-release; echo "== $PRETTY_NAME, flatpak $(flatpak --version | cut -d' ' -f2), $(xdg-dbus-proxy --version)"
echo "== build and install the application"
rm -rf app repo
flatpak build-init app $A org.freedesktop.Platform org.freedesktop.Platform 26.08 >/dev/null
mkdir -p app/files/bin && install -m 755 notify-me app/files/bin/
flatpak build-finish app --command=notify-me --share=ipc --socket=wayland --socket=fallback-x11 >/dev/null
flatpak build-export repo app >/dev/null 2>&1
flatpak --user remote-add --no-gpg-verify --if-not-exists uc3-local repo
flatpak --user install -y --noninteractive uc3-local $A >/dev/null 2>&1
flatpak info --show-permissions $A > permissions.txt; cat permissions.txt
echo "== the symptom"
flatpak run $A 2>&1 | tee symptom.txt
echo "== the same call outside the sandbox"
sh notify-me 2>&1 | tee outside.txt
echo "== the grant"
dbussee sandbox show $A 2>&1 | tee show.txt
echo "== from inside"
flatpak run --filesystem=/var/tmp/uc3 --command=/var/tmp/uc3/bin/dbussee $A sandbox inside > inside.txt 2>&1; cat inside.txt
echo "== the probe"
timeout 200 dbusdo sandbox probe --app $A > probe.txt 2>&1; echo "probe exit $?"
head -3 probe.txt; grep -E 'org.freedesktop.Notifications|org.freedesktop.portal.Desktop|calls as|differently' probe.txt
echo "== the fix, for one run"
flatpak run --talk-name=org.freedesktop.Notifications $A 2>&1 | tee fixed.txt
echo "== or the portal, which needs no grant"
flatpak run --command=gdbus $A call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.portal.Notification.AddNotification backup "{'title': <'Backup done'>, 'body': <'Nightly backup finished'>}" 2>&1 | tee portal.txt
echo "== remove it"
flatpak --user uninstall -y --noninteractive $A >/dev/null 2>&1
flatpak --user remote-delete uc3-local
flatpak list --app --columns=application
