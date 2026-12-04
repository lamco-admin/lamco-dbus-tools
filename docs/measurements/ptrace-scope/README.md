# A Flatpak proxy's options under each `ptrace_scope`

*Run 2026-12-02 on Fedora 44 Workstation (a test VM, kernel 7.3.4, SELinux enforcing, GNOME logged in), with
version 0.1.0 at stage 13. `run.sh` ran it and `run.txt` is its output. GNOME Calculator 51.1 was installed from
Flathub for the user and removed after; `kernel.yama.ptrace_scope` was set with `sysctl -w` only, and the machine
rebooted after to restore its own, 0.*

Stage 7 read a running proxy's options back with `ptrace_scope` 1 and said a stricter setting might refuse it.
Here the calculator ran, and at each setting from 0 to 3:

| `ptrace_scope` | `sandbox show`: the running proxy's options | `SBX-005` | `sandbox probe --instance` |
|---|---|---|---|
| 0 | Read back, both proxies (the session bus's and the accessibility bus's) | None | 384 of 384 as the evaluator said |
| 1 | Read back | None | 389 of 389 |
| 2 | Read back | None | 389 of 389 |
| 3 | Read back | None | 389 of 389 |

The setting doesn't stand in the way. Yama restricts attaching to a process with ptrace; reading what a process of
the same user has open, which is how the options are read back, isn't attaching. (The probe's count differs by
setting only in the names the bus had at the moment.)

## Put right on the way

The run removes only the Flatpak refs that weren't installed before. Uninstalling the calculator's runtime,
GNOME Platform 51, also took `org.freedesktop.Platform.codecs-extra//26.08-extra`, which was installed before the
run, as a related ref of that runtime: `run.txt` ends with "flatpak list as before: NO". It was installed again
for the user from Flathub, and the list then matched the start, ref for ref. The scripts that install an
application for a run now uninstall with `--no-related`.
