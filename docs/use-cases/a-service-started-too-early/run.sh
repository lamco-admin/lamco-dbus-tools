#!/bin/bash
# Use case: A service started before the session's activation environment
# was complete, on fedora45-gnome, its session bus dbus-broker.
# Installs a made-up session service, records, shows the fix, and removes
# everything, the variable in the user's service manager included.
cd /var/tmp/uc5 || exit 1
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus PATH=/var/tmp/uc5/bin:$PATH
S=~/.local/share/dbus-1/services
. /etc/os-release; echo "== $PRETTY_NAME, $(dbussee bus | head -1)"
mkdir -p $S
printf '[D-BUS Service]\nName=com.example.Reporter\nExec=/usr/bin/python3 /var/tmp/uc5/reporter.py\n' > $S/com.example.Reporter.service
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
sleep 1
call() { gdbus call --session --dest com.example.Reporter --object-path /com/example/Reporter --method com.example.Reporter.$1; }
dbussee --quiet record --all --duration 12 --out started-early.json & R=$!
sleep 2
echo "== something asks the service before the login script has run"; call Settings | tee first.txt
sleep 1
echo "== the login script"; busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus UpdateActivationEnvironment "a{ss}" 1 EXAMPLE_SETTINGS_DIR "$HOME/.config/example-reports"; echo "exit $?"
sleep 1
echo "== the symptom"; call Settings | tee symptom.txt
wait $R
dbustell activation started-early.json > activation.txt 2>&1; grep -A8 'com.example.Reporter' activation.txt
dbustell findings started-early.json > findings.txt 2>&1; grep -A3 '^ACT-' findings.txt
echo "== the fix: the service started again"
call Quit >/dev/null; sleep 1
call Settings | tee fixed.txt
echo "== remove it all"
call Quit >/dev/null 2>&1
rm -f $S/com.example.Reporter.service
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
systemctl --user unset-environment EXAMPLE_SETTINGS_DIR
systemctl --user show-environment | grep -c EXAMPLE_SETTINGS_DIR
