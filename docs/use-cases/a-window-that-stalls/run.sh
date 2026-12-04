#!/bin/bash
# The page as run, on a bus of its own: dbus-run-session -- ./run.sh BIN,
# BIN the directory of the toolkit's binaries. The window is opened three
# times: Once with a recording of the whole stall, once looked at 7 seconds
# in, and once with a ring running before it. Outputs are written beside
# this script; the captures go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
export PATH=$B:$PATH
python3 $here/services.py thumbs & T=$!
python3 $here/services.py viewer & V=$!
for i in $(seq 1 50); do busctl --user status com.example.Viewer >/dev/null 2>&1 && busctl --user status com.example.Thumbs >/dev/null 2>&1 && break; sleep 0.1; done
open_window() {
  local t0=$(date +%s.%N)
  gdbus call --session --dest com.example.Viewer --object-path /com/example/Viewer --method com.example.Viewer.Open photo.jpg
  python3 -c "import sys; print(f'the window waited {float(sys.argv[2]) - float(sys.argv[1]):.1f} s')" $t0 $(date +%s.%N)
}
# The whole stall.
dbussee --quiet record --all --no-host --duration 18 --out $O/whole.json & R=$!
sleep 0.5
open_window > $here/window.txt
wait $R
dbustell timing $O/whole.json --by method > $here/timing.txt
dbustell errors $O/whole.json > $here/errors.txt
# A look 7 seconds into it.
open_window > /dev/null & W=$!
sleep 7
dbussee pending --all --duration 3 > $here/pending-live.txt
wait $W
# A ring, running before it.
dbussee --quiet record --all --no-host --ring 60 --on-pending 5000 --after 2 --duration 90 --out $O/caught.json & R=$!
sleep 1
open_window > /dev/null
wait $R
dbustell pending $O/caught.json > $here/pending-caught.txt
dbustell findings $O/caught.json > $here/findings.txt
kill $T $V
