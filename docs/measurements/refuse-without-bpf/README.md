# `--refuse` where bpf isn't an active security module

*Run 2026-12-02 on Ubuntu 24.04.5 (a test VM, kernel 6.8.0-146), whose active security
modules are `lockdown,capability,landlock,yama,apparmor`. `run.sh` ran it: `run-before-fix.txt` is its output
with the build before the fix, and `run.txt` with the fix.*

The plan had said, by the code, that `dbuskeep kernel --refuse` stops as it starts there, saying so. It didn't.

## Before the fix

```
dbuskeep kernel: hooks on local stream sockets loaded, refusing 1 connections, keeping 600.00 s of events, answering at /var/tmp/nobpf/kernel.sock
```

It ran until the script's 30-second limit ended it. Run again with the rule refusing `/user.slice` a listening
socket, a connection from the test user's session, in `/user.slice/user-1001.slice/session-5.scope`, went
through:

```
dbuskeep kernel: hooks on local stream sockets loaded, refusing 1 connections, keeping 600.00 s of events, answering at /var/tmp/nobpf2/kernel.sock
connect from user.slice: connected, NOT refused
```

The kernel let the refusal attach, as the code expected it wouldn't, and never called it, since a BPF program on
a security hook runs only where bpf is an active security module. So the service said it refused and refused
nothing.

## With the fix

The service reads `/sys/kernel/security/lsm` before it loads anything, and with `--refuse` where bpf isn't
listed it stops:

```
dbuskeep kernel: --refuse needs bpf among the kernel's active security modules, and /sys/kernel/security/lsm lists lockdown,capability,landlock,yama,apparmor: A refusal would attach and never run. Run without --refuse, or boot with bpf added to the lsm= list
```

Exit 1, no process left, no socket, and `/sys/fs/bpf` as before (its one entry, `snap`, is snapd's). Without
`--refuse` the kernel part runs there as usual, and `kernel-status` answers. A unit test holds the check to
Debian 13's list and Ubuntu 24.04's.
