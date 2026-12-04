#!/bin/bash
# Stage 11 on one machine: The kernel part loaded with two capabilities, a
# call split at every socket it crosses, what the hooks cost sockets that
# aren't a bus's, and a connection refused. Run as the test user on a test VM,
# with the build's tree copied to the same path it
# was built at (the test program names its binaries by path). Argument: The
# target the build is for, x86_64-unknown-linux-musl or
# aarch64-unknown-linux-musl. Everything it starts it stops, and the last
# lines show nothing of it is left.
set -u
W=$HOME/lamco-dbus-tools
T=${1:?the target triple}
B=$W/target/$T/release
TEST=$(ls $B/deps/integration-* | grep -v '\.d$' | head -1)
K=/var/tmp/k11
mkdir -p $K/keep $W/target/tmp
export PATH=$B:$PATH
. /etc/os-release
echo "== $PRETTY_NAME, kernel $(uname -r), $(uname -m), $(nproc) CPUs"
echo "== active security modules: $(cat /sys/kernel/security/lsm)"
command -v dbus-daemon >/dev/null && echo "== $(dbus-daemon --version | head -1)"
command -v dbus-broker >/dev/null && echo "== $(dbus-broker --version 2>&1 | head -1)"

cost() {
  for i in 1 2 3; do
    $TEST --exact kernel::write_and_read_on_sockets_that_are_not_a_bus --nocapture 2>&1 | grep '^RAN'
  done
}

# The service runs as the test user with exactly CAP_BPF and CAP_PERFMON, ambient and
# in its bounding set, through setpriv: A systemd unit would do the same, but
# SELinux won't let a service run a program from a home directory (Fedora's
# 203/EXEC), and the result must be the same on every machine.
start() {
  sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
    --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
    --no-new-privs $B/dbuskeep kernel --socket $K/kernel.sock "$@" > $K/service.log 2>&1 &
  SERVICE=$!
  # Loading takes a second on hardware and minutes under emulation.
  for i in $(seq 1 3000); do [ -S $K/kernel.sock ] && break; kill -0 $SERVICE 2>/dev/null || break; sleep 0.1; done
  local pid; pid=$(pgrep -u "$(id -u)" -f "dbuskeep kernel --socket $K/kernel.sock" | head -1)
  if [ -n "$pid" ]; then
    echo "-- dbuskeep kernel: running, process $pid as $(ps -o user= -p "$pid"), $(grep CapEff /proc/"$pid"/status)"
  else
    echo "-- dbuskeep kernel: not running"
  fi
  head -3 $K/service.log
}

stop() {
  pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $K/kernel.sock"
  wait "$SERVICE" 2>/dev/null
  rm -f $K/kernel.sock
}

BPFFS_BEFORE=$(sudo -n ls -A /sys/fs/bpf 2>/dev/null | tr '\n' ' ')
echo "== /sys/fs/bpf before: [$BPFFS_BEFORE]"
echo "== cost, without hooks"
cost
echo "== the kernel part, recording"
start
export LAMCO_DBUS_TOOLS_KERNEL_SOCKET=$K/kernel.sock LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET=$K/kernel.sock
echo "== a call split at every socket"
LAMCO_DBUS_TOOLS_ALLOW_MISSING=dbus-broker,dbus-daemon LAMCO_DBUS_TOOLS_TEST_KEEP_DIR=$K/keep $TEST kernel::split --nocapture --test-threads 1 2>&1 | grep -E '^(RAN|NOT RUN)|panicked|test result|left|right'
for kind in dbus-daemon dbus-broker; do
  [ -f $K/keep/split-$kind-rec.json ] && dbustell timing $K/keep/split-$kind-rec.json --caller $K/keep/split-$kind-acts.json --split > $K/keep/split-$kind.txt
done
echo "== cost, with hooks loaded"
cost
dbuskeep kernel-status
stop

if ! grep -qw bpf /sys/kernel/security/lsm; then
  echo "== a connection refused: NOT RUN, bpf isn't among this kernel's active security modules, and it's left so"
else
echo "== a connection refused"
# The refusal is at connect, whatever listens, so the bus here is any
# listening socket: One that accepts and closes.
python3 -c "
import socket, sys
s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(8)
while True:
    c, _ = s.accept(); c.close()
" $K/refuse-bus &
LISTENER=$!
sleep 0.5
systemd-run --user --quiet --scope --slice=k11 --unit=k11-holder -- sleep 120 &
sleep 1
CG=$(systemctl --user show -p ControlGroup --value k11.slice)
echo "-- the rule: $CG may not connect to $K/refuse-bus"
start --refuse "$CG=$K/refuse-bus"
echo "-- outside the slice: $(python3 -c "
import socket, sys
s = socket.socket(socket.AF_UNIX)
try:
    s.connect(sys.argv[1]); print('connected')
except OSError as e:
    print('refused:', e); sys.exit(1)
" $K/refuse-bus)"
echo "-- inside the slice: $(systemd-run --user --quiet --scope --slice=k11 -- python3 -c "
import socket, sys
s = socket.socket(socket.AF_UNIX)
try:
    s.connect(sys.argv[1]); print('connected')
except OSError as e:
    print('refused:', e); sys.exit(1)
" $K/refuse-bus)"
python3 - "$K" <<'PY'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1] + "/kernel.sock")
s.sendall(json.dumps({"ask": "events", "bus_path": sys.argv[1] + "/refuse-bus"}).encode() + b"\n")
lines = s.makefile().read().splitlines()
events = [json.loads(l) for l in lines[1:]]
refused = [e for e in events if e["kind"] == "refused"]
print("-- the kernel part's events of that bus:", len(events), "of them refusals:", len(refused),
      "by", sorted({e["pid"] for e in refused}))
PY
stop
kill "$LISTENER" 2>/dev/null
systemctl --user stop k11-holder.scope k11.slice 2>/dev/null
wait 2>/dev/null
fi

echo "== left behind"
if command -v bpftool >/dev/null || [ -x /usr/sbin/bpftool ]; then
  echo "-- programs of ours loaded: $(sudo -n bpftool prog list 2>/dev/null | grep -cE 'name (send_entry|send_exit|recv_entry|recv_exit|refuse) ')"
else
  echo "-- bpftool isn't here; the unit is gone and /sys/fs/bpf is as it was"
fi
echo "-- /sys/fs/bpf after: [$(sudo -n ls -A /sys/fs/bpf 2>/dev/null | tr '\n' ' ')], before: [$BPFFS_BEFORE]"
busctl --system list --no-pager >/dev/null && echo "-- the system bus answers a connection"
busctl --user list --no-pager >/dev/null && echo "-- the session bus answers a connection"
pgrep -u "$(id -u)" -f "dbuskeep kernel" | wc -l
systemctl --user list-units --all --no-legend 'k11*' | wc -l
pgrep -u "$(id -u)" -f "dbuskeep kernel|$K/refuse-bus" | wc -l
