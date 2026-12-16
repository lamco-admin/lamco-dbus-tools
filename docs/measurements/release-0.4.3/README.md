# The 0.4.3 release candidate's tarballs, on four machines

*Run 2026-12-16 on test VMs and one development machine, with trial tarballs built by the release process, unsigned.
The script is [`release-0.4.0/phase1.sh`](../release-0.4.0/phase1.sh), run as the desktop's logged-in user, and
each `.txt` here is what it printed. Each machine was left as it was found.*

The first run, of a build of `2b54d4d`, passed every step on all four machines and found one defect: An ordinary
user's `dbussee check` of the system bus no longer named its version, and so no longer gave `BUS-006` for an old
dbus-daemon. The cause was the rule that a bus's program is run for `--version` only when its process belongs to the
user running the tool or to root: The system bus's daemon runs as an account of its own (`messagebus`, `dbus`).
The fix, `82cf01a`, trusts the machine's own system bus. A second, shorter run of a build of `82cf01a` shows the
version again. Those logs are the unprefixed files; the first run's are kept as `first-build-2b54d4d-*.txt`.

| Machine | Bus | Tarball | First run (`2b54d4d`) | Second run (`82cf01a`) |
|---|---|---|---|---|
| Fedora 44 Workstation, GNOME, kernel 7.3.4 | dbus-broker 37, package 37-8.fc44 | x86_64 | Every step, with the kernel part | Every step but the kernel part |
| Debian 13, GNOME, 64-bit ARM, emulated (`SETTLE=10 DURATION=20`) | dbus-daemon 1.16.2, package 1.16.2-2 | aarch64 | Every step, with the kernel part | Every step but the kernel part |
| Ubuntu 26.04.1, GNOME | dbus-daemon 1.16.2, package 1.16.2-2ubuntu4 | x86_64 | Every step, with the kernel part | Not run again |
| Debian 13, a development machine, without the kernel part | dbus-daemon 1.16.6, package 1.16.6-0+deb13u1 | x86_64 | Every step | Every step |

The Ubuntu machine was not run again: The change is in shared code that the other three exercise, and the
second run was kept to the steps it touches.

On each, every step passed (exit 0). In the first run:

- Each of the five programs printed 0.4.3.
- `dbussee check` on the session bus and the system bus ran, and on the system bus it named no version on any machine.
- A recording of the session bus while `dbusdo` called the bus, read back with `dbustell health` and `timing`.
- The system bus recorded by an ordinary user through the helper, installed with the tarball's `scripts/install-helper`.
- On the three machines with the kernel part, the kernel part from the tarball's systemd unit splitting 100 of
  100 calls through all eight sockets.

In the second run, `dbussee check` named the system bus's version on all three machines: dbus-daemon 1.16.6 on the
development machine, dbus-broker 37 on Fedora and dbus-daemon 1.16.2 on the ARM machine, each by the file its command
line names, with the package behind it. The helper's recording of the system bus on 1.16.6 no longer printed the
refusal about an unreadable version.

The tarballs of the first run:

```text
7576118aadc30f0572a4ec7be01878944d72a45045828af848421b2662f20777  lamco-dbus-tools-0.4.3-aarch64-unknown-linux-musl.tar.gz
ae157f0a5246164691acf79216848c718f6dbfc4e1b0c017111658cb4f3ed502  lamco-dbus-tools-0.4.3-x86_64-unknown-linux-musl.tar.gz
```

The tarballs of the second run:

```text
a76c583d54964ce586bbbad2e5e7d906a291e644c7018ff89fcf8db08fb15f50  lamco-dbus-tools-0.4.3-aarch64-unknown-linux-musl.tar.gz
e0148bd2b6f80fb83c8dbc54d4e1d6b163325d888773cda0a9d7250195d295a3  lamco-dbus-tools-0.4.3-x86_64-unknown-linux-musl.tar.gz
```
