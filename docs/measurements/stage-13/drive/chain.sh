#!/bin/bash
# The how-to's chain as run: The same lamp on a private bus, one dbusdo run.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
D=$(mktemp -d /var/tmp/drive.XXXXXX)
mkdir -p $D/services
printf '[D-BUS Service]\nName=com.example.Lamp\nExec=/usr/bin/python3 %s/lamp.py\n' "$here" > $D/services/com.example.Lamp.service
cat > $D/bus.conf <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus.sock</listen><auth>EXTERNAL</auth>
<servicedir>$D/services</servicedir>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file=$D/bus.conf --fork --print-pid > $D/bus.pid
export PATH=$B:$PATH DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus.sock
echo '$ dbusdo --out acts.json start com.example.Lamp set com.example.Lamp /com/example/Lamp com.example.Lamp.Brightness u 7 pause 1 soft own com.example.Lamp 1'
dbusdo --out $D/acts.json start com.example.Lamp set com.example.Lamp /com/example/Lamp com.example.Lamp.Brightness u 7 pause 1 soft own com.example.Lamp 1
echo "(exit $?)"
python3 -c "
import json,sys
c=json.load(open(sys.argv[1]))
for r in c['records']:
    if r['mechanism_id']=='driver-acts':
        d=dict(r['payload']['map'])
        print(r['member'], json.dumps(d.get('outcome') or d.get('reply'))[:80])
" $D/acts.json
kill "$(cat $D/bus.pid)"
rm -rf $D
