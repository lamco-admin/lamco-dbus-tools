#!/bin/sh
# The CI job of the catalog's project, under dbus-run-session: Start the
# version built, hold it to the stored interface, and try an old client.
# usage: dbus-run-session -- ./ci.sh VERSION
VERSION=$1
python3 catalog.py "$VERSION" &
for i in $(seq 1 50); do busctl --user status com.example.Catalog >/dev/null 2>&1 && break; sleep 0.1; done
echo "== an old client, as written for version 1"
gdbus call --session --dest com.example.Catalog --object-path /com/example/Catalog --method com.example.Catalog.Lookup widget 2>&1
echo "== the interface held to the stored one"
dbussee --quiet --out "live-v$VERSION.json" introspect com.example.Catalog
dbustell drift com.example.Catalog.xml "live-v$VERSION.json" --junit "drift-v$VERSION.xml"
echo "dbustell drift exit $?"
