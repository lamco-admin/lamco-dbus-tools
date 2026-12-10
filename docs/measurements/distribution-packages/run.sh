#!/bin/bash
# dbussee check on the session bus of a fresh container of each distribution,
# with its dbus package as its archive has it that day: What the toolkit says
# of a distribution's package whose upstream version predates a fix it may
# carry. Arguments: A static dbussee, and the container images to run.
set -u
B=${1:?a static dbussee}
shift
inner='
set -u
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends dbus-daemon dbus-bin >/dev/null 2>&1
. /etc/os-release; echo "$PRETTY_NAME"
dpkg-query -W -f "\${Package} \${Version}\n" dbus-daemon libdbus-1-3
dbus-run-session -- /b/dbussee check 2>&1 | awk "/^[A-Z]+-[0-9]+ / { on = 1 } on || /^Bus|^    |^Findings/ { print }"
'
for image in "$@"; do
  echo "== $image"
  podman run --rm -v "$B":/b/dbussee:ro "$image" bash -c "$inner"
done
