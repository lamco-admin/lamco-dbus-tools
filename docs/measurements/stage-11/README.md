# Stage 11: The kernel-level part

Run 2026-12-01 on the fleet, each machine with `run.sh`: The service
`dbuskeep kernel` started as user with only `CAP_BPF` and `CAP_PERFMON`, 200 calls split at every socket
on each bus implementation the machine has, what the hooks cost a socket that isn't a bus's, and a
connection refused where the kernel's security modules include `bpf`. Each machine's folder holds what the
script printed (`run.txt`), and for each split its text, the calls' capture and the recording, gzipped.

## The done criterion

> On kernels of Debian 13, Fedora and Ubuntu, x86_64 and ARM, a call's time is split into its legs and the
> legs sum to the caller's figure within the stated uncertainty, and the cost to sockets that aren't a bus is
> measured and stated.

| Machine | Kernel | Bus | Calls followed through all eight stamps | Outside the caller's span |
|---|---|---|---|---|
| Debian 13, x86_64 | 6.12.118 | dbus-daemon 1.16.2 | 200 of 200 | 0 |
| Fedora 45, x86_64 | 7.3.6 | dbus-broker 37 | 200 of 200 | 0 |
| Ubuntu 24.04, x86_64 | 6.8.0-146 | dbus-daemon 1.14.10 | 200 of 200 | 0 |
| Debian 13, 64-bit ARM (arm64-build, emulated) | 6.12.118 | dbus-daemon 1.16.2 | 200 of 200 | 0 |

For every call, the test holds that the seven gaps sum exactly to the kernel's span from the caller's write
to its read, and that the kernel's span from the start of that write plus the caller's own time is exactly
the caller's figure: The legs sum to the caller's figure, with no call outside it. The uncertainty stated is
each gap from a write to its read, known to within that write's own length: At most 22.6 µs on Debian, 118.7
µs on Fedora, and 695 µs on the emulated ARM machine.

Fedora and Ubuntu on ARM weren't run at stage 11, which took Debian 13 as its ARM machine. They were run
later, on 2026-12-02 (`docs/measurements/arm64/`).

## Where a call's time goes

Medians of the 200 calls to a service on a private bus, the service in the test's own process:

| | Debian 13 | Fedora 45 | Ubuntu 24.04 |
|---|---|---|---|
| The caller's figure | 171.8 µs | 191.6 µs | 189.4 µs |
| In the bus, both ways | 53.9 µs | 50.7 µs | 51.5 µs |
| In the service | 30.9 µs | 33.3 µs | 33.3 µs |
| Across the four sockets | 63.5 µs | 79.7 µs | 74.8 µs |
| The caller's own time | 17.9 µs | 20.9 µs | 23.0 µs |

The medians of the parts needn't add up to the median of the whole; each call's parts do. On the emulated ARM
machine, where every instruction is emulated, the caller's figure was 6.31 ms: 1.95 ms in the bus, 1.26 ms in
the service, 2.17 ms across the sockets and 0.52 ms the caller's own. Those are figures of the emulator, not
of ARM hardware; what they show is that the split holds there.

## What the hooks cost a socket that isn't a bus's

One byte written to one end of a socket and read from the other, on one thread, so the two system calls the
hooks sit on are all that's measured. The median of five runs of 200,000, three times without the hooks and
three times with them; the figure is the median of the three:

| Machine | Unnamed pair, without | With | Named socket, without | With |
|---|---|---|---|---|
| Debian 13 | 2,113 ns | 2,668 ns (+555, +26%) | 2,111 ns | 2,937 ns (+826, +39%) |
| Fedora 45 | 1,438 ns | 1,452 ns (+14, +1%) | 1,286 ns | 1,592 ns (+306, +24%) |
| Ubuntu 24.04 | 2,256 ns | 2,829 ns (+573, +25%) | 2,226 ns | 3,122 ns (+896, +40%) |
| Debian 13 on emulated ARM, 20,000 a run | 154,862 ns | 188,190 ns (+33,328, +22%) | 154,941 ns | 191,382 ns (+36,441, +24%) |

Each write and read passes four of the hooks' programs. A named socket costs more than an unnamed pair
because its address is copied and looked up against the buses watched. That's more than the research's
24 ns a call for a bare `fentry` program, and it's what this layer costs every local stream socket on the
machine while it runs. Why Fedora's kernel 7.3 costs so much less for an unnamed pair hasn't been looked
into.

## The refusal

| Machine | From `k11.slice` | From outside | Recorded |
|---|---|---|---|
| Debian 13 | Refused: `Operation not permitted` | Connected | 1 refusal, with the process |
| Fedora 45 | Refused: `Operation not permitted` | Connected | 1 refusal, with the process |
| Ubuntu 24.04 | Not run: `bpf` isn't among its active security modules, and was left so | | |
| Debian 13 on emulated ARM | Refused: `Operation not permitted` | Connected | 1 refusal, with the process |

## Found on the way

- **aya won't index a zero-length array.** The kernel declares a socket address's `name` as a zero-length
  array, and the first program read `&addr->name[0].sun_path`, which libbpf relocates and aya refuses
  (`invalid access string 0:1:0:1 ... array index out of bounds`). The program now relocates only the
  field's offset and adds `sun_path`'s place in `sockaddr_un`. aya's errors are now printed with every
  cause under them; its top line alone said only "error relocating section".
- **The verifier and nested loops.** The first program, with the walk over a call's messages, each
  message's header fields and the authentication scan as plain loops, kept the verifier working for minutes.
  Each loop is now a `bpf_loop` callback, which it checks once: The largest program is 3,077 instructions
  of the 1,000,000 allowed.
- **A test bus's socket path too long.** Under the musl target's directory the harness's socket path was
  100 bytes, past dbus-daemon's 99. The test's bus directory has a one-letter name.
- **SELinux and a service in a home directory.** On Fedora a transient systemd unit couldn't run the binary
  from user's home (`203/EXEC`), so the script starts the service through `setpriv` with the same two
  capabilities, ambient and in its bounding set, and no new privileges, on every machine.
- **A bus's cost under emulation.** On the emulated ARM machine a write and a read take about 70 times as
  long, and loading the hooks takes minutes. The script waits up to five minutes for the service, and the
  cost test's count can be lowered (`LAMCO_DBUS_TOOLS_TEST_COST_N`).
- **A build without the part, run by mistake.** The gate's static builds are without the `kernel` feature,
  and one overwrote the build with it before the use case's first run. Each program said so: `dbuskeep
  kernel` that the build hasn't the part, each recording that the kernel part wasn't reached, and `--split`
  that the recordings hadn't the stamps. The use case was run again with the right build.
