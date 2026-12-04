#!/bin/bash
# An SELinux refusal of a D-Bus message, and what the toolkit makes of it:
# The system bus recorded as root while asker.py calls logind from sockets
# labelled with two confined domains, one the policy lets through and one it
# doesn't. No policy is changed: A process may label the sockets it makes.
# Run as the test user with sudo on Fedora with SELinux enforcing, with the
# static binaries in $B.
set -u
B=${B:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
D=/var/tmp/selinux; sudo -n rm -rf $D; mkdir -p $D
echo "== $(. /etc/os-release; echo $PRETTY_NAME), SELinux $(getenforce)"
sudo -n $B/dbussee --quiet record --bus system --all --duration 6 --out $D/rec.json &
REC=$!; sleep 2
for t in sshd_t cupsd_t; do
  echo "-- the socket labelled $t:"
  sudo -n python3 $here/asker.py system_u:system_r:$t:s0 org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.DBus.Peer.Ping
done
wait $REC
sudo -n chmod a+r $D/rec.json
echo "== dbustell errors"
$B/dbustell errors $D/rec.json
echo "== dbustell findings"
$B/dbustell findings $D/rec.json | grep -vE '^ +Records' | head -20
echo "== the journal lines the recording kept that bear on it"
python3 - $D/rec.json <<'PY'
import json, sys
def plain(n):
    if not isinstance(n, dict): return None
    (k, v), = n.items()
    return {a: plain(b) for a, b in v} if k == "map" else [plain(x) for x in v] if k == "list" else v
for r in json.load(open(sys.argv[1]))["records"]:
    if r["mechanism_id"] == "host-journal":
        p = plain(r["payload"])
        if "denied" in (p.get("message") or "") or "AVC" in (p.get("message") or ""):
            print(" ", p.get("from"), "|", (p.get("message") or "")[:200])
PY
echo "== dbussee journal --since 2m on the system bus, its lines about the refusal"
sudo -n $B/dbussee --bus system journal --since 2m | grep -iE 'denied|avc' | cut -c1-220
sudo -n rm -rf $D
