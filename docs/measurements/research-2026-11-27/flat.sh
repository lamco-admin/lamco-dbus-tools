#!/bin/bash
# A running Flatpak application's D-Bus proxy, seen from files, from /proc, from inside, and replayed.
export XDG_RUNTIME_DIR=/run/user/$(id -u); export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
W=/var/tmp/fl; B=$W/busbench; S=$W/busbench-static; APP=org.gnome.TextEditor; cd $W
state() { flatpak list --user --columns=application,branch; echo ---sys; flatpak list --system --columns=application,branch; echo ---remotes; flatpak remotes --columns=name,options; echo ---ovr; flatpak override --user --show; flatpak override --show 2>&1; echo ---var; ls ~/.var/app 2>/dev/null; echo ---share; ls ~/.local/share/flatpak 2>/dev/null; }
case "$1" in
before) state > before.txt; df -h / | tail -1; cat /proc/sys/kernel/yama/ptrace_scope ;;
install)
  flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo 2>&1 | tail -1
  flatpak install --user -y --noninteractive flathub $APP org.gnome.Calculator 2>&1 | tail -4; flatpak list --user --columns=application,version,size ;;
look)
  echo "== 1. the grant, from files"
  M=~/.local/share/flatpak/app/$APP/current/active/metadata
  awk '/^\[Context\]/,/^$/' $M; awk '/Bus Policy\]/,/^$/' $M
  echo "-- flatpak info --show-permissions:"; flatpak info --user --show-permissions $APP
  echo "== 2. a running instance"
  flatpak run --command=sh $APP -c 'sleep 45' & FR=$!; sleep 6
  flatpak ps --columns=instance,pid,child-pid,application,runtime
  I=$(flatpak ps --columns=instance | tail -1); echo "instance dir:"; ls -la $XDG_RUNTIME_DIR/.flatpak/$I/ 2>&1 | cut -c1-120
  echo "-- info file, bus sections:"; grep -n -A6 -i 'Bus Policy\|^\[Instance\]' $XDG_RUNTIME_DIR/.flatpak/$I/info | head -40
  echo "== 3. the proxy, read back from /proc"
  for P in $(pgrep -u $(id -u) -x xdg-dbus-proxy); do
    echo "proxy pid $P: $(tr '\0' ' ' < /proc/$P/cmdline)"
    for fd in $(ls /proc/$P/fd); do L=$(readlink /proc/$P/fd/$fd); case "$L" in *memfd*) echo "  fd $fd -> $L"; tr '\0' '\n' < /proc/$P/fd/$fd > args.$P.txt; wc -l < args.$P.txt; cat args.$P.txt | head -40;; esac; done
  done
  echo "== 4. the bus's view (questions to the bus only)"
  busctl --user list --no-legend 2>/dev/null | awk '$3=="xdg-dbus-proxy" || $2 ~ /^[0-9]+$/ && $3 ~ /proxy/ {print}' | cut -c1-150
  echo "connections on the session bus: $(busctl --user list --no-legend | wc -l), well-known names: $(busctl --user list --no-legend | grep -vc '^:')"
  echo "== 5. from inside the sandbox"
  mkdir -p ~/.var/app/$APP && cp $S ~/.var/app/$APP/busbench-static
  flatpak run --command=sh $APP -c 'echo "address: $DBUS_SESSION_BUS_ADDRESS"; echo "system: $DBUS_SYSTEM_BUS_ADDRESS"; ls -la /run/flatpak/ 2>&1 | cut -c1-100; grep -c . /.flatpak-info; '"$HOME/.var/app/$APP/busbench-static names env" 2>&1 | head -40
  echo "-- a call from inside to a name outside the grant:"
  flatpak run --command=$HOME/.var/app/$APP/busbench-static $APP probe unix:path=/run/flatpak/bus org.freedesktop.systemd1 org.freedesktop.DBus.Peer Ping 2>&1 | head -2 | cut -c1-160
  echo "== 6. the same grant replayed through the host's proxy on a private bus"
  mkdir -p px; cat > px/bus.conf <<XML
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$W/px/bus.sock</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>
XML
  rm -f px/bus.sock px/proxy.sock
  systemd-socket-activate -E XDG_RUNTIME_DIR -E DBUS_SESSION_BUS_ADDRESS -l $W/px/bus.sock dbus-broker-launch --scope user --config-file $W/px/bus.conf > px/bus.log 2>&1 & BP=$!
  sleep 0.7; $B svc unix:path=$W/px/bus.sock > px/svc.log 2>&1 & SP=$!; sleep 0.8
  A=$(ls args.*.txt | head -1); tail -n +3 $A > px/grant.txt; echo "grant arguments replayed: $(wc -l < px/grant.txt)"
  xdg-dbus-proxy unix:path=$W/px/bus.sock $W/px/proxy.sock $(cat px/grant.txt | tr '\n' ' ') > px/proxy.log 2>&1 & XP=$!; sleep 1
  PA=unix:path=$W/px/proxy.sock
  for t in "names $PA" "probe $PA com.example.Svc com.example.Svc Echo" "own $PA $APP.Probe" "own $PA com.example.NotMine"; do printf '  %-58s %s\n' "$t" "$(timeout 8 $B $t 2>&1 | head -2 | tr '\n' ' ' | cut -c1-130)"; done
  kill $XP $SP 2>/dev/null; pkill -P $BP; kill $BP 2>/dev/null
  wait $FR 2>/dev/null ;;
clean)
  flatpak uninstall --user -y --noninteractive $APP org.gnome.Calculator 2>&1 | tail -1
  flatpak uninstall --user -y --noninteractive --unused 2>&1 | tail -1
  flatpak remote-delete --user --force flathub 2>&1 | tail -1
  rm -rf ~/.var/app/$APP ~/.var/app/org.gnome.Calculator
  state > after.txt; diff before.txt after.txt && echo STATE-SAME ;;
esac
