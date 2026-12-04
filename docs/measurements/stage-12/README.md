# Stage 12: The activation findings

Run 2026-11-30 on Debian 13 (workstation), each finding on a private bus of dbus-daemon 1.16.2 and of dbus-broker
37 with a service the bus starts, by `tests/activation.rs` in the gate; and the use case on fedora45-gnome
(a test VM, dbus-broker 37 as its session bus).

## The done criterion

Each finding shown on both bus implementations from a recording that holds it, and a recording that holds
none shows none. Each test asserts the exact set of `ACT-` findings, not only that its own is among them.

| Finding | What the test does | dbus-daemon | dbus-broker |
|---|---|---|---|
| `ACT-001` | A service whose program exits with status 3 | Only `ACT-001`: The bus logged `Process com.example.WontStart exited with status 3` | Only `ACT-001`: The service manager logged `Main process exited, code=exited, status=3/NOTIMPLEMENTED` |
| `ACT-002` | A service that takes a second to start | Only `ACT-002`: 1005.6 ms reported, 1006.1 ms by the test's clock, ± 0.032 ms stated | Only `ACT-002`: 1010.2 ms reported, 1010.5 ms by the test's clock, ± 0.035 ms |
| `ACT-003` | A call to `com.example.Nobody`, which nothing provides | Only `ACT-003` | Only `ACT-003` |
| `ACT-004` | The caller closes its connection 150 ms after asking for a service that takes 500 ms | Only `ACT-004`: Left 151.18 ms after asking, the name taken at 505.36 ms | Only `ACT-004`: 151.63 ms, 526.28 ms |
| `ACT-005` | `UpdateActivationEnvironment` after the service took its name | Only `ACT-005`, naming the variable | Only `ACT-005`, naming the variable |
| `ACT-006` | A transient `dbus-NAME.service` in the user's service manager, and a service file without `SystemdService=` | Only `ACT-006`: dbus-daemon ran the program itself | Only `ACT-006`: The launcher ran it in a unit of its own |
| None | A service started and answered at once; and `StartServiceByName` for a name already running, its caller leaving after | No `ACT-` finding | No `ACT-` finding |
| None | A service started, gone, and started again | Two starts, both `started` | Two starts, both `started` |

The `ACT-005` test checks that the variable's value isn't in the capture. On dbus-broker an activation
environment update reaches the user's service manager, and the `ACT-006` test makes a transient unit there:
Each test undoes its change when it ends, and after the gate the manager held neither.

## Found while building it

- dbus-daemon 1.16 begins each journal line with its context, `[session uid=1000 pid=… pidfd=4] ` or
  `[system] `, which a start line is now read past.
- A `StartServiceByName` for a name already owned was counted as a start that never finished. On Fedora 45
  a desktop component asks it of the portal and gvfs at login, which would have made `ACT-004`s that weren't.
- A second start of one name in a recording was lost, so a service started, gone and started again showed
  once. The restart test failed before the fix with one start and passes with two.
- The stage 4 slow-start test stamped "name taken" after its connection builder returned, which under the
  gate's load came 130 ms after the name was granted. It now brackets its own reading.
- Found 2026-12-01: `around_its_unit_on_dbus_daemon` failed once in eight runs, alone as well as under
  the gate. The recorder had read the request 5.57 ms after dbus-daemon logged "Activating service" for it,
  and a start's line was taken only from 1 ms before its request, so the start had no starter and `ACT-006`
  wasn't found. A line is now taken from up to 100 ms before its request, never from before an earlier
  request for the same name, and the text says the start was logged before the request was read. That run's
  recording is `tests/fixtures/late-read/start-logged-first.json`; its test fails at the old 1 ms and passes
  now, and the activation tests passed twelve runs in a row after the change.

## The use case

`docs/use-cases/a-service-started-too-early/`: On a real GNOME session, a service started a second before
the session set its environment, `ACT-005` naming it and the variable, and a restart fixing it.
