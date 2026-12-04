# Stage 10: Interfaces over time

Run 2026-11-30: Debian 13 here (systemd 257.13), and fedora45-gnome (a test VM, systemd 262.1),
, read-only.

## The done criterion

**Two versions of a real service's interface compared, every difference classified as breaking or not,
matching a reading by hand.** systemd's `hostname1`, `timedate1`, `locale1` and `login1`, introspected with
`dbussee --bus system introspect` on each machine, `hostname1`, `timedate1` and `locale1` first started by
their read-only status commands since they start on demand. `dbustell drift debian-NAME.json
fedora-NAME.json`:

| Service | Changes | Breaking | The tool's classification |
|---|---|---|---|
| `hostname1` | 10 | 0 | Methods `SetTags`, `AddAndRemoveTags`, `GetMachineInfo` and properties `Tags`, `OperatingSystemFancyName`, `OperatingSystemImageID`, `OperatingSystemImageVersion`, `HardwareSKU`, `HardwareVersion`, `ChassisAssetTag` added: New clients only |
| `timedate1` | 0 | 0 | |
| `locale1` | 0 | 0 | |
| `login1` | 4 | 0 | `Manager.NCurrentInhibitors` and `User.Linger`, `EmitsChangedSignal` `false` to `true`: New clients only. `Session.ExtraDeviceAccess` and `Session.LeaderPIDFDId` added: New clients only |

`tool-*.txt` has the tool's output. `by-hand.txt` is the reading it was held to: A script sharing no code
with the toolkit listed every member of both captures with its signature, its access and its annotations,
and every difference; a second compared every argument's name. It found the same 14 differences and no
others, and no renamed argument. Read by hand: An added method or property isn't called by a client written
for 257, so it can't break one, and a client that needs it fails against 257; a property that starts
emitting `PropertiesChanged` was asked again by a client that couldn't rely on the signal, which still
works, and a client that waits for the signal waits for nothing against 257. All 14: New clients only, none
breaking, as the tool has them.

The two `login1` properties are the case where these rules and dbus-deviation's code differ: Its code
reports `false` to `true` as backwards-incompatible. `docs/reference/drift-rules.md` gives why.

## The tests

- Every rule has a unit test (`src/interface/drift.rs`), and the parser one for a whole document.
- On a private dbus-daemon 1.16.2 and dbus-broker 37 bus, the test harness's echo service introspected
  without the bus starting anything; its stored description holds against it, exit 0, and a stored
  description naming a method it dropped is `DRIFT-002`, exit 1, with one failing JUnit case.

## Found on the way

- **An argument a file leaves unnamed** is named by GLib when it answers, `arg_1`. The first runs reported
  that as a rename. A rename now needs a name on both sides, and the message says whether the argument is
  in or out.
- **Objects differ between machines.** `login1`'s sessions and users are this machine's, so comparing two
  machines' trees reports objects gone that were never part of the interface. Objects are compared only
  with `--objects`, between two readings of one service.
- **`introspect` panicked when its reader closed early**, as `head` does: Rust's `println!` panics on a
  closed pipe. It now writes its text once and stops quietly. Other commands' text output may do the same,
  which is a follow-up.
- **The agreement of a call's two ends,** stage 6's `dbustell timing --caller`, failed in the gate's full
  parallel load with a service beside every bus, twice. First three of 200 calls stamped late put the bus's
  99th percentile, which rests on two calls, above the caller's: A percentile is now judged only with at
  least ten calls above it, the 95th from 200 calls and the 99th from 1,000. Then 25 of 200 calls, the
  reader descheduled under the load, put the 95th above too. An answer can't pass the bus after it reaches
  the caller, so when the recorder read an answer after the caller did, its stamp is late by at least the
  difference: Each such call is now judged by its span at the bus less that, and the lens says how many
  were and by how much. Five gate runs passed after.
- **A failed start attributed to the wrong logger.** On a dbus-daemon bus, the activation lens took the
  service manager's line about dbus-broker's start of a service of the same name, which the shared journal
  held, when both buses' tests started `com.example.WontStart` at once: Once in five runs. Only dbus-broker's
  launcher starts a service in a `dbus-:` unit, so on a dbus-daemon bus such lines are no longer matched.
  Six runs of the activation tests passed after.
