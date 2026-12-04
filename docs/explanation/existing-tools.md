# The tools that exist

*From research of 2026-11-27. Each tool was read at source level, and two were run. Versions are those
current on that date. "What no tool did" is what that research found; the toolkit does each now.*

lamco-dbus-tools isn't a replacement for these. Most do one thing well, and the toolkit's recordings can
be exported to the format the viewers read.

| Tool | What it does well | Where it stops |
|---|---|---|
| `dbus-monitor` | Records all traffic to a capture file | No pairing of calls with replies and no statistics. Without root on the system bus it warns, switches to an older mode and shows only broadcasts. Not installed on Fedora 45 |
| `busctl` | On every systemd machine. Monitors, captures, calls, lists, with JSON output | No pairing, latency or statistics. A capture cuts every message at 4,096 bytes unless told otherwise. Its queries about a service start that service |
| Wireshark and tshark | The best analysis of a capture: Pairs calls with replies, computes each latency, can find calls with no reply | No statistics view for D-Bus. A desktop program. Can't capture reliably itself |
| Bustle | A sequence diagram, with counts and durations for each method | Durations are total and mean. Error replies are left out. Graphical only. Comparing two logs has been an open request since 2023 |
| Sysprof | Records bus traffic beside CPU profiling, on a monotonic clock | Doesn't pair calls with replies. Replaces large messages with a marker |
| DBusLens | Records a bundle and reports latency for each method | Mean, minimum and maximum only, rounded to a tenth of a millisecond. A call with no reply appears nowhere. No activity since May 2026 |
| D-Spy, dtui | Browse services, objects and interfaces, and call methods | Not monitors |
| python-dbusmock | Mock services for tests | Behavior is written by hand, not taken from a recording |
| dbus-deviation | Compares two versions of an interface description | Files only. Little activity since early 2024 |
| `tcpdump` on the bus device | | Uses a deprecated mechanism. Lost replies in testing, and can't work on dbus-broker |

## What no tool did

- Stamp on a monotonic clock and name the machine and boot, so recordings can be lined up.
- Report latency as a distribution with percentiles.
- List calls with no reply, and who is waiting on whom.
- Time a service's start.
- Say which rule refused a message.
- Compare two recordings, or replay one.
- Produce a bundle safe to attach to a bug report.
- Report findings with stable names.
- Protect the bus from a stalled reader.
- Work out what a policy allows, for either bus implementation.
- Join a sandbox's grant to what the application did.

## Where each fits beside the toolkit

- **To browse what's on a bus:** D-Spy or dtui.
- **To read a recording as a diagram:** Bustle or Wireshark, from an export.
- **To mock a service in a test:** python-dbusmock.
- **To record safely, find what's stuck, measure, audit and compare:** lamco-dbus-tools.
