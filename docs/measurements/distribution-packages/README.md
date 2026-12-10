# A distribution's dbus package, and the fixes its version predates

*Run 2026-12-09 in fresh containers of Ubuntu 24.04, Debian 12 and Debian 13, each with the dbus package its
archive had that day, with a static development build, version 0.4.2. `run.sh` ran it, and `run.txt` is what
it printed.*

dbus 1.16.4 fixed a crash of a monitored system bus (CVE-2026-120749), and 1.16.6 two flaws that let a
service forge answers to calls (CVE-2026-143951 and CVE-2026-143952). Distributions carry those fixes under
the upstream version they patched: Ubuntu 24.04's dbus 1.14.10-4ubuntu4.2 and Debian 12's 1.14.10-1~deb12u2
are both 1.14.10 to `dbus-daemon --version`. A finding read from that version alone would call each of them
vulnerable, so `dbussee` asks the package manager which package owns the bus's program and reads its release.

| Container | Package | What `dbussee check` said |
|---|---|---|
| Ubuntu 24.04.5 LTS | dbus-daemon 1.14.10-4ubuntu4.2 | `BUS-006`, a notice: The upstream version predates both fixes, and the package's own changelog or security notices say whether it has them |
| Debian 12 | dbus-daemon 1.14.10-1~deb12u2 | `BUS-006`, the same |
| Debian 13 | dbus-daemon 1.16.6-0+deb13u1 | Nothing of the version |

Both 1.14.10 packages carry the fixes of 1.16.6, as Ubuntu's notice USN-9728-1 and Debian's security tracker
say, which is why a package is never called vulnerable by its upstream version. `BUS-005`, the problem, is
kept for a dbus-daemon no package owns, built from upstream's sources: [A forged answer to a call](../../use-cases/a-forged-answer-to-a-call/README.md)
shows it on 1.16.4.

`INS-001` in each is the container's: It has no machine id, so the capture can't name the machine.
