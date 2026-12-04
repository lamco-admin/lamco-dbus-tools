#!/bin/sh
cd /var/tmp/lamco
export XDG_RUNTIME_DIR=/run/user/1000 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus
./dbussee audit collect --out audit-system.json > audit-system.txt 2>&1
./dbussee audit collect --session --out audit-session.json > audit-session.txt 2>&1
./dbustell audit audit-system.json --sarif audit-system.sarif > /dev/null 2>&1
: > oracle.txt
for f in oracle/*.conf; do b=${f%.conf}; base=open; grep -q 'base: system' $b.probes && base=system
  echo "=== $(basename $b)" >> oracle.txt
  timeout 60 ./dbusdo policy probe --implementation broker --base $base --probes $b.probes $f >> oracle.txt 2>&1; echo "exit $?" >> oracle.txt; done
echo done
