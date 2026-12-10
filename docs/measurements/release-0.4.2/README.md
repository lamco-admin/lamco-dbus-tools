# The 0.4.2 release candidate's tarballs, on three machines

*Run 2026-12-10 on test VMs, with trial tarballs built by the release process from commit `50ab568`,
unsigned. The script is [`release-0.4.0/phase1.sh`](../release-0.4.0/phase1.sh), run as the
desktop's logged-in user with `KERNEL=1`, and each `.txt` here is what it printed. Each machine was left as
it was found, its updates included.*

A first run, on 2026-12-09 and 2026-12-10 with a build of `02ab7fc`, passed too, and its logs are kept here
as `first-build-02ab7fc-*.txt`. The helper changed after it: It now sends its first frame once the bus has
made it a monitor, which the tests wait for. So everything ran again on the build that ships.

| Machine | Bus | Tarball |
|---|---|---|
| Fedora 44 Workstation, GNOME, kernel 7.3.4 | dbus-broker 37, package 37-8.fc44 | x86_64 |
| Debian 13, GNOME, 64-bit ARM, emulated (`SETTLE=10 DURATION=20`) | dbus-daemon 1.16.2, package 1.16.2-2 | aarch64 |
| Ubuntu 26.04.1, GNOME | dbus-daemon 1.16.2, package 1.16.2-2ubuntu4 | x86_64 |
| Debian 13, a development machine, without the kernel part | dbus-daemon 1.16.6, package 1.16.6-0+deb13u1 | x86_64 |

On each, every step passed:

- Each of the five programs printed 0.4.2.
- `dbussee check` on the session bus and the system bus named the bus, its version and, new in 0.4.2, the
  package behind it: Through rpm on Fedora and dpkg on Debian and Ubuntu. Both dbus-daemon packages are of
  1.16.2 and gave `BUS-006`, the notice that the upstream version predates fixes the package may carry,
  and not `BUS-003`, which 0.4.1 gave them. Neither machine had taken its update with the fixes.
- A recording of the session bus while `dbusdo` called the bus 50 times, every call joined, read back with
  `dbustell health` and `timing --caller`. On the ARM machine, two minutes after its desktop came up,
  the recording also held the desktop starting its own services slowly; on Fedora, as with 0.4.0, its own
  calls to start services still waiting when the recording ended (`CALL-001`). On Ubuntu the second run
  caught GNOME's accessibility bus taking its name 31 ms before GNOME set `DISPLAY`, `XAUTHORITY` and
  `GNOME_SETUP_DISPLAY` for services (`ACT-005`), so it runs without them.
- The system bus recorded by an ordinary user through the helper, installed with the tarball's
  `scripts/install-helper`. On dbus-daemon 1.16.2 that took `--accept-known-flaw`, as the how-to says,
  and on 1.16.6 nothing: No finding of the version, and no flag.
- The kernel part from the tarball's systemd unit, splitting 100 of 100 calls through all eight sockets.

The tarballs of the second run:

```text
98301ef7071b26e2b4d5bdeefa1dfe1a93e46d15cef33a553de67e7fd3940d11  lamco-dbus-tools-0.4.2-aarch64-unknown-linux-musl.tar.gz
3f4653187bc9e5e6e2841bb5ef718c7b54b435aa424882316daa08bb7fefd27e  lamco-dbus-tools-0.4.2-x86_64-unknown-linux-musl.tar.gz
```
