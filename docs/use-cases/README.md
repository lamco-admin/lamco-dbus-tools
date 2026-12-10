# Use cases

Each is a problem worked from its symptom to its cause and fix, on a real machine with the programs as
built, and keeps its own evidence: The script that ran it and every output quoted. The services,
applications and policy files in them are made up for the page, so a run can be repeated anywhere.

| Page | The problem | Run on | Stages |
|---|---|---|---|
| `a-window-that-stalls/` | A window takes 15 seconds to open: Two programs wait on each other. The ring catches it, the pending lens names the ring | Debian 13, session bus | 2, 3 |
| `access-denied-on-the-system-bus/` | "Access denied" on the system bus, caught with the ring and traced to the rule that decided it | Debian 13, dbus-daemon | 2, 3, 5, 8 |
| `an-app-that-cant-reach-a-service/` | A Flatpak application gets "service unknown": A grant it lacks, read in its layers, seen from inside, and probed on the real proxy | Fedora 45, xdg-dbus-proxy 0.1.9 | 7 |
| `a-service-started-too-early/` | A session service that runs without what a login script set a second later: `ACT-005` names it and the variable | Fedora 45, dbus-broker | 4, 12 |
| `a-latency-regression-caught-in-ci/` | A service change that leaves the median where it was and puts 30 ms in the 99th percentile, failing a CI job in both tools and its JUnit report | Debian 13, `dbus-run-session` | 6, 12 |
| `a-client-broken-by-a-changed-signature/` | An argument added to a method breaks every old caller; the service's CI catches it from the stored XML, and an added method passes | Debian 13, `dbus-run-session` | 10 |
| `a-policy-that-reads-differently/` | A policy file that refuses a method on dbus-daemon and not on dbus-broker, named by the audit and settled on both daemons | Debian 13, private buses | 8 |
| `a-slow-call-the-bus-or-the-service/` | One call in twenty takes 15 ms: The split at every socket puts it in the service, and on a flooded bus puts the tail in the bus and its sockets | Debian 13, dbus-daemon, the kernel part | 6, 11 |
| `an-upgrade-that-slowed-a-call/` | After an upgrade a call takes three times as long and the service took a new name: Compared with its timing and a JUnit report, then scrubbed, bundled, exported and imported back | Debian 13, private dbus-daemon | 3, 6 |
| `a-dialog-that-hangs-now-and-then/` | A service that sometimes never answers: The moment taken after it happened from what `dbuskeep` kept, watched live, a rule that doesn't take the answers, and a recording left running until a file appears | Debian 13, private dbus-daemon | 2, 3, 9, 14 |
| `a-crash-reproduced-from-a-recording/` | A settings service that crashes when a dark theme is applied: The application caught behind the relay, the crash replayed from the recording, and the reproduction handed over as a chain and a script | Debian 13, private dbus-daemon | 6, 13 |
| `a-package-that-opened-the-system-bus/` | One line of a package's policy file lets every user call every method of every system service: Found against a baseline, written as SARIF, asked of the files and of the real daemon | Debian 13, crafted trees, dbus-daemon | 8 |
| `a-calculator-and-what-its-sandbox-lets-it-reach/` | A real Flathub application's grant read as Flatpak reads it, its running proxy probed with the instance's own options, and what it called while starting | Fedora 45, GNOME, Flatpak 1.18.4 | 7 |
| `a-command-slow-the-first-time/` | `timedatectl` takes six times as long the first time: The service started on demand, recorded on the system bus as an ordinary user through the helper, and found after the fact through the system's `dbuskeep` | Debian 13, dbus-daemon, system bus | 4, 5, 9, 13 |
| `a-desktop-service-slow-to-appear/` | A session service takes 2.6 s to answer its first call: `ACT-002`, the service's own line, and the unit the bus named, which isn't named after the bus name | Debian 13, GNOME, dbus-daemon | 4, 12, 13 |
| `a-program-kept-off-a-bus/` | Programs started in one slice kept off a bus at `connect` by the kernel part, the refusal recorded beside the messages | Debian 13, the kernel part | 11 |
| `a-forged-answer-to-a-call/` | A service sending its caller a signal, a method call and another connection's return, each posing as the answer: What dbus-daemon 1.16.6 and 1.16.4 and dbus-broker 37 deliver, what libdbus 1.16.4 and 1.16.6 take, and `CALL-006` in each recording | Debian 13, private buses | 2, 3, 6 |
| `every-finding/` | Each finding made to happen on purpose, from something small and known, with what the toolkit said: 32 of the catalog's 57 | Debian 13, private dbus-daemon buses, crafted files | 2 to 14 |

Each stage from 3 to 12 has its use case.
