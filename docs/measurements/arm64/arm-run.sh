#!/bin/bash
# The kernel part on an emulated arm64 machine: Through setpriv with CAP_BPF
# and CAP_PERFMON, the split at every socket on private buses, and the hooks'
# cost to sockets that aren't a bus's, with them and without. The build's
# tree is at the path it was built at, $W. Everything it starts it stops.
set -u
W=/var/tmp/s3/arm
B=$W/target/aarch64-unknown-linux-musl/release
TEST=$(ls $B/deps/integration-* | grep -v '\.d$' | head -1)
K=/var/tmp/karm; rm -rf $K; mkdir -p $K $W/target/tmp
. /etc/os-release
echo "== $PRETTY_NAME, kernel $(uname -r), $(uname -m), $(nproc) CPUs, emulated"
echo "== active security modules: $(cat /sys/kernel/security/lsm)"
echo "== BTF: $(ls /sys/kernel/btf/vmlinux 2>&1)"
command -v dbus-daemon >/dev/null && echo "== $(dbus-daemon --version | head -1)"
command -v dbus-broker-launch >/dev/null && echo "== dbus-broker: $(dbus-broker --version 2>&1 | head -1)"
export LAMCO_DBUS_TOOLS_TEST_COST_N=20000
cost() { for i in 1 2 3; do $TEST --exact kernel::write_and_read_on_sockets_that_are_not_a_bus --nocapture 2>&1 | grep '^RAN'; done; }
echo "== cost, without hooks"; cost
sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
  --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
  --no-new-privs $B/dbuskeep kernel --socket $K/kernel.sock > $K/service.log 2>&1 &
for i in $(seq 1 3000); do [ -S $K/kernel.sock ] && break; sleep 0.1; done
head -2 $K/service.log
export LAMCO_DBUS_TOOLS_KERNEL_SOCKET=$K/kernel.sock LAMCO_DBUS_TOOLS_TEST_KERNEL_SOCKET=$K/kernel.sock
echo "== the split at every socket"
missing=""; command -v dbus-broker-launch >/dev/null || missing=dbus-broker
LAMCO_DBUS_TOOLS_ALLOW_MISSING=$missing $TEST kernel::split --nocapture --test-threads 1 2>&1 | grep -E '^(RAN|NOT RUN)|panicked|test result' | cut -c1-220
echo "== cost, with hooks loaded"; cost
$B/dbuskeep kernel-status
pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $K/kernel.sock"; sleep 2
rm -rf $K
echo "== left: $(pgrep -c dbuskeep) processes, /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
