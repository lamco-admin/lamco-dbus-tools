#!/bin/bash
# Waits for the RDP client, then runs the desktop measurement on the test user's session bus.
cd /var/tmp/dbus-vm110
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
L=$(./dbussee --json bus | python3 -c 'import json,sys
c=json.load(sys.stdin)
r=[x for x in c["records"] if x["member"]=="driver_process"][0]
print(next(iter(dict(r["payload"]["map"])["pid"].values())))')
[ -n "$L" ] || { echo "the bus process could not be read"; exit 1; }
export BUS_PID=$(pgrep -P "$L" -x dbus-broker || echo "$L")
echo "launcher $L, bus $BUS_PID: $(tr '\0' ' ' < /proc/$BUS_PID/cmdline | cut -c1-60)"
until [ -n "$(ss -Htn state established '( sport = :3389 )')" ]; do sleep 5; done
echo "start $(date -u +%FT%TZ)"
./desktop.sh ./dbussee /var/tmp/dbus-vm110/out 120 600 > result.json 2> result.err
echo "end $(date -u +%FT%TZ) exit $?"
