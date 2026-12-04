#!/usr/bin/env python3
"""Which match rule makes a monitor costly to the bus: The bus process's CPU time while a caller runs
under load, with dbus-monitor holding each rule alone. Writes one JSON line per cell."""
import json, os, random, signal, subprocess, time
BIN = os.environ["BENCH_BIN"]; ADDR = os.environ["BENCH_ADDR"]; BUS_PID = int(os.environ["BENCH_BUS_PID"])
OUT = os.environ["BENCH_OUT"]; ROUNDS = int(os.environ.get("BENCH_ROUNDS", "4"))
RULES = {
    "none": None,
    "sender-unowned": "sender='com.example.Nobody'",
    "destination-unowned": "destination='com.example.Nobody'",
    "interface-signal": "type='signal',interface='com.example.Nobody'",
    "owner-changes": "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged'",
    "destination-owned": "destination='com.example.Svc'",
}
def cpu(pid): return int(open(f"/proc/{pid}/schedstat").read().split()[0])
svc = subprocess.Popen([BIN, "svc", ADDR], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); time.sleep(0.5)
with open(OUT, "a") as out:
    for rnd in range(ROUNDS):
        names = list(RULES); random.shuffle(names)
        for name in names:
            rule = RULES[name]
            mp = None if rule is None else subprocess.Popen(["dbus-monitor", "--address", ADDR, "--pcap", rule],
                                                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.5)
            lp = subprocess.Popen([BIN, "load", ADDR, "20000", "16", "600"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            time.sleep(0.3)
            c0 = cpu(BUS_PID)
            r = subprocess.run([BIN, "call", ADDR, "5000", "16"], capture_output=True, text=True)
            c1 = cpu(BUS_PID)
            for p in (lp, mp):
                if p: p.send_signal(signal.SIGTERM); p.wait()
            out.write(json.dumps({"round": rnd, "rule": name, "bus_cpu_ms": (c1 - c0) / 1e6, "ok": r.returncode == 0}) + "\n")
            out.flush(); time.sleep(0.2)
svc.send_signal(signal.SIGTERM); svc.wait()
