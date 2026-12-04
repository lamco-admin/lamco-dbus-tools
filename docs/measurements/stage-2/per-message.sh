#!/bin/bash
# What the recorder itself costs per message, in each form: Its peak memory,
# its CPU time and the bytes it writes, under a steady load of 256-byte
# signals. usage: per-message.sh BENCH_BIN DBUSSEE ADDR SCRATCH RATE SECONDS
BIN=$1; SEE=$2; ADDR=$3; S=$4; RATE=${5:-5000}; SECS=${6:-6}
run() {
  local name=$1; shift
  rm -f "$S/pm.out" "$S/pm.time"
  "$(dirname "$0")/rusage.py" "$S/pm.time" "$SEE" --quiet --address "$ADDR" record --all \
    --duration $((SECS + 2)) --max-messages 100000000 "$@" &
  local RP=$!
  sleep 0.8
  "$BIN" load "$ADDR" "$RATE" 256 "$SECS" >/dev/null 2>&1
  wait $RP
  local code=$?
  read -r rss user sys < "$S/pm.time"
  local msgs bytes
  if [ -f "$S/pm.out" ]; then
    bytes=$(stat -c %s "$S/pm.out")
    msgs=$(python3 -c "
import json,sys
t=open('$S/pm.out').read()
if t.startswith('{\"schema_version\":\"v1\",\"opened\"'):
    print(sum(1 for l in t.splitlines() if '\"bus-messages\"' in l))
else:
    print(sum(1 for r in json.loads(t)['records'] if r['mechanism_id']=='bus-messages'))")
  else
    bytes=0; msgs=0
  fi
  python3 -c "
import json
m=$msgs or 1
print(json.dumps({'form': '$name', 'exit': $code, 'messages': $msgs, 'peak_rss_kib': $rss,
  'cpu_s': round($user+$sys,3), 'cpu_us_per_message': round(($user+$sys)*1e6/m,2),
  'file_bytes': $bytes, 'bytes_per_message': round($bytes/m,1)}))"
}
run document-length --out "$S/pm.out"
run document-hash --bodies hash --out "$S/pm.out"
run document-decoded --bodies decoded --out "$S/pm.out"
run stream-length --stream --out "$S/pm.out"
run stream-decoded --stream --bodies decoded --out "$S/pm.out"
run ring-length --ring 60 --on-error=org.example.Never --out "$S/pm.out"
