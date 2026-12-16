# lamco-dbus-tools

lamco-dbus-tools, from Lamco Development LLC, is five programs that show what happens on D-Bus, the message
bus every Linux desktop and most Linux systems run on: Who called whom, how long each answer took and where that time went, what a policy file allows and on
which bus implementation, what a sandboxed application may reach, and what changed between two versions of a
service. They record without harming the bus, read what they recorded with no bus at all, and drive a bus
with every act they make recorded and timed.

This is version 0.4.3, licensed MIT OR Apache-2.0. It's been built and run on Debian 13, Fedora 45 and Ubuntu
24.04, on dbus-daemon and dbus-broker, on x86_64 and 64-bit ARM. [What has been run](#what-has-been-run-and-where)
is listed below, with [what hasn't](#what-hasnt-been-run).

This public repository is a mirror of a private development tree, written once for each release. A pull
request is read and applied there as a patch, and its author is credited in the release that holds it.
[CONTRIBUTING.md](CONTRIBUTING.md) says how.

## Install

### A release tarball

Each release on the [releases page](https://github.com/lamco-admin/lamco-dbus-tools/releases) has a tarball
named `lamco-dbus-tools-<version>-<target>.tar.gz` for each of its targets. A tarball holds the five
programs, `dbussee`, `dbusdo`, `dbustell`, `dbuskeep` and `dbussee-monitor`, with this README, the changelog,
the security policy, the two license files, a man page for each program under `doc/man/`, the systemd units
for `dbuskeep` under `packaging/`, and `scripts/install-helper`.

| Target | What it needs to run |
|---|---|
| `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` | Nothing. The programs are statically linked, with the kernel part built in, and can be copied to any Linux machine of that architecture |

```bash
tar -xzf lamco-dbus-tools-<version>-<target>.tar.gz
cd lamco-dbus-tools-<version>-<target>
./dbussee --version
```

Run them from there, or copy them to a directory on your `PATH`. Keep `dbussee-monitor` in the directory
`dbussee` is in, which is where `dbussee` looks for it first on a user's bus. To let the members of one group
record the system bus without root, install the helper setuid with
`sudo scripts/install-helper ./dbussee-monitor`; [SECURITY.md](SECURITY.md) says what it then does.

### Verifying a download

A release also has `SHA256SUMS`, one file over every tarball, with its signature `SHA256SUMS.asc`, and a
signature beside each tarball (`.tar.gz.asc`). They're made with the release key of Lamco Development LLC,
whose fingerprint is `CA11F781516743D5D9A1A12F17B95B68A50CD3A7`; the signing subkey that `gpg` names in its
output is `405CB1E36258DA1DA406A852A236DDB84E0EC96E`.

```bash
gpg --keyserver hkps://keyserver.ubuntu.com --recv-keys CA11F781516743D5D9A1A12F17B95B68A50CD3A7
gpg --verify SHA256SUMS.asc SHA256SUMS            # the list is the one that was signed
sha256sum --check --ignore-missing SHA256SUMS     # the tarball you have is the one in the list
```

### From crates.io

```bash
cargo install lamco-dbus-tools                     # the five programs, without the kernel part
cargo install lamco-dbus-tools --features kernel   # with dbuskeep kernel
```

That builds and installs `dbussee`, `dbusdo`, `dbustell`, `dbuskeep` and `dbussee-monitor` from source,
and needs Rust 1.89 or later. The default build needs nothing else. `--features kernel` compiles the
in-kernel programs, and needs clang and libbpf's headers (`clang` and `libbpf-dev` on Debian and Ubuntu).
`cargo binstall lamco-dbus-tools` takes a release's tarball in place of a build; it doesn't check the tarball's GPG signature, which [Verifying a download](#verifying-a-download) does. The crate is
published from this repository at each release's tag.

To install the helper setuid for the system bus, run `scripts/install-helper` from this repository with
the path of the installed program: `sudo scripts/install-helper ~/.cargo/bin/dbussee-monitor`.

### From source

See [the first five minutes](#the-first-five-minutes) and [Building](docs/how-to/build.md).

## What it's for

Each of these is a page that starts from a symptom and ends at its cause, run for real, with its script and
every output:

| The trouble | The page |
|---|---|
| A window takes 15 seconds to open, every time, and no log says why | [Two programs waiting on each other](docs/use-cases/a-window-that-stalls/README.md) |
| A dialog hangs now and then, and by the time anyone looks it's over | [Taking the moment after it happened](docs/use-cases/a-dialog-that-hangs-now-and-then/README.md) |
| A call is slow, and nobody knows whether it's the bus or the service | [The bus or the service?](docs/use-cases/a-slow-call-the-bus-or-the-service/README.md) |
| An upgrade slowed a call, and upstream needs evidence | [A capture to send upstream](docs/use-cases/an-upgrade-that-slowed-a-call/README.md) |
| A service crashes on one request, and its developers can't make it happen | [Reproduced from a recording](docs/use-cases/a-crash-reproduced-from-a-recording/README.md) |
| A service starts without what the session set later | [A service started too early](docs/use-cases/a-service-started-too-early/README.md) |
| "Access denied" on the system bus | [Which rule, and what to change](docs/use-cases/access-denied-on-the-system-bus/README.md) |
| A package's policy file opened the system bus to everyone | [Found against a baseline](docs/use-cases/a-package-that-opened-the-system-bus/README.md) |
| A policy file means something else after a switch to dbus-broker | [A policy that reads differently](docs/use-cases/a-policy-that-reads-differently/README.md) |
| A Flatpak application can't reach a service | [The grant it lacks](docs/use-cases/an-app-that-cant-reach-a-service/README.md) |
| A changed signature broke old clients | [Caught in the service's own CI](docs/use-cases/a-client-broken-by-a-changed-signature/README.md) |
| A change made one call in fifty slow, and the median didn't move | [A latency regression caught in CI](docs/use-cases/a-latency-regression-caught-in-ci/README.md) |
| `timedatectl status` is slow the first time after a while, then answers at once | [Slow the first time](docs/use-cases/a-command-slow-the-first-time/README.md) |
| File previews take seconds the first time after login, then appear at once | [A desktop service slow to appear](docs/use-cases/a-desktop-service-slow-to-appear/README.md) |
| What a sandboxed calculator can reach on the bus | [A calculator and its sandbox](docs/use-cases/a-calculator-and-what-its-sandbox-lets-it-reach/README.md) |
| Programs under test mustn't reach the developer's own bus | [A program kept off a bus](docs/use-cases/a-program-kept-off-a-bus/README.md) |
| Is anything forging answers to calls, the trick of CVE-2026-143951? | [A forged answer to a call](docs/use-cases/a-forged-answer-to-a-call/README.md) |
| What every finding looks like | [Every finding, made to happen](docs/use-cases/every-finding/README.md) |

## The five programs

| Program | What it does | Can it change anything? |
|---|---|---|
| `dbussee` | Watches and reads a bus: Who's on it, its traffic, its policy, its sandboxes, a service's interfaces | No. It doesn't change a bus: It asks the bus, with the flag that forbids starting a service, reads the system's files, and runs a few read-only programs (the bus's own with `--version`, the package manager, `systemctl`, `journalctl`) |
| `dbusdo` | Drives a bus: Calls, signals, properties, names, replays, load, a program behind a recording relay; every act recorded with its timing | Yes: Its calls are real calls, made as you |
| `dbustell` | Reads what `dbussee` and `dbusdo` wrote: Timing, waits, names, errors, signals, findings, comparisons, audits | No. It needs no bus at all |
| `dbuskeep` | An optional service that keeps the last minutes of a bus with one monitor, so a fault can be taken after it happened | It watches; it changes nothing on the bus |
| `dbussee-monitor` | A small helper that lets the members of one group record the system bus without root | It watches, in a process of its own |

A recorder that falls behind lets go of the bus before the bus has to act, and its capture says where it
stopped. [Doing no harm](docs/explanation/doing-no-harm.md) says what each bus does when a recorder can't keep
up, measured.

## The first five minutes

From a release tarball, skip to the next step. Otherwise build it (Rust 1.89 or newer; it links no C
library):

```bash
git clone https://github.com/lamco-admin/lamco-dbus-tools.git && cd lamco-dbus-tools
cargo build --release
export PATH=$PWD/target/release:$PATH
```

Ask your session bus what it is, and check it:

```console
$ dbussee check
Bus (session): dbus-daemon 1.16.6
    Read from the process behind the bus, and what its program prints for --version.
    Its package: dbus-daemon 1.16.6-0+deb13u1 (dpkg).
Names: 42 well-known, 57 connections, 62 names that can be started
Instrument: 150 questions, all to the bus itself and none able to start a service
Findings: 0 problems, 0 notices
```

Record five seconds of everything on it, while `dbusdo` calls the bus 50 times:

```console
$ dbussee record --all --duration 5 --out first.json &
$ dbusdo call --repeat 50 org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.GetNameOwner s org.freedesktop.DBus
50 calls, 50 answered, 0 not with a reply. At the caller: min 40.01 µs, median 46.26 µs, 95th 76.44 µs, 99th 93.77 µs, max 93.77 µs
capture written to first.json
109 messages recorded. Stopped: the duration ran out.
```

The file is created readable by its owner only (mode 0600), as is every file `dbussee`, `dbusdo` and
`dbustell` write that holds what crossed a bus. A scrubbed copy is not: It keeps the ordinary mode, since it's
made to be attached to a report. [SECURITY.md](SECURITY.md) has the detail.

Then read it, with no bus needed:

```console
$ dbustell timing first.json --by method
51 calls asked for a reply: 51 replied, 0 answered with an error, 0 had no answer by the end. 0 asked for none.
...
DESTINATION  METHOD                              CALLS    ERR        MIN     MEDIAN       95TH       99TH        MAX
-            org.freedesktop.DBus.Hello              1      0    6.63 µs    6.63 µs    6.63 µs    6.63 µs    6.63 µs
-            org.freedesktop.DBus.GetNameOwner      50      0    2.05 µs    2.72 µs    5.01 µs    5.64 µs    5.64 µs
```

The same 50 calls took a median of 46 µs at the caller and 2.7 µs at the bus: The rest is the two trips
across the socket and the caller's own work. [Time on a bus](docs/explanation/time-on-a-bus.md) says what
each figure holds; `dbuskeep kernel` [splits it at every socket](docs/how-to/time-a-call.md). Every output
above is from a run on a desktop's own session bus,
[`docs/measurements/stage-13/first-minutes/`](docs/measurements/stage-13/first-minutes/run.txt).

## Where to go next

- **Lessons:** [Your first recording](docs/tutorial/first-recording.md), [Driving a service](docs/tutorial/driving-a-service.md),
  [Auditing a machine](docs/tutorial/auditing-a-machine.md).
- **One task each:** [The how-to guides](docs/how-to/), from [which bus a machine runs](docs/how-to/which-bus.md) to
  [enabling the kernel part](docs/how-to/enable-the-kernel-part.md).
- **Every command and flag:** `<program> help <command>`, the man pages in `doc/`, and the
  [command references](docs/reference/commands/), all from one registry.
- **Formats and catalogs:** [Captures](docs/reference/captures.md), [findings](docs/reference/findings.md),
  [exit codes and flags](docs/reference/exit-codes-and-flags.md), and the rest of [the reference](docs/reference/).
- **Why it works the way it does:** [What it is](docs/explanation/what-it-is.md),
  [what it can't see](docs/explanation/what-it-cannot-see.md), [two bus implementations](docs/explanation/two-bus-implementations.md),
  [the tools that exist](docs/explanation/existing-tools.md).
- **What's documented where:** [The coverage table](docs/reference/coverage.md), generated from the build.

## Help

Three forms, from one registry:

```
dbusdo --help          # the flags, and a table of commands
dbusdo help            # every command with its syntax
dbusdo help retry      # one command in full: Syntax, arguments, examples, needs, gates, layer, maturity
```

Asked for anything else, a program says it doesn't know the command and exits 2.

## Every command

| Command | Does |
|---|---|
| `dbussee bus` | Asks the bus (session, system, accessibility, or any by address) for its id, features, interfaces, statistics, the names it can start and its own credentials, reads the process those name in `/proc`, and runs that program with `--version` when it's the same user's or root's and a bus program. Says which program is the bus and how it knows |
| `dbussee names` | Lists every well-known name with its owner and the connections queued for it, and every connection with the bus's credentials for it and its process's short name and control group |
| `dbussee observe` | Both, as one capture |
| `dbussee check` | Observe, then the health summary |
| `dbussee record` | Listens to a service (`--service`), to what match rules take (`--match`) or to everything (`--all`), and keeps each message: In memory, as a stream written as it comes (`--stream`), or as a ring of the last seconds kept when an error, a call left waiting or SIGUSR1 fires it (`--ring`). Bodies as their length unless asked for more. `--pcap` writes the bytes beside, for Wireshark |
| `dbussee journal` | The bus's and the service manager's journal lines for a span, and what the services it started wrote |
| `dbussee stats` | The bus's own counters, polled: What each connection has waiting to be read |
| `dbussee watch` | The same listener, printing a line for each message as it passes |
| `dbussee pending` | Listens a few seconds, then shows the calls still waiting for a reply, who each waits on, and who waits on whom |
| `dbussee sandbox list`, `show <name>` | What each Flatpak application, Snap profile and Firejail profile is granted on each bus, Flatpak's layers merged in its order and set against `flatpak info`, and each running Flatpak application's proxy, its options read back and its connections |
| `dbussee introspect <service>` | A running service's objects and interfaces, asked with the flag that forbids starting it |
| `dbussee audit collect` | Reads the bus's policy as dbus-daemon and as dbus-broker read it, the service files, the units behind them with their `systemd-analyze` scores, polkit's actions and rules, `AppArmor`'s D-Bus rules and `SELinux`, and from a live bus who owns each name; the per-name table and the findings. `--out` keeps it |
| `dbussee sandbox inside` | Run inside a sandbox: The bus, the environment and the names it's shown |
| `dbusdo call <destination> <path> <interface.member> [<signature> <values>...]` | Calls a method and prints its answer and how long it took at the caller. `--repeat <n>` gives the distribution. Arguments as `busctl call` takes them |
| `dbusdo emit`, `set`, `own` | Sends a signal; sets a property; holds a name for a time and gives it up |
| `dbusdo start <name>` | Starts a service by its name, timed to the bus's answer and to the name having an owner |
| `dbusdo replay <capture>` | Sends the calls of a recording made with `--bodies raw` again, and fails when any ends differently |
| `dbusdo load <per-second> <seconds>` | Broadcasts signals at a stated rate and size |
| `dbusdo relay <program> [<arguments>...]` | Runs one program behind a recording relay: Its connection passes through unchanged, file descriptors included, and each message is stamped as it went. The bus sees the relay's process, and the capture says so |
| `dbusdo --out <file> <chain>` | Writes every act of the run as a capture, with its stamps |
| `dbusdo policy probe <file>` | Gives a policy file to each real daemon on a private bus, sends probes, and holds every answer to the evaluator |
| `dbusdo sandbox probe` | Starts the host's xdg-dbus-proxy with a grant in front of a private bus of stand-ins for the real bus's names, sends hundreds of probes through it, holds each of its decisions to the toolkit's own evaluator of the filter, and tests it for the three flaws fixed in 2026: CVE-2026-34080, CVE-2026-93676 and CVE-2026-94422 |
| `dbusdo pause <seconds>` | Waits |
| `dbusdo retry <count> <command>` | Runs the next command up to that many times until it succeeds |
| `dbusdo soft <command>` | Lets the next command fail without ending the chain |
| `dbusdo session` | Reads chains from standard input |
| `dbusdo --record <file> <chain>` | Writes the commands of the run, each with the moment it started |
| `dbusdo play <recording> [speed]` | Plays a recording back with its timing |
| `dbusdo run <script>` | Runs a file of chains, one on each line |
| `dbusdo convert <input> <output>` | Writes a recording as a script, or a script as a recording |
| `dbustell activation <capture>` | Each start of a service: Request, start and name taken, or the reason it failed in the words of whoever logged it |
| `dbustell timing <capture>` | Pairs each call with its answer and gives distributions by destination and method: Count, minimum, median, 95th and 99th percentile, maximum, with the floor. With `--caller <acts>`, joins `dbusdo`'s calls to the recording's and gives the figure at the caller, at the bus, and both trips across the socket, with whether they agree |
| `dbustell pending <capture>` | The calls left waiting, who each waits on, and the chains and rings among them |
| `dbustell names`, `errors`, `signals <capture>` | Who held each name and when; errors with the bus's own apart; signal rates and storms |
| `dbustell compare <a> <b>` | What differs between two captures in what lasts, as text, JSON or JUnit |
| `dbustell scrub`, `bundle <capture>` | A capture without bodies, host or user names, alone or with every report of it, for a bug report |
| `dbustell import <file>` | Reads a pcapng or pcap file of D-Bus messages, as `busctl capture` and `dbus-monitor --pcap` write them, into a capture |
| `dbustell export <capture>` | Writes a capture's messages to a pcapng file |
| `dbustell health <capture>` | What a capture examined, what it showed, and its findings |
| `dbustell findings <capture>` | The findings alone, each with its identifier |
| `dbustell drift <old> <new>` | Every change between two descriptions, an XML file or a capture each, as breaking, for new clients only, or information; exits 1 on a break, with `--junit` for CI |
| `dbustell audit <collection>` | The per-name table and the `POL-` and `AUD-` findings; with `--baseline`, each new, unchanged or absent and what changed; `--sarif` writes SARIF 2.1.0 |
| `dbustell policy <collection>` | Whether a user may send a call or own a name, on each implementation, and the rule that decided |
| `dbustell sandbox <inventory>` | The `SBX-` findings, and with `--traffic`, which granted names each running application used |
| `dbuskeep run` | Keeps the last `--window` seconds of a bus with one monitor, and answers the other programs over a socket named by the bus's id: A user's service its user, the system's root and the group `lamco-dbus-monitor` |
| `dbuskeep status` | Whether a service keeps this bus, and what it holds |
| `dbuskeep kernel` | Loads the kernel part: Hooks on the sockets of every bus that stamp each message as the kernel passes it, read by `dbussee record --kernel`, with two capabilities and no root. `--refuse` also refuses connections to a bus from one control group |
| `dbuskeep kernel-status` | Whether the kernel part is loaded, what it watches and what it has kept |
| `dbussee-monitor listen` | The helper's own command, which `dbussee` runs: It becomes the monitor, guards and passes each message on |
| `<program> help` | Lists every command of the program with its syntax |
| `<program> help <command>` | One command in full: Syntax, arguments, examples, what it needs, its gates, its layer and its maturity |
| `<program> help <group>` | The commands of one group |

Every message `dbussee` sends goes to the bus itself and carries the flag that forbids starting a service.
A test on both bus implementations lists a service the bus could start, and checks it wasn't started. A
monitor sends nothing at all once it's one.

## Build and test

```
cargo build --release
scripts/gate
```

[Building](docs/how-to/build.md) has the static build, the build for 64-bit ARM, the kernel part, and how to
test against dbus-broker on a machine where it isn't installed. Every test starts a private bus of its own
and touches no one else's.

## What has been run, and where

Every row is a run on a machine of the kind named, almost all of them virtual machines, with its date. The
measurement pages it links to hold the scripts and the outputs. Nothing is listed here that wasn't run.

### On real desktops and real system buses

| What | Where | When |
|---|---|---|
| `dbussee check` on a session bus and the system bus | Debian 13 with Xfce, dbus-daemon 1.16.2 on both: 42 and 23 well-known names, 147 and 98 questions to the bus | 2026-11-28 |
| `dbussee check` with no session bus | The same machine, with the session bus's address taken away | 2026-11-28 |
| `dbussee check` on the accessibility bus | Debian 13 with Xfce: Found by asking `org.a11y.Bus` on the session bus, and from `AT_SPI_BUS_ADDRESS` | 2026-11-28 |
| `dbussee check` on GNOME | Fedora 45 Workstation, GNOME on Wayland, over ssh: dbus-broker 37 on both buses, 76 and 31 well-known names, 231 and 154 questions, nothing started | 2026-11-28 |
| `dbussee check` on KDE Plasma | KDE neon, Plasma on Wayland, over ssh: dbus-daemon 1.14.10 on both buses, 11 and 20 well-known names, BUS-003 on both. Taken about a minute after boot, with Plasma still starting | 2026-11-28 |
| `dbussee check` on KDE Plasma, three minutes after boot | KDE neon: 64 well-known names on the session bus, every part of Plasma on it, and Plasma's own processes on the bus an ssh login gets. The user's journal held an activation of `org.kde.KSplash` that plasmashell asked for and that failed about 60 seconds later | 2026-11-28 |
| `dbussee check` on Sway | Ubuntu 24.04, Sway on Wayland, over ssh: dbus-daemon 1.14.10 on both buses, 9 and 22 well-known names, BUS-003 on both | 2026-11-28 |
| A ten-minute recording of an idle desktop's session bus | Debian 13 with Xfce, nobody at it: 75 messages, the stream whole, the recorder at 11 MiB, and the bus's CPU time 0.015 ms a second while recording. [The measurement](docs/measurements/stage-2/README.md#5-a-desktop-session-for-ten-minutes) | 2026-11-28 |
| A ten-minute recording of a desktop in use | RHEL 10 with GNOME 49 over RDP, dbus-broker: 1,757 messages, the stream whole, the recorder at 11 MiB, and the bus's CPU time 0.13 ms a second while recording against 0.27 in the two busier minutes before. [The measurement](docs/measurements/stage-2/README.md#a-desktop-in-use-rhel-10-with-gnome-over-rdp) | 2026-11-29 |
| The system bus recorded by an ordinary user, through the installed helper | Debian 13 with dbus-daemon 1.16.2, after acknowledging the known flaw: 734 messages in 20 s. Fedora 45 with dbus-broker 37: 4,561. The helper's caller couldn't stop it | 2026-11-29 |
| The driver and the relay on a desktop's session bus | Debian 13, dbus-daemon 1.16.2: The relay added 18 to 19 µs at the minimum and 25 to 29 µs at the median to a call to the bus. Root's busctl and gdbus behind the relay got the user's bus as the user, and root's dbus-send was refused. [The measurement](docs/measurements/stage-6/README.md) | 2026-11-29 |
| Interface drift of systemd's services across releases | systemd 257 on Debian 13 to 262 on Fedora 45: `hostname1`, `timedate1`, `locale1` and `login1`, 14 changes, none breaking, the same 14 an independent reading found. [The measurement](docs/measurements/stage-10/README.md) | 2026-11-30 |
| `record --ring 60 --now` from a service's kept history | Fedora 45's system and session buses: 0.2 s. [The measurement](docs/measurements/stage-9/README.md) | 2026-11-30 |
| The policy audit of a whole machine | Debian 13 and Fedora 45: The per-name table of 56 and 76 names read from files, every unit scored, and one policy file changed on purpose giving one new finding of 79. [The measurement](docs/measurements/stage-8/README.md) | 2026-11-30 |
| A Flatpak application's grant and its running proxy | Fedora 45, Flatpak 1.18.4, xdg-dbus-proxy 0.1.9: The installed application's grant read as `flatpak info` reads it, 385 and 390 probes of its grant and its running proxy all agreeing, its running connection tied to it, and from inside, 4 names of the bus's 77. [The measurement](docs/measurements/stage-7/README.md) | 2026-11-29 |
| A Snap and a Firejail profile, live | Ubuntu 24.04 with Sway, snapd 2.76.3, Firejail 0.9.72, xdg-dbus-proxy 0.1.5: A test snap's 54 AppArmor D-Bus rules read and set beside calls from inside, one delivered and two refused as the rules said; a Firejail profile's grant read and its calls answered as read. [The measurement](docs/measurements/snap-firejail/README.md) | 2026-11-30 |
| A Flatpak proxy's options under each `ptrace_scope` | Fedora 44, GNOME Calculator: Read back at 0, 1, 2 and 3, the probe agreeing each time. [The measurement](docs/measurements/ptrace-scope/README.md) | 2026-12-02 |
| An SELinux refusal of a D-Bus message | Fedora 44, enforcing, no policy changed: A socket labelled as the print service refused by the system bus, and `dbustell errors` naming dbus-broker's line and SELinux's decision. [The measurement](docs/measurements/selinux-refusal/README.md) | 2026-12-02 |
| The tutorials and the sandbox how-tos, step by step | Fedora 45 with GNOME, dbus-broker 37, Flatpak 1.18.4 and GNOME Calculator from Flathub. [The run](docs/measurements/stage-13/) | 2026-12-02 |
| The tutorials on two more desktops | Sway on Ubuntu 24.04 (dbus-daemon 1.14.10) and Plasma 6.8.2 on Manjaro (dbus-broker 37): Every step as the tutorials say, the accessibility bus found on Plasma and reported missing on Sway. [The run](docs/measurements/desktops/README.md) | 2026-12-02 |
| The driving tutorial | Fedora 45 with GNOME Shell 51.1 as the notification daemon: Every step as written | 2026-11-29 |
| The release process's tarballs, x86_64 and aarch64 | Fedora 44 with GNOME (dbus-broker 37, SELinux enforcing), Ubuntu 26.04 with GNOME (dbus-daemon 1.16.2), and Debian 13 with GNOME on 64-bit ARM, emulated (dbus-daemon 1.16.2): Each program, `check` on both buses, a recording read back, the system bus through the installed helper, and the kernel part from the tarball's unit splitting 100 of 100 calls. The first run found the kernel part refused by Fedora 44's verifier when built by the release container's clang 14; fixed the same day. Then the signed release tarballs, on Fedora 44 and emulated Debian 13 on 64-bit ARM, every step passing. [The runs](docs/measurements/release-0.4.0/README.md) | 2026-12-04 |
| The 0.4.2 release candidate's tarballs, x86_64 and aarch64 | Fedora 44 with GNOME (dbus-broker 37), Debian 13 with GNOME on 64-bit ARM, emulated (dbus-daemon 1.16.2), and Ubuntu 26.04 with GNOME (dbus-daemon 1.16.2): Each program, `check` on both buses naming the package behind the bus, a recording read back, the system bus through the installed helper, and the kernel part splitting 100 of 100 calls, every step passing, on a first build and again on the one that ships. [The runs](docs/measurements/release-0.4.2/README.md) | 2026-12-10 |
| The 0.4.3 release candidate's tarballs, x86_64 and aarch64 | Fedora 44 with GNOME (dbus-broker 37), Debian 13 with GNOME on 64-bit ARM, emulated (dbus-daemon 1.16.2), Ubuntu 26.04 with GNOME (dbus-daemon 1.16.2) and Debian 13 on a development machine (dbus-daemon 1.16.6): Each program, `check` on both buses, a recording read back, the system bus through the installed helper, and the kernel part splitting 100 of 100 calls on the three machines that have it, every step passing. The first run found that an ordinary user's `check` of the system bus had lost its version; after the fix a second, shorter run on three of the machines named it again. [The runs](docs/measurements/release-0.4.3/README.md) | 2026-12-16 |
| The use cases | Each from its own run, named on its page, with the script and every output: [docs/use-cases/](docs/use-cases/) | 2026-11-30 to 2026-12-02 |

### The kernel part

| What | Where | When |
|---|---|---|
| Every call split at every socket, and the hooks' cost to every other socket | Debian 13, Fedora 45 and Ubuntu 24.04 on x86_64, and Debian 13 on 64-bit ARM: Every call's parts summing to the caller's figure. [The measurement](docs/measurements/stage-11/README.md) | 2026-12-01 |
| `dbuskeep-kernel.service` as a unit | Debian 13: As root with exactly `CAP_BPF` and `CAP_PERFMON`. 100 of 100 calls to logind on the system bus split at every socket, and on a desktop's session bus 100 of 100 to the user's service manager and 100 of 100 to its notification service. [The measurement](docs/measurements/kernel-unit/README.md) | 2026-12-02 |
| `dbuskeep-kernel.service` on Fedora and Ubuntu | Fedora 44 with SELinux enforcing, with no denial, and Ubuntu 24.04: The system bus and the user's session bus split, every call, on both. [The measurement](docs/measurements/kernel-unit/README.md) | 2026-12-02 |
| The kernel part and its unit on 64-bit ARM | Fedora 44 and Ubuntu 24.04, emulated, made from cloud images: Every split test that could run passed, and the unit split every call on both buses. [The measurement](docs/measurements/arm64/README.md) | 2026-12-02 |
| The kernel part's limit of 8 watched buses for a user other than root | Fedora 44, the release tarball's unit: As an ordinary user, eight of ten sockets granted and the ninth and tenth refused with why, and one already watched granted again. [The run](docs/measurements/watch-limit/README.md) | 2026-12-04 |
| `dbuskeep kernel --refuse` where the kernel doesn't enable the bpf security module | Ubuntu 24.04, kernel 6.8: It loaded and said it refused, and let the connection through, as the kernel attached the refusal and never called it. It's been fixed since: It now stops as it starts and says why. [The measurement](docs/measurements/refuse-without-bpf/README.md) | 2026-12-02 |

### On private buses, as the tests run them

| What | Where | When |
|---|---|---|
| Every step of `scripts/gate` | Debian 13, x86_64, with dbus-daemon 1.16.2 and an unpacked dbus-broker 37 | 2026-12-04 |
| The static programs | Debian 13 for 64-bit ARM, under emulation | 2026-11-28 |
| Reading the reference captures of lamco-dsi-tools 0.6.0, the release the capture format is mirrored from | 64 captures, 7,299 records, each read and written again | 2026-12-16 |
| `dsitell health` of lamco-dsi-tools reading a capture of this toolkit | It read 109 records and said none of its own subjects was examined | 2026-11-28 |
| The recorder's guard, streams, the ring, `watch`, `pending`, and the standard files both ways | dbus-daemon 1.16.2 and dbus-broker 37: The slowed writer detached with the sender done in about 1.2 s and an unrelated service unharmed, a wait chain of three found, 16 messages rebuilt with every value the same, and busctl's and dbus-monitor's files read whole | 2026-11-28 |
| What the recorder costs, and what a stopped one does | Both implementations. [The measurement](docs/measurements/stage-2/README.md) | 2026-11-28 |
| A recorder held stopped behind the helper | dbus-daemon 1.16.2 and dbus-broker 37: A recording through the helper kept every call, and a recorder held stopped by SIGSTOP left the sender done in about 1.1 s and an unrelated service answering | 2026-11-29 |
| Service starts and the activation lens | dbus-daemon 1.16.2 and dbus-broker 37: A service starting in a second timed within 2 ms of the test's own figure on both, a service that exits 3 reported with dbus-daemon's reason and the service manager's, a stopped reader found as NAME-005, a refusal joined to dbus-daemon's log line, and each of `ACT-001` to `ACT-006` from a recording that holds it and none from a clean start. [The measurement](docs/measurements/stage-12/README.md) | 2026-11-29 and 2026-11-30 |
| The analyzer | dbus-daemon 1.16.2 and dbus-broker 37: A deadlock of three services reported as a ring and a chain, a method slow in 4 calls of 100 at the 99th percentile, two readings differing by the two names changed and nothing else, and a scrubbed recording with no secret, mail address, host or home path | 2026-11-29 |
| The driver against a recording | dbus-daemon 1.16.2 and dbus-broker 37: 200 calls beside a recording agreed with it at every percentile to the 99th in twenty runs, six calls by busctl and gdbus answered the same through the relay, a recording's calls replayed as they ended, and 400 signals a second all recorded | 2026-11-29 |
| The policy evaluator against the real daemons | Debian 13 and Fedora 45: The eleven cases agree with dbus-daemon 1.16.2, dbus-broker 37 and Fedora's dbus-broker 37-9 | 2026-11-30 |
| The sandbox probe against xdg-dbus-proxy | An application laid out as Flatpak lays it out, its proxy in bwrap: 74 and 765 probes agreeing. Debian's patched proxy fixed for all three flaws, upstream 0.1.6 flawed for all three and 0.1.8 for one | 2026-11-29 |
| `dbuskeep` applying match rules as each bus applies them | 23 rules applied by `dbuskeep` message for message as each bus applies them, and four differences between the buses found and confirmed in their source. [The measurement](docs/measurements/stage-14/README.md) | 2026-12-01 |

## What hasn't been run

As of 2026-12-04:

- Any BSD: No BSD machine with D-Bus is at hand.
- Any 64-bit ARM hardware. Every ARM run above was emulated.

## Not recorded either way

As of 2026-12-04, no record says whether these were run, so take them as not run:

- dbus-daemon releases other than 1.14.10 and 1.16.2, and dbus-broker releases other than 37.
- A system bus on a distribution not named above.

## Layout

```
src/            the library and the programs' entry points
  record.rs timing.rs capture.rs capture_stream.rs fault.rs help_core.rs
                mirrored from lamco-dsi-tools; never edited here
  layer.rs      the layers, and which program may hold commands of which
  listen/       a recording: The snapshot, the monitor, the writer and its forms, the ring
  transport/    the bus connection, the monitor and its guard, /proc, the header reader, pcap
  mechanism/    what becomes a record: Identity, names, messages, the instrument
  policy/       the bus policy grammar, its evaluator for each implementation, the oracle probe
  audit/        collection: Service files, units, polkit, the per-name table
  sandbox/      the grants of Flatpak, Snap and Firejail, running instances, the proxy's filter, the probe
  drive/        dbusdo's acts: Arguments by signature, calls and the rest, replay and load, the relay
  lens/         readings of a capture: Activation, queues, the traffic, calls and timing, pending calls, names, errors,
                signals, comparison, the bus, health, findings
  scrub.rs      scrubbing for a bug report
  junit.rs      JUnit reports
  interchange.rs  import and export of the standard capture files
  help.rs       this toolkit's help registry
  chain.rs      the dbusdo chain
  program.rs    how each program takes its command line
  man.rs        man pages, written from the registry
doc/            man pages, generated
docs/
  explanation/  why it works the way it does
  how-to/       one task each
  reference/    formats, flags, exit codes, the layers, the chain, mirrored sources
  measurements/ the measurements behind every figure, with the scripts that made them
  use-cases/    symptoms followed to their causes, each run for real
  tutorial/     lessons
scripts/        the gate, the mirror, the documentation checks, install-helper
tests/          each test starts its own private bus
```

## License

MIT OR Apache-2.0. The eBPF program in `kernel/` is GPL-2.0 OR MIT, as the kernel requires of a program that
uses its GPL-only helpers.
