#!/bin/bash
# The page as run: A copy of this machine's bus configuration with the
# printer's file added, audited; one question asked of the files; and the
# file, then its fix, given to both real daemons with the probes in
# probes.txt. Argument: The directory of the toolkit's binaries;
# LAMCO_DBUS_BROKER_DIR names an unpacked dbus-broker when it isn't
# installed. Outputs are written beside this script.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
D=$(mktemp -d /var/tmp/policy.XXXXXX)
export PATH=$B:$PATH
if [ -n "${LAMCO_DBUS_BROKER_DIR:-}" ]; then export PATH=$PATH:$LAMCO_DBUS_BROKER_DIR; fi
mkdir -p $D/root/usr/share $D/root/etc
cp -r /usr/share/dbus-1 $D/root/usr/share/
cp -r /etc/dbus-1 $D/root/etc/ 2>/dev/null
cp /etc/passwd /etc/group $D/root/etc/
cp $here/com.example.Printer.conf $D/root/usr/share/dbus-1/system.d/
cd $D
dbussee --quiet audit collect --root root --no-score --no-bus --out audit.json
dbustell audit audit.json | grep 'POL-004.*com.example.Printer' > $here/pol004.txt
echo "$(dbustell audit audit.json | grep -c '^POL-004') files read differently, the printer's among them"
dbustell policy audit.json --user $(id -un) --call com.example.Printer - Reset > $here/policy.txt
cd $here
for f in com.example.Printer.conf com.example.Printer.fixed.conf; do
  dbusdo policy probe --base system --probes probes.txt $f > probe-$f.txt 2>&1
done
rm -rf $D
