# dbuskeep-kernel.service run as a unit

*Run 2026-12-02 on Debian 13 (a test VM, kernel 6.12.118, dbus-daemon 1.16.2), with version 0.1.0 at
stage 13. `run.sh` ran it and `run.txt` is its output. The unit was installed as
[enabling the kernel part](../../how-to/enable-the-kernel-part.md) says, started but not enabled, and removed
after.*

Stage 11 started the kernel part through `setpriv`, as the user with two capabilities, because SELinux on
Fedora wouldn't let a unit run a program from a home directory. This is the first run of the unit itself.

## What held

- **It starts and runs as designed:** As root, with exactly `CAP_BPF` and `CAP_PERFMON` effective and in its
  bounding set (`CapEff: 000000c000000000`), and `NoNewPrivs` set. It answers at
  `/run/lamco-dbus-tools/keep/kernel.sock`, and `kernel-status` answered both the user and root.
- **The system bus is split at every socket:** A recording of the system bus as root with `--kernel`, while
  100 calls went to logind: All 100 followed through all eight stamps, with 1,260 events.
- **It leaves nothing:** Stopped and removed, `/sys/fs/bpf` had no entries, as before, and no process of it was
  left.

## What it found

**No service built on sd-bus was split.** The first runs here followed none of 100 calls to logind, through the
unit and through `setpriv` alike, while calls to a GDBus service were all followed. sd-bus asks for its peer's
credentials before it connects, and the kernel then gives its socket an abstract address of its own. The hooks
took a socket's own address when it had one, so they never looked at the peer's, which is the bus's. That
left out logind, timedated, hostnamed and the rest of systemd's services on the system bus, and the user's own
service manager on the session bus. Fixed in the hooks the same day: The peer's address is looked at whenever
the socket's own isn't a bus's. The split test runs again with a service whose socket does what sd-bus does,
and fails without the fix (0 of 200) on dbus-daemon and dbus-broker. The 100 of 100 above is with it.

**The unit couldn't serve a user's own bus.** A recording of the user's session bus with `--kernel` got:

```
refused - the kernel part refused: /run/user/1000/bus couldn't be read: Permission denied (os error 13)
```

The kernel part checks a bus socket's owner before it gives that bus's events to a user. As the unit, it runs
as root with only its two capabilities, and without `CAP_DAC_READ_SEARCH` it can't look inside
`/run/user/1000`, which is mode 0700. It was fixed the same day: Where the socket can't be looked at, the
asker is held to the user of the bus's own process. The bus is at one end of every connection to it, so the
one process at an end of every connection seen from both ends, the asker's own set aside, is the bus, and its
user is in `/proc/PID/status`, which anyone may read. No capability is added.

## A user's own bus, through the unit

*Run 2026-12-02 on Debian 13 with LXQt and Wayfire (a test VM, kernel 6.12.118), the session bus
dbus-daemon 1.16.2, with the fix. `run-session.sh` ran it and `run-session.txt` is its output.*

- **The user's session bus, split:** 100 of 100 calls to the user's own service manager, which is sd-bus, and
  100 of 100 to LXQt's notification service, which is Qt, followed through all eight stamps, from 2,513 events.
- **A bus of root's:** A private bus run as root, in a directory of root's, asked for by the user: Refused, by
  the socket's owner, since root may look in its own directory. The refusal by the bus's process is the next
  run.
- **It leaves nothing:** `/sys/fs/bpf` empty before and after, and the unit, its binary and its directory gone.

## Another user's bus, refused by its process

*Run 2026-12-02 on the same VM, with the same build. `run-other-user.sh` ran it and `run-other-user.txt` is
its output.*

A temporary user, `dbtest`, ran a private dbus-daemon in a directory of its own, mode 0700, which the unit can't
look into. The test user asked the unit for that bus:

- Before the bus was watched: Refused, as not watched.
- `watch`: Granted. Watching only adds the bus to the hooks; its events are what's held back.
- `events`, after `dbtest` made three calls on its bus: Refused, "a bus of user 997's, by its process, and a bus's
  events go only to the user whose bus it is, and root". The process at an end of every connection seen was
  `dbtest`'s dbus-daemon.

`dbtest` was removed afterwards, and `/etc/passwd`, `group`, `shadow`, `subuid` and `subgid` and the setuid list
were byte for byte as before.

## On Fedora 44 with SELinux enforcing, and on Ubuntu 24.04

*Run 2026-12-02 on a test host: Fedora 44 Workstation (a test VM, kernel 7.3.4, SELinux enforcing, GNOME logged in) and
Ubuntu 24.04.5 (a test VM, kernel 6.8, sway logged in, bpf not an active security module). `run-distro.sh` ran
both; `run-fedora-44.txt` and `run-ubuntu-24.04.txt` are their outputs.*

The unit was installed as the how-to says, with `restorecon` on Fedora, started, used and removed.

| | Fedora 44, SELinux enforcing | Ubuntu 24.04 |
|---|---|---|
| The unit's process | Root, `system_u:system_r:unconfined_service_t`, exactly `CAP_BPF` and `CAP_PERFMON` | Root, unconfined, exactly the two |
| The system bus, 100 calls to logind | 100 of 100 split | 100 of 100 split, recorded with `--accept-known-flaw`: dbus-daemon 1.14.10 |
| The session bus, 100 calls to the user's service manager | 100 of 100 split | 100 of 100 split |
| The session bus, 100 calls to the notification service | 100 of 100 split | Not run: sway runs no notification service |
| SELinux denials during the run | None | (no SELinux) |
| Messages not followed | 402 of 18,024 events, with 348 headers split across two buffers, on a desktop still starting | 0 of 2,569 |

So stage 11's reason for running the part through `setpriv`, that SELinux on Fedora wouldn't let a unit run a
binary from a home directory, doesn't hold for the unit as installed: From `/usr/bin` it runs under the policy
with no denial. On Fedora the user's service manager answered slowly in that run, its 95th percentile 1.41 s
in the service, while GNOME was still starting after boot; the split put the time in the service, not the bus.

