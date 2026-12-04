#!/bin/bash
# The page as run: Two trees of the system bus's files, before and after a
# made-up backup package, each read with audit collect; the two compared;
# what one user may do asked of the files and then of both real daemons.
# Argument: The directory of the toolkit's binaries. Collections go in out/.
set -u
B=${1:?the binaries}
here=$(cd "$(dirname "$0")" && pwd)
O=$here/out
rm -rf $O; mkdir -p $O
D=$(mktemp -d /var/tmp/package.XXXXXX)
export PATH=$B:$PATH
show() { echo "\$ $*"; "$@"; echo "(exit $?)"; }
tree() {
  local r=$D/$1
  mkdir -p $r/usr/share/dbus-1/system.d $r/usr/share/dbus-1/system-services $r/etc
  cp /usr/share/dbus-1/system.conf $r/usr/share/dbus-1/
  printf 'root:x:0:0:root:/root:/bin/sh\nmessagebus:x:100:100::/nonexistent:/usr/sbin/nologin\nalice:x:1000:1000::/home/alice:/bin/sh\n' > $r/etc/passwd
  printf 'root:x:0:\nmessagebus:x:100:\nalice:x:1000:\n' > $r/etc/group
  cp $here/before/*.conf $r/usr/share/dbus-1/system.d/
}
tree before
tree after
cp $here/package/*.conf $D/after/usr/share/dbus-1/system.d/
cp $here/package/*.service $D/after/usr/share/dbus-1/system-services/
cd $O
show dbussee --quiet audit collect --root $D/before --no-bus --out before.json
show dbussee --quiet audit collect --root $D/after --no-bus --out after.json
show dbustell audit after.json --baseline before.json --sarif audit.sarif
show jq -r '.runs[0].results[] | [.ruleId, .baselineState] | @tsv' audit.sarif
show dbustell policy after.json --user alice --call com.example.Backup com.example.Backup Erase
show dbustell policy before.json --user alice --call com.example.Backup com.example.Backup Erase
show dbustell policy after.json --user alice --own com.example.Backup
cd $here/package
show dbusdo policy probe --base system --implementation daemon --probe "call com.example.Backup com.example.Backup Erase" --probe "own com.example.Backup" com.example.Backup.conf
rm -rf $D
