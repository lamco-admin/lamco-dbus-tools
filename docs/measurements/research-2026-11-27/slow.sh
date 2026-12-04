#!/bin/bash
# What a bus does with a monitor that reads slowly (A) and one that stops reading (B).
# usage: slow.sh BIN ADDR DAEMON_PID
BIN=$1; ADDR=$2; DP=$3
rss() { awk '/VmRSS/{print $2" kB"}' /proc/$DP/status; }
echo "== baseline: daemon rss $(rss)"
$BIN call $ADDR 2000 16

echo "== A: monitor that takes 20 ms per message, load 20000/s x 256 B for 12 s"
$BIN mon $ADDR all 20 > monA.out 2> monA.err & MP=$!
sleep 0.5
$BIN load $ADDR 20000 256 12 > loadA.out 2>&1 & LP=$!
sleep 4; echo "at 4 s: daemon rss $(rss); monitor alive: $(kill -0 $MP 2>/dev/null && echo yes || echo no)"
$BIN call $ADDR 2000 16
sleep 4; echo "at ~9 s: daemon rss $(rss); monitor alive: $(kill -0 $MP 2>/dev/null && echo yes || echo no)"
wait $LP; echo "load: $(cat loadA.out)"
echo "after load: daemon rss $(rss); monitor alive: $(kill -0 $MP 2>/dev/null && echo yes || echo no)"
sleep 1; kill $MP 2>/dev/null; wait $MP 2>/dev/null
echo "monitor said: $(cat monA.out | tr '\n' ' ') / $(tail -1 monA.err)"
sleep 1; echo "after monitor gone: daemon rss $(rss)"

echo "== B: monitor stopped with SIGSTOP, load 2000/s x 65536 B for 10 s"
$BIN mon $ADDR all > monB.out 2> monB.err & MP=$!
sleep 0.5; kill -STOP $MP
$BIN load $ADDR 2000 65536 10 > loadB.out 2>&1 & LP=$!
sleep 3; echo "at 3 s: daemon rss $(rss)"
timeout 20 $BIN call $ADDR 500 16; echo "caller exit $?"
sleep 3; echo "at ~7 s: daemon rss $(rss)"
( sleep 25; kill $LP 2>/dev/null ) & WD=$!
wait $LP; echo "load exit $?: $(cat loadB.out)"; kill $WD 2>/dev/null
echo "after load: daemon rss $(rss)"
timeout 20 $BIN call $ADDR 500 16; echo "caller exit $?"
kill -CONT $MP; sleep 2
echo "monitor alive after SIGCONT: $(kill -0 $MP 2>/dev/null && echo yes || echo no)"
kill $MP 2>/dev/null; wait $MP 2>/dev/null
echo "monitor said: $(cat monB.out | tr '\n' ' ') / $(tail -1 monB.err)"
sleep 1; echo "after monitor gone: daemon rss $(rss)"
