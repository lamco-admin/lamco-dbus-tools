# Stage 8 measurements: The policy and exposure audit

*Measured 2026-11-29 and 30. Here: Debian 13 (workstation), dbus-daemon 1.16.2, an unpacked dbus-broker 37,
polkit 126, systemd 257. On a test VM: Fedora 45 Workstation, dbus-broker 37-9, polkit 127, systemd 262,
SELinux on. The Fedora run's raw output and script are in `fedora45/`.*

## 1. The done criterion

| Criterion | Result |
|---|---|
| The evaluator agrees with both real daemons on every oracle case | All 11 cases in `tests/oracle`: 28 probes on dbus-daemon 1.16.2 and 30 on dbus-broker 37 here, and all 11 on Fedora's dbus-broker 37-9. Each daemon's answers are kept in `tests/fixtures/oracle/`, and the library's tests hold the evaluator to them with no daemon running |
| The per-name table of a Debian and a Fedora machine is complete from files | Debian 13: 56 names, 28 with a service file, 31 with a unit, all 31 scored. Fedora 45: 76 names, 45 with a service file, 50 with a unit, all 50 scored. The rest are names only a policy file gives, which no service file, unit or owner provides, such as NetworkManager's VPN plugin names, the same set the research found by hand |
| A policy file changed on purpose shows as one finding against the baseline | On a copy of Debian 13's files, `<allow own_prefix="org.freedesktop.hostname1"/>` added to its policy file: One new finding, `POL-003`, of 79, with its file, line and `baselineState: new` in SARIF. `tests/policy.rs` does the same on a made-up machine |

## 2. The oracle cases

`[dbus-daemon, dbus-broker]`, each daemon's own answer, which the evaluator gave too.

| Case | Probe | Answers |
|---|---|---|
| 01 `deny send_interface` | Call with the interface; without one; another interface | denied, denied; denied, **allowed**; allowed, allowed |
| 02 `deny send_destination` | Call to it, with and without an interface; to another name | denied, denied each; allowed, allowed |
| 03 `send_destination_prefix` | The prefix rule's interface; another | denied, **allowed**; denied, denied |
| 04 an allow with only `send_error` | A call | allowed, allowed: A call has no error name, so the rule matches it |
| 05 exact `own` | The name; below it; `SvcX`; another | allowed, allowed; denied, **allowed**; denied, denied; denied, denied |
| 06 a block for an unknown user | A call it denies | allowed, allowed: The block is dropped |
| 07 `own_prefix`, then a deny | The prefix; below it, two deep; `com.exampleX`; the denied name | allowed each; allowed each; denied, denied; denied, denied |
| 08 a member with no interface | A call | dbus-daemon refuses to start; dbus-broker denies `Echo` and allows another member |
| 09 on the system bus's rules | The allowed interface; another; none; another name; owning | allowed; denied; denied; denied; denied, on both |
| 10 `mandatory` last | The denied member; another | denied, denied; allowed, allowed |
| 11 an allow by interface after a deny | With the interface; without | allowed, allowed; denied, denied |

The bold answers are where the two daemons differ: Cases 1, 3 and 5, as measured on 2026-11-28, and 8.

## 3. The audit of each machine

| | Debian 13 | Fedora 45 |
|---|---|---|
| Policy files, both implementations reading | 41, with 617 rules | 66, with 934 rules |
| Names every user may call whole | 14 | 21 |
| `POL-001` an allow with no destination | 1 (`org.kde.kf6auth`) | 0 |
| `POL-003` every user may own a name | 2 (`com.redhat` printer helpers) | 2 |
| `POL-004` a file reads differently on the two | 39 files | 58 files |
| `AUD-001` a root service every user may call, scoring 9 or worse | 3: udisks2, realmd, avahi, all 9.4 UNSAFE | 3 |
| `AUD-002` actions any client gets without a prompt | 7 services | 28 services |
| `AUD-005` permission files not readable | `/etc/polkit-1/rules.d` | `/etc/polkit-1/rules.d` |

Debian's figures match the research's worked example (T9), which was made by hand from the same files:
The same 14 names open whole, the one allow with no destination, the two names anyone may own, the three
root services at 9.4. A collection of Debian's system bus took 2.6 s, nearly all of it scoring units.

## 4. What the oracle doesn't cover yet

Rules on replies (`send_requested_reply`), `eavesdrop`, `min_fds` and `max_fds`, and `send_broadcast`
are read, and a probe names them as having no oracle case. Neither machine's policy uses
`send_destination_prefix` or `send_error`, so the differences of cases 3 and 4 had no effect on them; the
interface-less deny of case 1 is in 39 and 58 files.
