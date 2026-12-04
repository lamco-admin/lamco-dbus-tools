#!/bin/bash
# What a monitor on dbus-broker sees of calls an xdg-dbus-proxy filter hides or denies.
cd /var/tmp/bb && mkdir -p px && cd px
export XDG_RUNTIME_DIR=/run/user/$(id -u); export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
B=/var/tmp/bb/busbench; SOCK=/var/tmp/bb/px/bus.sock; A=unix:path=$SOCK; PA=unix:path=/var/tmp/bb/px/proxy.sock
cat > bus.conf <<XML
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>$A</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
XML
rm -f $SOCK proxy.sock
systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $SOCK dbus-broker-launch --scope user --config-file /var/tmp/bb/px/bus.conf > bus.log 2>&1 & BP=$!
sleep 0.7; $B svc $A > svc.log 2>&1 & SP=$!; sleep 0.8
busctl --address=$A monitor --json=short > mon.json 2> mon.err & MP=$!; sleep 0.8
xdg-dbus-proxy $A /var/tmp/bb/px/proxy.sock --filter --log --see=com.example.Seen --talk=com.example.Talk > proxy.log 2>&1 & XP=$!; sleep 0.8
echo "through the proxy:"
for t in "probe $PA com.example.Svc com.example.Svc Echo" "names $PA"; do printf '  %-52s %s\n' "$t" "$(timeout 8 $B $t 2>&1 | head -3 | tr '\n' ' ' | cut -c1-150)"; done
echo "direct, for comparison:"; printf '  %-52s %s\n' "names" "$(timeout 8 $B names $A 2>&1 | head -2 | tr '\n' ' ' | cut -c1-150)"
sleep 0.5; kill $XP $MP $SP 2>/dev/null; pkill -P $BP; kill $BP 2>/dev/null; wait 2>/dev/null
echo "proxy log:"; grep -v '^$' proxy.log | head -14 | cut -c1-150
echo "monitor saw: $(wc -l < mon.json) messages; members:"; python3 - <<'PY'
import json,collections
c=collections.Counter()
for l in open("mon.json"):
    try: m=json.loads(l)
    except Exception: continue
    c[(m.get("type"), m.get("member") or m.get("error_name") or "", m.get("destination") or "")]+=1
for k,v in sorted(c.items(), key=lambda x:-x[1])[:18]: print("  ",v,k)
PY
