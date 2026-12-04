# Stage 2 measurements: What the recorder costs, and what it can't guard

Measured 2026-11-28 on workstation (Debian 13, kernel 6.12.118, 6 cores), dbus-daemon 1.16.2 and dbus-broker 37
(Debian's 37-2, unpacked and run over `/usr/bin` with bwrap, as the test harness runs it). Every bus here
is private and allows everything, so nothing else on the machine was disturbed, except in the desktop
session run, which only listened.

The programs:

- `busbench`, the bench program of 2026-11-27 (`docs/measurements/research-2026-11-27/src/main.rs`): A
  service (`svc`), a caller that times its calls (`call`), a sender of signals at a set rate (`load`).
- `dbussee` at the commit these files were added in, built with `--release`.

## How to run them again

```bash
cd docs/measurements/research-2026-11-27
CARGO_TARGET_DIR=/var/tmp/lamco-dbus-bench-target cargo build --release
cd ../../../measurements/stage-2
export BENCH_BIN=/var/tmp/lamco-dbus-bench-target/release/busbench DBUSSEE=$PWD/../../../target/release/dbussee
export LAMCO_DBUS_BROKER_DIR=...   # an unpacked dbus-broker, or leave it out to use the installed one
read ADDR BP TOP < <(./bus.sh daemon /var/tmp/s2)     # or broker
BENCH_ADDR=$ADDR BENCH_BUS_PID=$BP BENCH_OUT=/var/tmp/s2/cost.jsonl BENCH_SCRATCH=/var/tmp/s2 python3 cost.py
./per-message.sh $BENCH_BIN $DBUSSEE $ADDR /var/tmp/s2 5000 6
./stop.sh $BENCH_BIN $DBUSSEE $ADDR $BP /var/tmp/s2
BENCH_ADDR=$ADDR BENCH_BUS_PID=$BP BENCH_OUT=/var/tmp/s2/rules.jsonl python3 rules.py
./desktop.sh $DBUSSEE /var/tmp/s2-desktop 300 600   # on a desktop session, listening only
```

`bus.sh` prints the address, the bus process and the process to stop afterwards. GNU time isn't on this
machine, so `rusage.py` reads a command's peak memory and CPU time from `wait4`.

## 1. A recorder stopped whole

The guard is inside the recorder, so a recorder stopped whole can't guard anything. `stop.sh` stops it
two ways while a sender sends 2000 signals a second of 64 KiB for 10 s, and calls an unrelated service
before and after (`results/stop-*.txt`).

| | dbus-daemon | dbus-broker |
|---|---|---|
| SIGSTOP, which no program can take | The bus held 128 MiB for the stopped recorder, its limit for one connection, and stalled the sender: Its 10 s of sending hadn't finished after 30. The unrelated service still answered | The bus held 512 MiB, then cut the sender off (broken pipe) and refused a new call from the same user. It cut the recorder off too, which saw it after SIGCONT, exited 1 and closed its stream as `fell_short` |
| SIGTSTP, as Ctrl-Z sends it | The recorder ended at once, its stream closed as `cut_short`. The sender sent all 19,999 messages, and the service answered | The same: All 20,000 sent, the service answered |

So Ctrl-Z, the common way a terminal stops a program, is now safe: `record`, `watch` and `pending` take
SIGTSTP and end, whole, instead of stopping. SIGSTOP, from `kill -STOP` or a debugger, can't be taken.
Against it, only the bus's own limits act, and the table shows what they do. The build plan's criterion
that "a recorder held stopped by a debugger detaches before either bus acts" can't be met from inside the
recorder. The criterion was restated on 2026-11-28: Stage 2 states and measures this limit, and stage
5's `dbussee-monitor` becomes a reader in a process of its own, which a debugger attached to the recorder
doesn't stop, and is tested to detach before either bus acts.

A slow writer, as a slow disk or a terminal that stops reading makes one, is a different case, and the
guard does cover it: The test `the guard on dbus-daemon` and `on dbus-broker` slows the writer to 50 ms a
message, floods 300 signals of 64 KiB, and checks that the recorder detaches itself, that the sender
finishes in about 1.2 s, and that an unrelated service still answers.

## 2. What the recorder costs the bus

`cost.py` is the 2026-11-27 matrix with `dbussee record` among its monitors: The bus process's on-CPU time
while a caller makes 5000 calls of 16 bytes or 1500 of 64 KiB, under no load, 2000 or 20,000 signals a
second of 256 bytes. Two rounds of every cell in random order, the mean of the two (`results/cost-*.jsonl`).
`dbussee-all` is `record --all --stream`; `dbussee-narrow` is `record --service com.example.Nobody --stream`,
a name nobody owns.

Bus CPU time against no monitor:

| Load, payload | daemon: all | daemon: narrow | daemon: dbus-monitor | daemon: busctl | broker: all | broker: narrow | broker: dbus-monitor | broker: busctl |
|---|---|---|---|---|---|---|---|---|
| None, 16 B | +28% | +5% | +24% | +23% | +27% | +26% | +26% | +23% |
| None, 64 KiB | +16% | +2% | +14% | +12% | +35% | +41% | +53% | +34% |
| 2000/s, 16 B | +35% | +7% | +28% | +31% | +28% | +30% | +28% | +22% |
| 2000/s, 64 KiB | +21% | +5% | +22% | +22% | +41% | +47% | +50% | +44% |
| 20,000/s, 16 B | +45% | +2% | +34% | +31% | +38% | +30% | +26% | +30% |
| 20,000/s, 64 KiB | +41% | +1% | +33% | +33% | +35% | +44% | +34% | +39% |

The caller's median latency rose by at most 14 µs for 16-byte calls (64 to 78 µs, dbus-broker, recording
everything under the heaviest load) and 48 µs for 64 KiB ones (916 to 964 µs, dbus-daemon, the same), and
no monitor was cut off.

