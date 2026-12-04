#!/bin/sh
# The CI job: Run under dbus-run-session, so it has a bus of its own.
# usage: dbus-run-session -- ./ci.sh VERSION
VERSION=$1
python3 catalog.py "$VERSION" &
for i in $(seq 1 50); do busctl --user status com.example.Catalog >/dev/null 2>&1 && break; sleep 0.1; done
dbussee --quiet record --service com.example.Catalog --duration 4 --out "rec-v$VERSION.json" &
RECORDER=$!
sleep 0.5
dbusdo --out "acts-v$VERSION.json" call --repeat 500 --max-p99 10 \
  com.example.Catalog /com/example/Catalog com.example.Catalog.Lookup s widget
CALLED=$?
wait $RECORDER
dbustell timing "rec-v$VERSION.json" --by method --max-p99 10 --junit "timing-v$VERSION.xml"
TOLD=$?
# The recording's health and findings as JUnit reports beside the timing,
# and the signals it saw, the busiest first.
# A problem fails its case in the report, which the CI system reads; the
# commands themselves did their job and exit 0.
dbustell health "rec-v$VERSION.json" --junit "health-v$VERSION.xml" >/dev/null
dbustell findings "rec-v$VERSION.json" --junit "findings-v$VERSION.xml" >/dev/null
dbustell signals "rec-v$VERSION.json" --top 3
echo "dbusdo exit $CALLED, dbustell timing exit $TOLD"
[ "$CALLED" -eq 0 ] && [ "$TOLD" -eq 0 ]
