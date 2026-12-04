#!/bin/bash
# The README's first five minutes, as run on a desktop's own session bus:
# Read-only; dbussee starts nothing, and the recording lasts five seconds.
# Argument: The directory of the toolkit's binaries.
set -u
export PATH=${1:?the binaries}:$PATH
here=$(cd "$(dirname "$0")" && pwd)
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
cd $here
show dbussee bus
show dbussee check
( sleep 1; echo "\$ dbusdo call --repeat 50 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner s org.freedesktop.DBus"
  dbusdo call --repeat 50 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner s org.freedesktop.DBus ) &
show dbussee record --all --duration 5 --out first.json
wait
show dbustell health first.json
show dbustell timing first.json --by method
rm -f first.json
