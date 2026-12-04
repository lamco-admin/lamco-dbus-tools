#!/bin/bash
# A desktop's session bus read and driven, as the two tutorials do, on a
# desktop not run before: The bus, its names, a service recorded both ways
# and read back, watched live, a ring fired by an error, calls timed from both
# ends, replayed, and a program behind the relay; and the accessibility bus.
# Run as the test user logged in at the desktop, with the static binaries in
# the directory named. Three notifications appear; nothing else changes.
set -u
B=${1:?the binaries}
D=$(mktemp -d /var/tmp/desktop.XXXXXX)
cd $D
export PATH=$B:$PATH XDG_RUNTIME_DIR=/run/user/$(id -u) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u)/bus
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
fields() {
  python3 - "$1" <<'PY'
import json, sys
def plain(n):
    # An absent value is the bare string "null" in the capture format.
    if not isinstance(n, dict):
        return None
    (k, v), = n.items()
    return {a: plain(b) for a, b in v} if k == "map" else [plain(x) for x in v] if k == "list" else v
c = json.load(open(sys.argv[1]))
msgs = [plain(r["payload"]) for r in c["records"] if r["mechanism_id"] == "bus-messages"]
kinds = {}
for m in msgs:
    t = m["type"]["name"]; kinds[t] = kinds.get(t, 0) + 1
print("messages by type:", kinds)
for m in msgs:
    if m.get("member") in ("Notify", "Ping"):
        print(" ", m.get("member"), "from", m.get("sender"), "to", m.get("destination"))
PY
}
# The notification service, where the desktop runs one; otherwise the user's
# service manager, which every session has, poked with a call to it.
if busctl --user status org.freedesktop.Notifications > /dev/null 2>&1; then
  N=org.freedesktop.Notifications P=/org/freedesktop/Notifications C=org.freedesktop.Notifications.GetServerInformation
  poke() { notify-send "lamco-dbus-tools" "$1"; }
else
  echo "== no notification service runs on this desktop: the user's service manager is driven instead"
  N=org.freedesktop.systemd1 P=/org/freedesktop/systemd1 C=org.freedesktop.DBus.Peer.Ping
  poke() { busctl --user call $N $P org.freedesktop.DBus.Peer Ping > /dev/null; }
fi
. /etc/os-release
echo "== $PRETTY_NAME; desktop: ${XDG_CURRENT_DESKTOP:-$(loginctl show-session $(loginctl list-sessions --no-legend | awk '$4=="seat0"{print $1; exit}') -p Desktop --value 2>/dev/null)}"
echo "== the bus"
show dbussee bus
show dbussee check
dbussee names > names.txt; echo "names: $(($(wc -l < names.txt) - 1)) well-known names; $N: $(grep "^$N " names.txt | awk '{print $5, $6}')"
echo "== the accessibility bus"
show dbussee check --bus a11y
echo "== a service recorded and read back"
dbussee record --service $N --duration 8 --out notify.json > rec.txt 2>&1 & R=$!
sleep 2; poke "a test notification"; wait $R; echo "(record exit $?)"; tail -2 rec.txt
show dbustell health notify.json
fields notify.json
echo "== watched live"
( sleep 1.5; poke "watched" ) & timeout -s INT 4 dbussee watch --service $N > watch.txt 2>&1; echo "(watch exit $?, $(grep -cE 'Notify|Ping' watch.txt) lines of the call)"
echo "== a ring fired by an error"
dbussee record --all --ring 60 --on-error --duration 0 --out caught.json > rec6.txt 2>&1 & R=$!
sleep 3
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus GetNameOwner s no.such.name 2>&1 | head -1
wait $R; echo "(record exit $?)"; tail -1 rec6.txt
python3 -c "
import json, sys
for r in json.load(open(sys.argv[1]))['records']:
    if r['member'] == 'ring':
        print('fired by:', dict((k, v) for k, v in r['payload']['map'])['fired_by'])" caught.json
echo "== calls timed from both ends"
show dbusdo call $N $P $C
dbussee --quiet record --service $N --duration 8 --out rec.json & R=$!
sleep 2; dbusdo --out acts.json call --repeat 200 $N $P $C; wait $R
dbustell timing rec.json --caller acts.json | head -5
echo "== replayed"
dbussee --quiet record --service $N --bodies raw --duration 6 --out raw.json & R=$!
sleep 2; dbusdo --quiet call --repeat 5 $N $P $C; wait $R
show dbusdo replay raw.json
echo "== a program behind the relay"
if [ "$N" = org.freedesktop.Notifications ]; then
  show dbusdo --out relayed.json relay notify-send "lamco-dbus-tools" "through the relay"
else
  show dbusdo --out relayed.json relay busctl --user call $N $P org.freedesktop.DBus.Peer Ping
fi
dbustell timing relayed.json | grep -E 'Notify|Ping|calls asked'
cd /; rm -rf $D
