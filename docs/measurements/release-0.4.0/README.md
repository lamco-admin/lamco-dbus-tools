# The 0.4.0 release tarballs, on three machines

*Run 2026-12-04 on test VMs, with trial tarballs built by the release process from commit `88eed56`, unsigned.
`phase1.sh` ran each, and each `.txt` here is what it printed. Each log gives the tarball's SHA-256.*

The release process builds the tarballs in a container from a tag, so what ships isn't the build the rest of
the measurements used. These runs are of that build: The programs out of the tarball, the helper installed
with the tarball's `scripts/install-helper`, and the kernel part installed from the tarball's systemd unit,
as `docs/how-to/enable-the-kernel-part.md` says. Each machine was left as it was found.

| Machine | Bus | Tarball |
|---|---|---|
| Fedora 44 Workstation, GNOME, kernel 7.3.4, SELinux enforcing | dbus-broker 37 on both buses | x86_64 |
| Ubuntu 26.04 LTS, GNOME | dbus-daemon 1.16.2 on both buses | x86_64 |
| Debian 13, GNOME, kernel 6.12.94, 64-bit ARM, emulated | dbus-daemon 1.16.2 on both buses | aarch64 |

On each, every step passed:

- Each of the five programs printed 0.4.0, and `dbussee` is a static program for the machine's architecture.
- `dbussee check` on the session bus and the system bus named the bus and its version. On dbus-daemon 1.16.2
  it gave `BUS-003`, the monitoring flaw fixed in 1.16.4, as it should.
- A recording of the session bus while `dbusdo` called the bus 50 times, read back: `dbustell health`, and
  `dbustell timing --caller` with every call joined.
- The system bus recorded by an ordinary user through the helper, as a member of `lamco-dbus-monitor`, with
  `--accept-known-flaw` on dbus-daemon 1.16.2 as the how-to says.
- The kernel part from the tarball's unit: Loaded with its two capabilities, and 100 of 100 calls to the
  user's service manager split at all eight points.

## What the first run found

`fedora-44-first-run-clang14.txt` is the first run on Fedora 44, with tarballs from `55e791f`. The kernel
part didn't load. The unit restarted over and over, and the kernel's verifier refused the in-kernel program:
"R2 min value is negative" at the call that reads a socket's address. The container then was Debian 12,
whose clang 14 compiled the read's size so that the verifier couldn't prove it wasn't negative. Every
earlier run of the kernel part had been built with Debian 13's clang 19, which compiled it so the verifier
passed it.

Two changes, both in `88eed56` and the release build: The size is an unsigned copy behind a compiler
barrier, checked right before the call, so no compiler can lose the bound; and the release container is
Debian 13. The runs above are of that build.

That first run also reported one problem finding on its system-bus recording, which the log cut short. The
same recording on the same machine with the fixed build gave none, so which finding it was isn't recorded.

## What the script needed

On the emulated ARM machine the kernel part took about ten seconds to load, and a recorder took more than a
second to attach. The script's first waits, three seconds for the part and one for a recorder, were too short,
so the first two attempts there reported the part as not running and then left calls out of the recording.
The script now waits for the part's socket, and `SETTLE` and `DURATION` give a slow machine more time. The
ARM log is the run with `SETTLE=10 DURATION=20`.

Calls to the bus itself can't be split at eight points, since the bus answers them without a second
connection. The kernel step calls the user's service manager, as the measurements of the unit did.

## The signed release tarballs

*Run 2026-12-04, after the release was tagged at `741b861` and built and signed by the release process. The
same script, on Fedora 44 (x86_64) and on emulated Debian 13 (64-bit ARM, with `SETTLE=10 DURATION=20`).*

`signed-fedora-44-dbus-broker.txt` and `signed-debian-13-arm64-dbus-daemon.txt` are the two runs, each giving
its tarball's SHA-256. Every step passed on both, and the kernel part split 100 of 100 calls on each.

Both desktops had just started, and the recordings say so. On Fedora 44, a desktop process's request to start
GNOME's portal backend was still waiting 8 s later when the recording ended (`CALL-001`). On the ARM machine,
five starts were still waiting, the longest 29 s, and one call asked for GNOME's Wacom settings service,
which isn't installed there (`ACT-003`). Those are findings about the desktops, made as the toolkit should
make them.

The release's files were then rebuilt with this page and the README's run record added. Its programs are the
same, byte for byte, as the ones run here. Only the tarballs' checksums changed, since the README in them
changed.

## Not run here

- Any 64-bit ARM hardware.
