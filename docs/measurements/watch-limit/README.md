# The kernel part's limit on watched buses, against the loaded part

*Run 2026-12-04 on Fedora 44 Workstation (a test VM, kernel 7.3.4, SELinux enforcing), with the release
tarball of version 0.4.0, its kernel part installed from the tarball's unit. `run.sh` ran it, and `run.txt` is
what it printed.*

The kernel part's hooks hold 64 buses and never let one go, so a user other than root may add at most 8
(`docs/reference/kernel-part.md`). This run is that limit against the loaded part, as an ordinary user: Ten
sockets of the user's own, each asked to be watched, then the first asked for again.

- The first eight were granted, and the ninth and tenth refused: "user 1000 has added 8 buses, the most one
  user may: The hooks hold a fixed number for every user. Root may add more, or restart the part to start
  again".
- Asking again for one already watched was granted, since it adds nothing.
- `dbuskeep kernel-status` then gave 8 buses watched.

The unit, its program and the test's sockets were removed afterwards.
