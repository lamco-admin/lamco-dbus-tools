# A wlroots desktop and KDE Plasma, beyond `dbussee check`

*Run 2026-12-02 on a test host: Ubuntu 24.04.5 with sway on Wayland (a test VM, the session bus dbus-daemon 1.14.10) and
Manjaro with KDE Plasma 6.8.2 on Wayland (a test VM, dbus-broker 37), each logged in at its own screen, with version
0.1.0. `run.sh` ran both, as the two tutorials do: The bus and its names, the accessibility bus, a service
recorded and read back, watched live, a ring fired by an error, calls timed from both ends, replayed, and a
program behind the relay. `run-ubuntu-24.04-sway.txt` and `run-manjaro-kde.txt` are their outputs.*

Before this, both desktops had been read only with `dbussee check`, on 2026-11-28.

| | sway, Ubuntu 24.04 | KDE Plasma, Manjaro |
|---|---|---|
| The session bus | dbus-daemon 1.14.10: 9 well-known names, 8 connections, 71 names that can be started; `BUS-003` as a notice | dbus-broker 37: 60 well-known names, 41 connections, 57 that can be started; no findings |
| The accessibility bus | None: Nothing owns `org.a11y.Bus`, and `check` says so as `BUS-001` | Found by asking `org.a11y.Bus`: 2 well-known names, 17 connections |
| The service driven | The user's service manager, `Peer.Ping`: sway runs no notification service | Plasma's notification service, `plasmashell`; `notify-send` for each step |
| Recorded and read back | 6 messages, the call and its answer among them | 32 messages, all of the bus's traffic for the rule (`BUS-004`: dbus-broker doesn't apply a destination) |
| Watched live | The call shown | The `Notify` and its hand-off shown |
| A ring fired by an error | By the test's own `NameHasNoOwner` | By an error of Plasma's own first, `org.freedesktop.portal.Error.NotFound`, before the test's |
| 200 calls timed from both ends | All 200 joined; at the caller median 54.36 µs, at the bus 23.58 µs | All 200 joined; at the caller median 113.51 µs, at the bus 66.79 µs |
| Replayed | 5 of 5 ended as they did | 5 of 5 ended as they did |
| A program behind the relay | `busctl`: 2 messages to the bus, 3 back | `notify-send`: 9 messages to the bus, 10 back, the `Notify` 7.27 ms |

Every step did what the tutorials say it does. The desktops differ in what they run, not in what the toolkit
makes of them: Where a desktop has no notification service or no accessibility bus, the toolkit says so and
goes on. The script took the user's service manager where no notification service runs, since every session has
one.

Nothing was left: No process, the failed units as at the start, `/var/tmp` as it was.
