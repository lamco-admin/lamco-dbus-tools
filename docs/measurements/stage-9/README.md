# Stage 9: The service

Run 2026-11-30: The tests on Debian 13 here, on private buses of dbus-daemon 1.16.2 and dbus-broker 37, in
the gate; and both units on fedora45-gnome (a test VM, Fedora 45, dbus-broker 37 for both buses),
. `run-units.sh` is the VM run and `units.txt` what it printed.

## The done criterion

**With the service running, `dbussee record --ring` returns the last minutes at once.**

| Where | `record --all --ring 60 --now --after 0` |
|---|---|
| A private dbus-daemon bus, a name taken and let go before the recorder started | 216.01 ms; both owner changes in the capture, which names the service |
| A private dbus-broker bus, the same | 213.54 ms; the same |
| Fedora 45's system bus, the system's service, as user in `lamco-dbus-monitor`, no helper installed | 0.26 s; 553 messages, read through the service |
| Fedora 45's session bus, user's service | 0.5 s; 2,334 messages |

Without a service, the same command took 58 ms and held neither owner change, as it should: It has
only what came since it began. With `--no-keep` beside a service, the same, from its own monitor.

**Every test of stages 1 to 8 passes with the service present and with it absent.** The gate runs every
test twice: As before, and with `dbuskeep` started beside every private bus the tests start, so each
program that records the whole bus reads through it. Both runs pass, 93 integration tests and 133 of the
library's; the two that check `--now` without a service apply only to the first.

## The guard, through the service

The test that stops a recorder's writer while 300 messages of 64 KiB flood the bus failed through the
service at first: The service would queue up to 100,000 messages for a slow reader, and the recorder read
its socket without limit. Now the recorder sends its budget, the service cuts a reader off past it, and the
recorder stops reading while its writer is behind. Through the service, as without it:

| | dbus-daemon | dbus-broker |
|---|---|---|
| Without a service | detached; the sender done in 1.11 s; the others unharmed | 1.19 s |
| Through the service | detached; 1.12 s; the others unharmed | 1.15 s |

## The units

| | Fedora 45 |
|---|---|
| The system's unit | Started as root; socket `/run/lamco-dbus-tools/keep/<bus id>.sock`, mode 0666 in a 0755 directory; `systemd-analyze security`: 3.1, OK |
| The user, not in the group | Refused: "the system service answers root and the group lamco-dbus-monitor, which this machine hasn't got" |
| The user, in the group | `dbuskeep --bus system status` answered: 164 messages kept after 3 s |
| The user's unit | Started for user; `dbuskeep status`: 1,014 messages after 2 s |
| Removed | Both units stopped, disabled and their files removed; the binary and the group removed; `/run/lamco-dbus-tools` gone; `systemctl list-units` and `list-unit-files`, system and user, show nothing of `dbuskeep` |

## The system's service on dbus-daemon

Run 2026-12-01 on deb13-gnome (a test VM, Debian 13, dbus-daemon 1.16.2), with the flaw of `BUS-003`
accepted for a test VM nobody else uses, the monitor attached only for the test. `debian/run-system-service.sh` is the run and `debian/units.txt` what it printed.

| | Debian 13 |
|---|---|
| The unit as shipped | Refused to start: `Main process exited, code=exited, status=1/FAILURE`, since this bus has the flaw |
| With a drop-in adding `--accept-known-flaw` | Started; socket `/run/lamco-dbus-tools/keep/<bus id>.sock` |
| The user, not in the group | Refused: "the system service answers root and the group lamco-dbus-monitor, which this machine hasn't got" |
| The user, in the group | `dbuskeep --bus system status`: 57 messages kept after 2.5 s |
| `record --all --ring 60 --now --after 0` as user | 0.31 s; 390 messages read through the service, no helper |
| After | The system bus still answered; units, drop-in, binary and group removed, nothing of `dbuskeep` in `list-units` or `list-unit-files` |

## Found on the way

- **`ACT-003` was wrong on dbus-broker.** The Fedora recordings had 29 requests on the session bus and one
  on the system bus to start names someone already owned, GNOME Shell's and the session manager's among
  them, each answered `ServiceUnknown`. dbus-broker 37 refuses `StartServiceByName` for a name without a
  service file before it looks for an owner (`bus/driver.c`, lines 1211 to 1214). A request now counts only
  when the name had no owner, and both recordings show no `ACT-003`.
- A list of up to four names read "a and b, c, d"; it now reads "a, b, c and d", in every finding.
- A service killed with SIGKILL leaves its socket; the tests' harness left 104 of them before it stopped
  its services with SIGTERM, which they remove their socket on. A program skips a socket nothing answers
  on.

## Not done

- A recording with `--service` or `--match` rules uses its own monitor: The service would have to filter
  by the reader's rules.
