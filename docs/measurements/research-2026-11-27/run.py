#!/usr/bin/env python3
"""Runs the monitor overhead matrix on a private bus and writes results.jsonl.
Each cell: start the monitor (or none), start background load (or none), run the caller, read the
bus daemon's on-CPU time before and after from /proc/PID/schedstat."""
import json, os, random, signal, subprocess, sys, time
D = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("BENCH_BIN", f"{D}/target/release/busbench")
ADDR = os.environ.get("BENCH_ADDR", f"unix:path={D}/bus.sock")
DAEMON_PID = int(os.environ["BENCH_DAEMON_PID"])
OUT = os.environ.get("BENCH_OUT", f"{D}/results.jsonl")
ROUNDS = int(os.environ.get("BENCH_ROUNDS", "3"))
MONS = os.environ.get("BENCH_MONS", "none,zbus-all,zbus-narrow,dbus-monitor,busctl").split(",")
LOADS = [(0, 0), (2000, 256), (20000, 256)]
PAYLOADS = [(16, 5000), (65536, 1500)]

def oncpu_ns(pid):
    return int(open(f"/proc/{pid}/schedstat").read().split()[0])

def start_mon(kind):
    if kind == "none":
        return None
    if kind == "zbus-all":
        cmd = [BIN, "mon", ADDR, "all"]
    elif kind == "zbus-narrow":
        cmd = [BIN, "mon", ADDR, "narrow"]
    elif kind == "dbus-monitor":
        cmd = ["dbus-monitor", "--address", ADDR, "--pcap"]
    elif kind == "busctl":
        cmd = ["busctl", f"--address={ADDR}", "capture"]
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    if p.poll() is not None:
        raise SystemExit(f"monitor {kind} exited at once with {p.returncode}")
    return p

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
            c0 = oncpu_ns(DAEMON_PID); t0 = time.monotonic()
            r = subprocess.run([BIN, "call", ADDR, str(n), str(pbytes)], capture_output=True, text=True)
            t1 = time.monotonic(); c1 = oncpu_ns(DAEMON_PID)
            mon_alive = mp is None or mp.poll() is None
            for p in (lp, mp):
                if p and p.poll() is None:
                    p.send_signal(signal.SIGTERM); p.wait()
            if r.returncode != 0:
                rec = {"error": r.stderr.strip()[-300:]}
            else:
                rec = json.loads(r.stdout.strip().splitlines()[-1])
            rec.update(round=rnd, monitor=mon, load_rate=rate, load_bytes=lbytes,
                       daemon_cpu_ms=(c1 - c0) / 1e6, wall_s=round(t1 - t0, 3),
                       monitor_alive_at_end=mon_alive, loadavg=os.getloadavg()[0])
            out.write(json.dumps(rec) + "\n"); out.flush()
            print(json.dumps(rec), flush=True)
            time.sleep(0.2)
