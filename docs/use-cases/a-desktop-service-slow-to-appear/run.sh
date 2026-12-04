#!/bin/bash
# The use case's run, as the test user in a GNOME session on Debian 13 (VM
# 128), with the toolkit's static binaries in $B. It installs a made-up
# session service the way a package would, started by the service manager
# when it's first called, and removes it at the end.
set -u
B=${B:?the directory of the static binaries}
here=$(cd "$(dirname "$0")" && pwd)
D=/var/tmp/previewer
rm -rf $D; mkdir -p $D
cp $here/previewer.py $D/
export PATH=$B:$PATH
SVC=$HOME/.local/share/dbus-1/services/com.example.Previewer.service
UNIT=$HOME/.config/systemd/user/com-example-previewer.service
mkdir -p "$(dirname $SVC)" "$(dirname $UNIT)"
cat > $SVC <<S
[D-BUS Service]
Name=com.example.Previewer
Exec=/bin/false
SystemdService=com-example-previewer.service
S
cat > $UNIT <<S
[Unit]
Description=Example previewer
[Service]
Type=dbus
BusName=com.example.Previewer
Environment=LOAD_SECONDS=2.5
ExecStart=/usr/bin/python3 $D/previewer.py
S
systemctl --user daemon-reload
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
sleep 1

ping() {
  local t0 t1
  t0=$(date +%s%N)
  busctl --user call com.example.Previewer /preview com.example.Previewer Ping > /dev/null
  t1=$(date +%s%N)
  echo "Ping: $(( (t1 - t0) / 1000000 )) ms"
}

echo "== the session bus, before"
dbussee check > $D/check.txt; echo "check exit $?"; cat $D/check.txt
dbussee names > $D/names.txt; echo "names exit $?"
grep -n 'com.example\|ACTIVATABLE\|^NAME' $D/names.txt

echo "== the symptom, recorded"
dbussee --quiet record --all --duration 10 --out $D/rec.json &
REC=$!
sleep 2
ping; ping
wait $REC
dbustell activation $D/rec.json > $D/activation.txt; cat $D/activation.txt
dbustell findings $D/rec.json > $D/findings.txt; grep -E 'ACT-|^[A-Z]{3,5}-[0-9]' $D/findings.txt | head -20
python3 - $D/rec.json <<'PY' | tee $D/units.txt
import json, sys
c = json.load(open(sys.argv[1]))
def plain(n):
    # A record's payload, from the capture format's typed values.
    (k, v), = n.items()
    if k == "map":
        return {key: plain(val) for key, val in v}
    if k == "list":
        return [plain(x) for x in v]
    return v
for r in c["records"]:
    if r["mechanism_id"] != "host-units":
        continue
    p = plain(r["payload"])
    if r["member"] == "unit":
        st = p["state"]
        print(f"host-units unit {p['unit']}: {st.get('ActiveState')} ({st.get('SubState')}), result {st.get('Result')}")
    else:
        for u in p["units"]:
            st = u["state"]
            print(f"host-units meant for {p['name']}: {u['asked']} {st.get('LoadState')}")
PY

echo "== without recording"
dbussee journal --since 2m > $D/journal.txt; echo "journal exit $?"; grep -i 'previewer\|Activat' $D/journal.txt | head -20

echo "== the name now"
dbussee names | grep -n 'com.example' 

systemctl --user stop com-example-previewer.service
rm -f $SVC $UNIT
systemctl --user daemon-reload
busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
echo "== left: $(pgrep -u "$(id -u)" -f previewer.py | wc -l) processes, unit $(systemctl --user list-unit-files 'com-example*' --no-legend | wc -l)"
