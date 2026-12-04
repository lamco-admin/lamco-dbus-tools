# Stage 6 measurements: The driver and the relay

*Measured 2026-11-29 on Debian 13, x86_64, 6 CPUs, kernel 6.12.118. Private buses are dbus-daemon 1.16.2
and an unpacked dbus-broker 37, started by the test harness. "The session bus" is this machine's own,
dbus-daemon 1.16.2.*

## 1. Both ends of one call

`dbusdo call --repeat` stamps each call just before sending it and just after reading its answer. A
recording beside it stamps the bus passing the call on and the bus passing the answer on, as its reader
took them. `dbustell timing <recording> --caller <acts>` joins the two by the caller's name and the
call's serial, on one machine's monotonic clock.

**On the session bus,** 500 calls to the bus's own `GetId`, release build:

| Figure | Minimum | Median | 95th | 99th | Maximum |
|---|---|---|---|---|---|
| At the caller | 36.24 µs | 47.02 µs | 69.02 µs | 85.7 µs | 488.37 µs |
| At the bus | 290 ns | 3.01 µs | 4.71 µs | 7.27 µs | 30.46 µs |
| Both trips together | 12.72 µs | 43.96 µs | 64.25 µs | 83.63 µs | 486.3 µs |

The bus answers `GetId` itself, so nearly all of the caller's figure is the two trips across the socket.

**The done test** (`tests/driver.rs`): 200 calls to a test service's `Say`, beside a recording, on both
private buses. The test asserts that every call is joined and that the distributions agree: Each of the
bus's percentiles, minimum to the 99th, no longer than the caller's same one, within the recording's
stated uncertainty. In twenty runs, ten on each bus, they agreed at every one of those percentiles every
time. Medians were 219 to 261 µs at the caller and 126 to 141 µs at the bus, with an uncertainty of 11
to 49 µs.

**What didn't agree, and why.** In the same runs, 0 to 5 calls of 200 read longer at the bus than at the
caller, by up to 0.89 ms. A call's span at the bus can't truly be longer. The cause is the recorder: It
stamps a message when its reader takes it from the library, and a reader scheduled late for one of a
call's two messages puts them too far apart. The maximum is one call, so it's reported, with the count
and the excess, and not judged. On dbus-broker the maximum at the bus exceeded the caller's in 2 runs of
10; on dbus-daemon in none.

**How the two trips split** isn't known better than how late the recorder read. In the session bus run
the recorder read some answers 48 µs after the caller had, so its stamps run at least that late, and the
report says so instead of giving the way out and the way back as figures.

## 2. Replay and load

- **Replay:** A recording made with `--bodies raw` of six calls to a test service (a method, three
  repeats of a slow one, a property set and one that fails) was sent again on both private buses. All
  six ended as they did, the failure with the same error. On the session bus, three calls to the user's
  service manager (`Peer.Ping`, the `Version` property, `GetUnit` of a unit that doesn't exist) ended as
  they did.
- **Load:** 400 signals of 512 bytes in one second, on both private buses: 400 sent, 400 a second, every
  one in a recording beside it with its body's length right. On the session bus, `load --size 256 1000
  2` sent 2000 in 2.00 s, none more than a gap late.

## 3. The relay

**It behaves as the program does without it** (`tests/driver.rs`), on both private buses. Six calls by
busctl and gdbus give the same output and the same success or failure, directly and through the relay:
A method, a property, an error from each client, and `GetConnectionCredentials`, whose answer holds a
pidfd. The pidfd was passed through. The test also checks each call's outcome by itself, so a client
that didn't run can't pass by failing both ways.

**What it costs a call.** 2000 calls to the session bus's `GetId`, three rounds, release build:

| | Minimum | Median | 95th | 99th |
|---|---|---|---|---|
| Direct | 33.8 to 35.05 µs | 39.34 to 44.25 µs | 56.44 to 64.33 µs | 79.35 to 94.93 µs |
| Through the relay | 52.74 to 53.34 µs | 67.99 to 69.02 µs | 93.33 to 108.52 µs | 118.53 to 140.84 µs |

About 18 to 19 µs at the minimum and 25 to 29 µs at the median: A second socket pair and two more
wake-ups. The research measured about 20 µs for its C relay (report T6). A debug build adds about 27
and 33 to 39 µs.

**What the bus sees.** With a program of the relay's own user:

| | The relay | The program |
|---|---|---|
| The pid the bus gives for the program's name | This one | No |
| The cgroup | `0::/user.slice/user-1000.slice/session-4.scope` | The same |
| The login session and login uid | 4, 1000 | The same |

The test checks the first row on both private buses. The rest were read from `/proc` while the relay
ran, on the session bus. polkit and the portals go by the session, the user and the cgroup's unit, so
they see the program's own (from their source, report T6; not run against them).

**A program that changes user behind it.** Run as user, with the client run as root through `sudo -n`
behind it, calling the session bus's `GetId`:

| Client | What it sends | The bus's answer | Directly, as root |
|---|---|---|---|
| busctl, systemd 257 | `AUTH EXTERNAL`, then an empty `DATA` | `OK`: In, as uid 1000 | Refused |
| gdbus, GLib 2.84 | `AUTH EXTERNAL`, then an empty `DATA` | `OK`: In, as uid 1000 | Refused |
| dbus-send, libdbus | `AUTH EXTERNAL 30`, naming uid 0 | `REJECTED EXTERNAL` | Refused |

An empty `DATA` asks the bus to take the socket's credentials, which are the relay's. So behind the
relay a program is on the bus as the relay's user, whatever user it runs as, unless its library names
its own uid. The relay's socket is in a directory only its user can enter, so this opens nothing to
anyone but that user and root. The relay's act now names the uid a client claimed and says when the bus
refused it.

## Not run

- The relay across two users the other way round: A relay of one user that a program of another
  connects to. The relay starts its program itself, so this happens only through a program that
  changes user, as above.
- Permission prompts and portals through the relay on a desktop. That needs a desktop session and
  someone at its screen to see the prompt.

*Note of 2026-11-30, stage 10: The agreement is now judged at a percentile only when at least ten calls lie
above it, the 95th for these 200 calls and the 99th from 1,000. Under the gate's full parallel load, with a
service beside every bus, three of 200 calls stamped late by the reader put the bus's 99th, which rests on
two calls, above the caller's. `docs/measurements/stage-10/README.md` has the run.*
