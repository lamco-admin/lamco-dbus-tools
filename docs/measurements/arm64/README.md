# The kernel part and its unit on Fedora and Ubuntu for 64-bit ARM

*Run 2026-12-02 on a test host, each machine emulated (`qemu-system-aarch64` with TCG, 8 vCPUs, 4 GB) and made for the
run from its distribution's cloud image by `make-vm.sh`, then removed: Fedora 44 Cloud Base (kernel 6.19.10,
SELinux enforcing, dbus-daemon 1.16.4 and dbus-broker 37) and Ubuntu 24.04.5 (kernel 6.8.0, bpf not an active
security module, dbus-daemon 1.14.10). The toolkit's static aarch64 build, version 0.1.0. `arm-run.sh` ran
stage 11's checks and `docs/measurements/kernel-unit/run-distro.sh` the unit; the four `.txt` files are their
outputs.*

Stage 11 had taken Debian 13 as its ARM machine; these two legs were added on 2026-12-02.

| | Fedora 44, aarch64 | Ubuntu 24.04, aarch64 |
|---|---|---|
| The kernel part through `setpriv`, two capabilities | Loaded | Loaded |
| The split at every socket, the test suite's four cases | All four passed: dbus-daemon and dbus-broker, each with a service passing credentials | The two on dbus-daemon passed; dbus-broker isn't installed, and its two said so |
| The hooks' cost to a socket that isn't a bus's, a write and read | About 92 µs without, 110 µs with | About 88 µs without, 105 µs with |
| `dbuskeep-kernel.service`, the system bus, 100 calls to logind | 100 of 100 split | 100 of 100 split, with `--accept-known-flaw` |
| The unit, the user's session bus, 100 calls to the service manager | 100 of 100 split | 100 of 100 split |
| SELinux denials during the run | None, enforcing | (no SELinux) |
| Left afterwards | `/sys/fs/bpf` empty, no process, the unit gone | The same |

Under emulation every figure is about 70 times what the same machine would take on its own processor, so the
cost here says only that the hooks run on both kernels, not what they cost a real ARM machine. Debian 13's ARM
leg of stage 11 was measured the same way.
