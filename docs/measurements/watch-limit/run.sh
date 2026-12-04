#!/bin/bash
# The kernel part's per-user limit on watched buses, against the loaded part:
# As an ordinary user, ten sockets of the user's own, each asked to be
# watched. The first eight are granted and the rest refused; asking again for
# one already watched is granted, since it adds nothing.
# usage: watch-limit.sh TARBALL   (run as a user who may sudo)
set -u
W=/var/tmp/ldt-kw; rm -rf "$W"; mkdir -p "$W"; tar -xzf "$1" -C "$W"; D=$(echo "$W"/lamco-dbus-tools-*)
sudo install -m 755 "$D/dbuskeep" /usr/bin/dbuskeep
sudo install -m 644 "$D/packaging/systemd/system/dbuskeep-kernel.service" /usr/lib/systemd/system/
if command -v restorecon >/dev/null; then sudo restorecon /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service; fi
sudo systemctl daemon-reload; sudo systemctl start dbuskeep-kernel
for _ in $(seq 60); do [ -S /run/lamco-dbus-tools/keep/kernel.sock ] && break; sleep 1; done
"$D/dbuskeep" --version; "$D/dbuskeep" kernel-status | cut -c1-120
python3 - "$W" <<'PY'
import json, os, socket, sys
w = sys.argv[1]
held = []
for i in range(10):
    p = f"{w}/s{i}.sock"
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM); s.bind(p); s.listen(1); held.append(s)
def ask(path):
    c = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    c.connect("/run/lamco-dbus-tools/keep/kernel.sock")
    c.sendall((json.dumps({"ask": "watch", "bus_path": path}) + "\n").encode())
    line = c.makefile().readline(); c.close()
    return json.loads(line)
for i in range(10):
    r = ask(f"{w}/s{i}.sock")
    print(f"watch s{i}: {'granted' if r.get('ok') else 'refused: ' + (r.get('refused') or '')}")
r = ask(f"{w}/s0.sock")
print(f"watch s0 again: {'granted' if r.get('ok') else 'refused: ' + (r.get('refused') or '')}")
PY
"$D/dbuskeep" kernel-status | cut -c1-120
sudo systemctl stop dbuskeep-kernel
sudo rm -f /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service; sudo rm -rf /run/lamco-dbus-tools
sudo systemctl daemon-reload; rm -rf "$W"
for f in /usr/bin/dbuskeep /usr/lib/systemd/system/dbuskeep-kernel.service; do [ -e "$f" ] && echo "still there: $f" || echo "gone: $f"; done
