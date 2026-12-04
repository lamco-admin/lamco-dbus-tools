#!/bin/bash
# What a bus does when the recorder is stopped whole: With SIGSTOP, which no
# program can take, and with SIGTSTP, as Ctrl-Z sends, which the recorder
# takes. A sender floods 64 KiB signals; an unrelated service is called
# before and after. usage: stop.sh BENCH_BIN DBUSSEE ADDR BUS_PID SCRATCH
BIN=$1; SEE=$2; ADDR=$3; BP=$4; S=$5
rss() { awk '/VmRSS/{print $2}' /proc/$BP/status; }
"$BIN" svc "$ADDR" >/dev/null 2>&1 & SVC=$!
sleep 0.5
for SIG in STOP TSTP; do
  echo "== SIG$SIG"
  "$SEE" --quiet --address "$ADDR" record --all --duration 0 --max-messages 100000000 --stream --size-cap 0 \
    --out "$S/stop-$SIG.jsonl" > "$S/stop-$SIG.out" 2>&1 & RP=$!
  sleep 0.8
  kill -$SIG $RP
  sleep 0.3
  echo "bus rss before: $(rss) kB"
  ( timeout 30 "$BIN" load "$ADDR" 2000 65536 10 > "$S/load.out" 2>&1; echo "load exit $?" >> "$S/load.out" ) & LP=$!
  sleep 4
  echo "at 4 s: bus rss $(rss) kB; recorder alive: $(kill -0 $RP 2>/dev/null && echo yes || echo no)"
  timeout 20 "$BIN" call "$ADDR" 200 16 >/dev/null 2>&1; echo "a call to the unrelated service at 4 s: exit $?"
  wait $LP; echo "sender: $(tr '\n' ' ' < "$S/load.out")"
  echo "after load: bus rss $(rss) kB; unrelated service alive: $(kill -0 $SVC 2>/dev/null && echo yes || echo no)"
  timeout 20 "$BIN" call "$ADDR" 200 16 >/dev/null 2>&1; echo "a call to the unrelated service after: exit $?"
  kill -CONT $RP 2>/dev/null; sleep 2
  echo "recorder alive after SIGCONT: $(kill -0 $RP 2>/dev/null && echo yes || echo no)"
  kill $RP 2>/dev/null; wait $RP 2>/dev/null; echo "recorder exit $?: $(tail -2 "$S/stop-$SIG.out" | tr '\n' ' ')"
  echo "the stream ended: $(tail -1 "$S/stop-$SIG.jsonl" | python3 -c 'import json,sys
l=json.loads(sys.stdin.read()); print(l["closed"]["ended"] if "closed" in l else "not closed")' 2>/dev/null || echo 'not closed')"
  if ! kill -0 $SVC 2>/dev/null; then "$BIN" svc "$ADDR" >/dev/null 2>&1 & SVC=$!; sleep 0.5; fi
  sleep 1
done
kill $SVC 2>/dev/null
