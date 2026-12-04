#!/bin/bash
# --refuse where bpf isn't among the kernel's active security modules: The
# kernel part, run as the test user with CAP_BPF and CAP_PERFMON through
# setpriv, asked to refuse a slice's connections to a private bus. It can't
# attach the refusal, so it must stop as it starts and say why, leaving no
# hooks behind. Then the same without --refuse, which must run. Run as the
# test user with sudo, the static binaries in $B. Nothing is installed.
set -u
B=${B:?the directory of the static binaries}
D=/var/tmp/nobpf
rm -rf $D; mkdir -p $D
. /etc/os-release
echo "== $PRETTY_NAME, kernel $(uname -r)"
echo "== active security modules: $(cat /sys/kernel/security/lsm)"
echo "== /sys/fs/bpf before: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
python3 -c "
import socket, sys
s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(8)
while True:
    c, _ = s.accept(); c.close()
" $D/bus.sock &
LISTENER=$!
sleep 0.5
run() {
  sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
    --inh-caps=-all,+bpf,+perfmon --ambient-caps=-all,+bpf,+perfmon --bounding-set=-all,+bpf,+perfmon \
    --no-new-privs $B/dbuskeep kernel --socket $D/kernel.sock "$@"
}
echo "== with --refuse"
timeout 30 bash -c "$(declare -f run); B=$B D=$D run --refuse /user.slice=$D/bus.sock" > $D/refuse.txt 2>&1
echo "exit $?"
cat $D/refuse.txt
echo "running afterwards: $(pgrep -fc "[d]buskeep kernel --socket $D/kernel.sock"), socket: $([ -S $D/kernel.sock ] && echo left || echo none)"
echo "/sys/fs/bpf: $(sudo -n ls -A /sys/fs/bpf | wc -l) entries"
echo "== without --refuse"
run > $D/plain.txt 2>&1 &
for i in $(seq 1 100); do [ -S $D/kernel.sock ] && break; sleep 0.1; done
LAMCO_DBUS_TOOLS_KERNEL_SOCKET=$D/kernel.sock $B/dbuskeep kernel-status
pkill -TERM -u "$(id -u)" -f "dbuskeep kernel --socket $D/kernel.sock"
sleep 1
head -2 $D/plain.txt
kill $LISTENER 2>/dev/null
rm -rf $D
echo "== after: /sys/fs/bpf $(sudo -n ls -A /sys/fs/bpf | wc -l) entries; left: $(pgrep -fc '[d]buskeep kernel') processes"
