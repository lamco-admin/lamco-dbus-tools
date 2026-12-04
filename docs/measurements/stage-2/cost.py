#!/usr/bin/env python3
"""What a monitor costs the bus: The 2026-11-27 matrix (docs/measurements/research-2026-11-27/run.py)
with dbussee record as two of its monitors. Each cell starts the monitor (or none), starts background
load (or none), runs the caller, and reads the bus process's on-CPU time before and after from
/proc/PID/schedstat. Writes one JSON line per cell."""
import json, os, random, signal, subprocess, time
BIN = os.environ["BENCH_BIN"]
SEE = os.environ["DBUSSEE"]
ADDR = os.environ["BENCH_ADDR"]
BUS_PID = int(os.environ["BENCH_BUS_PID"])
OUT = os.environ["BENCH_OUT"]
SCRATCH = os.environ.get("BENCH_SCRATCH", "/var/tmp")
ROUNDS = int(os.environ.get("BENCH_ROUNDS", "2"))
MONS = os.environ.get("BENCH_MONS", "none,dbussee-all,dbussee-narrow,dbus-monitor,busctl").split(",")
LOADS = [(0, 0), (2000, 256), (20000, 256)]
PAYLOADS = [(16, 5000), (65536, 1500)]

def oncpu_ns(pid):
    return int(open(f"/proc/{pid}/schedstat").read().split()[0])

def start_mon(kind):
    stream = f"{SCRATCH}/cost-stream.jsonl"
    record = [SEE, "--quiet", "--address", ADDR, "record", "--duration", "0", "--max-messages", "100000000",
              "--stream", "--size-cap", "0", "--out", stream]
    cmd = {
        "none": None,
        "dbussee-all": record + ["--all"],
        # A rule that matches nothing: What narrow rules cost.
        "dbussee-narrow": record + ["--service", "com.example.Nobody"],
        "dbus-monitor": ["dbus-monitor", "--address", ADDR, "--pcap"],
        "busctl": ["busctl", f"--address={ADDR}", "capture"],
    }[kind]
    if cmd is None:
        return None
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.6)
    if p.poll() is not None:
        raise SystemExit(f"monitor {kind} exited at once with {p.returncode}")
    return p

svc = subprocess.Popen([BIN, "svc", ADDR], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
time.sleep(0.5)
cells = [(m, l, p) for m in MONS for l in LOADS for p in PAYLOADS]
with open(OUT, "a") as out:
    for rnd in range(ROUNDS):
        order = cells[:]
        random.shuffle(order)
        for mon, (rate, lbytes), (pbytes, n) in order:
            mp = start_mon(mon)
            lp = None
            if rate:
                lp = subprocess.Popen([BIN, "load", ADDR, str(rate), str(lbytes), "600"],
                                      stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                time.sleep(0.3)
            c0 = oncpu_ns(BUS_PID); t0 = time.monotonic()
            r = subprocess.run([BIN, "call", ADDR, str(n), str(pbytes)], capture_output=True, text=True)
            t1 = time.monotonic(); c1 = oncpu_ns(BUS_PID)
            mon_alive = mp is None or mp.poll() is None
            for p in (lp, mp):
                if p and p.poll() is None:
                    p.send_signal(signal.SIGTERM); p.wait()
            rec = {"error": r.stderr.strip()[-300:]} if r.returncode else json.loads(r.stdout.strip().splitlines()[-1])
            rec.update(round=rnd, monitor=mon, load_rate=rate, load_bytes=lbytes,
                       bus_cpu_ms=(c1 - c0) / 1e6, wall_s=round(t1 - t0, 3),
                       monitor_alive_at_end=mon_alive, loadavg=os.getloadavg()[0])
            out.write(json.dumps(rec) + "\n"); out.flush()
            time.sleep(0.2)
svc.send_signal(signal.SIGTERM); svc.wait()
