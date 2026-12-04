#!/bin/bash
# The hooks' cost to sockets that aren't a bus's, before and after the check
# of an address's length (2026-12-02): Each build's own test, run with no
# hooks loaded and then with that build's hooks loaded, as the user with
# CAP_BPF and CAP_PERFMON through setpriv, the user's session bus watched.
# Arguments: The release directories of the two builds, before and after,
# each in the tree it was built in. LAMCO_DBUS_BROKER_DIR names an unpacked
# dbus-broker for the split tests on it. Run as the test user with sudo; nothing
# is installed, and the last lines show nothing of it is left.
set -u
K=/var/tmp/kcost
mkdir -p $K
. /etc/os-release
echo "== $PRETTY_NAME, kernel $(uname -r), $(nproc) CPUs"
echo "== /sys/fs/bpf before: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
# The host isn't quiet, so each repetition runs both builds, each without
# hooks and then with its own, and the five repetitions are set side by side.
once() {
  "$1" --exact kernel::write_and_read_on_sockets_that_are_not_a_bus --nocapture 2>&1 | grep '^RAN' | cut -d: -f3 | cut -d';' -f1
}
start() {
  sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
    --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
    --no-new-privs "$1/dbuskeep" kernel --socket $K/kernel.sock > $K/service.log 2>&1 &
  for i in $(seq 1 100); do [ -S $K/kernel.sock ] && break; sleep 0.1; done
  python3 - $K/kernel.sock /run/user/$(id -u)/bus <<'PY'
import json, socket, sys
s = socket.socket(socket.AF_UNIX); s.connect(sys.argv[1])
s.sendall(json.dumps({"ask": "watch", "bus_path": sys.argv[2]}).encode() + b"\n")
assert json.loads(s.makefile().readline())["ok"], "the session bus watched"
PY
}
stop() {
  pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $K/kernel.sock"
  sleep 1
  rm -f $K/kernel.sock
}
name() { basename "$(dirname "$(dirname "$(dirname "$1")")")"; }
testof() { ls "$1"/deps/integration-* | grep -v '\.d$' | head -1; }
for rep in 1 2 3 4 5; do
  for build in "$@"; do
    t=$(testof "$build")
    echo "rep $rep $(name "$build") off:$(once "$t")"
    start "$build"
    echo "rep $rep $(name "$build") on: $(once "$t")"
    stop
  done
done
for build in "$@"; do
  echo "== $(name "$build"): the split at every socket"
  start "$build"
  LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET=$K/kernel.sock LAMCO_DBUS_BROKER_DIR=${LAMCO_DBUS_BROKER_DIR:-} \
    "$(testof "$build")" kernel::split --nocapture --test-threads 1 2>&1 | grep -E '^(RAN|NOT RUN)|panicked|test result' | cut -c1-160
  stop
done
rm -rf $K
echo "== /sys/fs/bpf after: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries; left: $(pgrep -fc '[d]buskeep kernel') processes"
