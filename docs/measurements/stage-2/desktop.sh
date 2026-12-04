#!/bin/bash
# A long recording of a real desktop session bus: Is it whole, and what did
# it cost? The bus's CPU rate is read for BASE seconds with no recorder, then
# for the recording's SECS seconds with dbussee record --all --stream.
# usage: desktop.sh DBUSSEE SCRATCH BASE SECS
SEE=$1; S=$2; BASE=${3:-300}; SECS=${4:-600}
M=$(dirname "$0"); mkdir -p "$S"
BP=${BUS_PID:-$(pgrep -u "$(id -u)" -x dbus-daemon -a | awk '/--session/{print $1}' | head -1)}
[ -n "$BP" ] || BP=$(pgrep -u "$(id -u)" -x dbus-broker | head -1)
cpu() { awk '{print $1}' /proc/$BP/schedstat; }
c0=$(cpu); sleep "$BASE"; c1=$(cpu)
"$M/rusage.py" "$S/desktop.rusage" "$SEE" --quiet record --all --stream --size-cap 0 --duration "$SECS" \
  --out "$S/desktop.jsonl" > "$S/desktop.out" 2>&1
code=$?
c2=$(cpu)
python3 - "$S" "$BP" "$c0" "$c1" "$c2" "$BASE" "$SECS" "$code" <<'PY'
import json, sys, collections
S, bp, c0, c1, c2, base, secs, code = sys.argv[1], sys.argv[2], *map(int, sys.argv[3:6]), int(sys.argv[6]), int(sys.argv[7]), int(sys.argv[8])
lines = open(f"{S}/desktop.jsonl").read().splitlines()
recs = [json.loads(l)["record"] for l in lines if l.startswith('{"record"')]
closed = json.loads(lines[-1]).get("closed")
msgs = [dict(r["payload"]["map"]) for r in recs if r["mechanism_id"] == "bus-messages"]
types = collections.Counter(dict(m["type"]["map"]).get("name", {}).get("str", "?") for m in msgs)
pos = [m["position"]["u64"] for m in msgs]
gaps = sum(1 for a, b in zip(pos, pos[1:]) if b != a + 1)
rss, user, sys_ = open(f"{S}/desktop.rusage").read().split()
monitor = next(dict(r["payload"]["map"]) for r in recs if r["member"] == "monitor")
print(json.dumps({
    "bus_pid": int(bp), "bus": open(f"/proc/{bp}/comm").read().strip(),
    "bus_cpu_ms_per_s_without": round((c1 - c0) / 1e6 / base, 3),
    "bus_cpu_ms_per_s_recording": round((c2 - c1) / 1e6 / secs, 3),
    "recorder_exit": code, "recorder_peak_rss_kib": int(rss), "recorder_cpu_s": round(float(user) + float(sys_), 3),
    "messages": len(msgs), "messages_per_s": round(len(msgs) / secs, 1), "types": types,
    "positions_missing": gaps, "stream_bytes": sum(len(l) + 1 for l in lines),
    "closed": closed is not None, "ended": closed and closed["ended"],
    "high_water_bytes": monitor["high_water_bytes"]["u64"], "writer_lag_ms": monitor["writer_lag_ns"]["u64"] / 1e6,
    "budget_bytes": monitor["budget_bytes"]["u64"], "ended_detail": monitor["ended"]["str"],
}, indent=1))
PY
