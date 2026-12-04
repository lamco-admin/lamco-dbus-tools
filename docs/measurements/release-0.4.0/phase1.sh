#!/bin/bash
# The 0.4.0 release tarball's programs on a test machine, as the release
# procedure's live verification asks: Each program starts; dbussee check on
# the session and system buses; a recording with dbustell health and timing
# read back; the system bus recorded by an ordinary user through the helper,
# installed with the tarball's scripts/install-helper; and with KERNEL=1 the
# kernel part, installed from the tarball as docs/how-to/enable-the-kernel-part.md
# says, splitting calls on the session bus. Everything installed is taken out
# again, so the machine is left as it was.
#
# usage: KERNEL=0|1 [SETTLE=s DURATION=s] phase1.sh TARBALL
# Run as the desktop's logged-in user, who may use sudo.
set -u
TARBALL=$1
KERNEL=${KERNEL:-0}
# How long a recorder is given to attach before the calls start, and how
# long it records. An emulated machine needs more of both.
SETTLE=${SETTLE:-1}
DURATION=${DURATION:-4}
W=/var/tmp/ldt-phase1
rm -rf "$W"
mkdir -p "$W"
tar -xzf "$TARBALL" -C "$W"
D=$(echo "$W"/lamco-dbus-tools-*)
cd "$W" || exit 1
export DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$(id -u)/bus"
step() { echo; echo "== $*"; }
ok() { echo "exit=$?"; }

step "the machine"
uname -srm
. /etc/os-release && echo "$PRETTY_NAME"
step "the tarball's programs"
basename "$TARBALL"
sha256sum "$TARBALL" | cut -d' ' -f1
for p in dbussee dbusdo dbustell dbuskeep dbussee-monitor; do "$D/$p" --version; done
file "$D/dbussee" | cut -d, -f1-2

step "dbussee check, the session bus"
"$D/dbussee" check; ok
step "dbussee check, the system bus"
"$D/dbussee" check --bus system; ok

step "a recording of the session bus while dbusdo calls it, read back"
"$D/dbussee" --quiet record --all --duration "$DURATION" --out "$W/rec.json" &
sleep "$SETTLE"
"$D/dbusdo" --out "$W/acts.json" call --repeat 50 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetId; ok
wait; echo "record exit=$?"
"$D/dbustell" health "$W/rec.json"; ok
"$D/dbustell" timing "$W/rec.json" --caller "$W/acts.json"; ok

step "the system bus, recorded by this user through the helper"
sudo "$D/scripts/install-helper" "$D/dbussee-monitor"; ok
sudo usermod -aG lamco-dbus-monitor "$USER"
flaw=""
version=$("$D/dbussee" bus --bus system 2>/dev/null | grep -o -m1 'dbus-daemon [0-9.]*' | cut -d' ' -f2)
if [ -n "$version" ] && [ "$(printf '%s\n1.16.4\n' "$version" | sort -V | head -1)" != 1.16.4 ]; then
    flaw="--accept-known-flaw"
    echo "dbus-daemon $version, before 1.16.4: --accept-known-flaw given, as the how-to says"
fi
sg lamco-dbus-monitor -c "'$D/dbussee' --quiet record --bus system --service org.freedesktop.login1 --duration $DURATION $flaw --out '$W/login.json'" &
sleep "$SETTLE"
loginctl list-sessions --no-legend >/dev/null
loginctl show-user "$USER" >/dev/null
wait; echo "record exit=$?"
"$D/dbustell" health "$W/login.json" | head -8; ok
sudo gpasswd -d "$USER" lamco-dbus-monitor >/dev/null
sudo "$D/scripts/install-helper" --uninstall
sudo groupdel lamco-dbus-monitor

if [ "$KERNEL" = 1 ]; then
    step "the kernel part, from the tarball's unit"
    sudo install -m 755 "$D/dbuskeep" /usr/bin/dbuskeep
    sudo install -m 644 "$D/packaging/systemd/system/dbuskeep-kernel.service" /usr/lib/systemd/system/
    if command -v restorecon >/dev/null; then
        sudo restorecon /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service
    fi
    sudo systemctl daemon-reload
    sudo systemctl start dbuskeep-kernel; ok
    # Loading takes seconds, and longer on an emulated machine: Wait for
    # the socket the part answers on, up to a minute.
    for _ in $(seq 60); do [ -S /run/lamco-dbus-tools/keep/kernel.sock ] && break; sleep 1; done
    systemctl is-active dbuskeep-kernel
    "$D/dbuskeep" kernel-status; ok
    "$D/dbussee" --quiet record --all --kernel --duration "$DURATION" --out "$W/krec.json" &
    sleep "$SETTLE"
    # A call to a service, which crosses all eight points; the bus answers
    # a call to itself without a second connection.
    "$D/dbusdo" --out "$W/kacts.json" call --repeat 100 org.freedesktop.systemd1 /org/freedesktop/systemd1 org.freedesktop.DBus.Peer.Ping; ok
    wait; echo "record exit=$?"
    "$D/dbustell" timing "$W/krec.json" --caller "$W/kacts.json" --split; ok
    sudo systemctl stop dbuskeep-kernel
    sudo rm -f /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service
    sudo rm -rf /run/lamco-dbus-tools
    sudo systemctl daemon-reload
fi

step "left as found"
getent group lamco-dbus-monitor || echo "no group lamco-dbus-monitor"
for f in /usr/libexec/lamco-dbus-tools /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service; do
    [ -e "$f" ] && echo "  still there: $f" || echo "  gone: $f"
done
rm -rf "$W"
