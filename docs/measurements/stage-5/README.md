# Stage 5: The helper with privilege, on Debian 13 and Fedora

Run 2026-11-29 on two test VMs: deb13-gnome (Debian 13, GNOME, dbus-daemon 1.16.2) and fedora45-gnome
(Fedora 45 Workstation, GNOME, dbus-broker 37). On each, as user over ssh, `vm-run.sh` installed the helper with sudo, recorded the system bus for 20 s
as user, checked what the helper promises, read the recording unprivileged, and removed everything it had
installed. The recordings stayed on the VMs and were deleted there.

Static builds of `dbussee`, `dbussee-monitor` and `dbustell` at commit f38d446. user joined the group for the
run through `sg lamco-dbus-monitor`, which counts as a fresh login does.

| | Debian 13, dbus-daemon 1.16.2 | Fedora 45, dbus-broker 37 |
|---|---|---|
| Installed | `-rwsr-x--- root lamco-dbus-monitor` | The same |
| Run by someone outside the group | `Permission denied`, from the file's mode | The same |
| The known flaw | Refused, by `record`, until `--accept-known-flaw` | Not this bus's |
| Recorded as user | 734 messages in 20 s, ended as asked | 4561 messages in 20 s, ended as asked |
| The running helper's uids | 0 0 0 | 0 0 0 |
| user's SIGSTOP to the helper | `Operation not permitted`; the helper ran on | The same |
| Read with `dbustell` as user | 24 well-known names, 78 connections; PackageKit's calls the slowest | 23 names, 37 connections; one call left unanswered (`CALL-001`); polkit's `CheckAuthorization` called 53 times, at most 211 ms |
| Removed | The helper, its directory, the group, user's membership | The same |

So an ordinary user with the helper installed records the system bus on both, and the analyzer runs
unprivileged on the result, which is the first half of stage 5's done criterion. The second half, a recorder
held stopped by SIGSTOP behind the helper detached by it before either bus acts, is `tests/helper.rs` on
private buses of both implementations.