Recording everything costs either bus about what `dbus-monitor` and `busctl capture` cost it, a little more
on dbus-daemon under the heaviest load. On dbus-daemon, a narrow recording costs next to nothing. On
dbus-broker it costs as much as recording everything, which the 2026-11-27 runs hadn't shown, and section
3 finds why.

## 3. Which rule costs dbus-broker

`rules.py` runs `dbus-monitor` with one rule at a time, under 20,000 signals a second, four rounds
(`results/rules-*.jsonl`):

| Rule | dbus-daemon | dbus-broker |
|---|---|---|
| `sender='com.example.Nobody'` | -2% | -2% |
| `destination='com.example.Nobody'` | -1% | +27% |
| `type='signal',interface='com.example.Nobody'` | -3% | -2% |
| The owner changes `record` always adds | -2% | -1% |
| `destination='com.example.Svc'`, which the caller's calls go to | +9% | +25% |

And on dbus-broker alone, one run of four rounds: `destination=':1.1'` (the service's unique name) +27%,
`path='/svc'`, which the calls also match, +13%.

On dbus-broker 37, any `destination` rule on a monitor costs about a quarter more bus time under heavy
load, whether it names a well-known name or a unique one, and whether or not anything matches it. A rule
on sender, interface or path costs only what it matches, and on dbus-daemon every rule does. `--service`
takes calls to a service with a `destination` rule, since nothing else in a header says where a call goes,
so on dbus-broker it costs as much as `--all`. To keep a recording on dbus-broker cheap, use rules that
don't name a destination: `--match "sender='NAME'"` takes everything the service sends, its replies and
signals, and `--match "interface='IFACE'"` takes the calls to an interface.

## 4. What the recorder costs itself

`per-message.sh` records 5000 signals a second of 256 bytes for 6 s, about 30,000 messages, in each form
(`results/per-message-*.jsonl`). dbus-daemon first, dbus-broker after the slash:

| Form | Peak memory | CPU per message | Bytes written per message |
|---|---|---|---|
| Document, bodies as length | 110 MiB / 111 MiB | 18 µs / 17 µs | 2751 |
| Document, bodies hashed | 115 MiB / 114 MiB | 19 µs / 18 µs | 2919 |
| Document, bodies decoded | 121 MiB / 121 MiB | 36 µs / 35 µs | 8835 |
| Stream, bodies as length | 11 MiB / 11 MiB | 11 µs / 10 µs | 863 |
| Stream, bodies decoded | 11 MiB / 11 MiB | 20 µs / 19 µs | 1406 |
| Ring of 60 s that never fired | 37 MiB / 38 MiB | | |

A document holds every record until it ends, about 3.7 KiB a message at its peak, and is written
pretty-printed. The first run of these measurements found it at 9 KiB a message, 21 KiB with decoded
bodies, because the mirrored capture writer builds the whole text in memory and copies it once more.
The listening commands now stream the document to its file, which gives the same bytes. The document
form's default cap is now 20,000 messages, about 75 MiB. A stream holds only a batch, so its memory
doesn't grow, and it has no default cap on messages, only its size cap. A ring now holds each record as
compact JSON, about 0.9 KiB a message, and turns them back into records only when it fires. Its default
cap is 200,000 messages. The same ring held 105 MiB before.

## 5. A desktop session for ten minutes

`desktop.sh` reads the session bus's CPU rate for five minutes with no recorder, then records everything
for ten minutes as a stream, bodies as length (`results/desktop.json`). The capture itself stays out of
the repository: It's the traffic of a real desktop.

The session was Xfce on Debian 13, its bus dbus-daemon 1.16.2, with 42 well-known names, and nobody was
using the desktop. It was quiet: 75 messages in ten minutes (32 calls, 33 replies, 10 signals).

| | |
|---|---|
| The stream | Whole: Its closing line says it ran its length, and no position is missing |
| The bus's CPU time | 0.015 ms a second while recording, against too little to read without |
| The recorder | 11 MiB at its peak, 0.31 s of CPU in ten minutes |
| The most ever waiting to be written | 1008 bytes, against a budget of 16 MiB |
| The writer's longest lag | 0.05 ms |

This shows a ten-minute recording is whole and cheap on an idle desktop. The second run is of a desktop
in use.

### A desktop in use: RHEL 10 with GNOME, over RDP

A RHEL 10 test VM (RHEL 10.3, GNOME Shell 49.5, mutter 49.4) in use over RDP: A remote desktop client was
connected and the session was used throughout. The session
bus is dbus-broker, pid 2258, and its limit `--max-bytes` is 100 TB, so the budget was the default 16 MiB.
The run started at 2026-11-29T04:42:29Z, when the RDP connection appeared, and ended at 04:54:29Z.
`vm-run.sh` waited for the connection and found the bus process (`results/desktop-rhel10-gnome.json`).

| | |
|---|---|
| Messages | 1,757 in ten minutes: 636 calls, 569 replies, 68 errors, 484 signals |
| The stream | Whole: Ran its length, no position missing, 1.8 MB |
| The bus's CPU time | 0.13 ms a second while recording, against 0.27 without in the two minutes before |
| The recorder | 11 MiB at its peak, 0.29 s of CPU in ten minutes |
| The most ever waiting to be written | 6,176 bytes, against a budget of 16 MiB |
| The writer's longest lag | 1.0 ms |

The bus's rate fell while recording because the baseline covered the start of the RDP session, which was
busier. The recording's own cost is too small to show against what the desktop did.

What crossed the bus, counted from the capture before it was deleted (no bodies were kept): The
messages rose from 36 a minute to 866 in the last minute. Most were Firefox: 34 rounds of inhibiting and
releasing the screensaver, relayed by gsd-screensaver to gnome-shell, 126 idle-time queries to
gnome-shell, and 68 `StartServiceByName` calls, every one failing with `ServiceUnknown`. lamco-rdp-server's
own traffic was its `io.lamco.RdpServer.Manager.PerformanceUpdated` signal, every 5 s. No RDP input crossed
the session bus as calls: mutter presumably takes it over its EIS socket.

So the stage's criterion is met on a desktop in use, at 2.9 messages a second: Whole, and at a cost the
bus can't feel. Section 4 is the evidence at higher rates, with a stream keeping 30,000 messages in 6 s at
11 MiB.
