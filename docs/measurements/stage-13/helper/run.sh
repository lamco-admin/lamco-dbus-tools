B=$1
export PATH=$B:$PATH
( sleep 1.5 ) | dbussee-monitor listen --address "$DBUS_SESSION_BUS_ADDRESS" --match "type='signal'" --budget-bytes 65536 > frames.bin &
sleep 0.5
dbusdo emit - /x com.example.X.Ping u 1 >/dev/null
wait
ls -l frames.bin | awk '{print $5" bytes"}'
head -c 300 frames.bin | od -c | head -8
