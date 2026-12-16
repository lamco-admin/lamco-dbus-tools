# Changelog

All notable changes to lamco-dbus-tools are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version names the toolkit as a whole: The
programs `dbussee`, `dbusdo`, `dbustell`, `dbuskeep` and `dbussee-monitor` are released together.

## [0.4.3] - 2026-12-16

### Fixed

- **A recording of a bus was created readable by every user of the machine.** The capture `--out` writes,
  the stream of `--stream`, the pcapng of `--pcap` and `dbustell export`, `dbusdo --out`, `dbustell import
  --out` and the captures of `dbussee audit` and `dbussee sandbox` were created with the process's umask,
  which is 022 on most accounts, so they got mode 0644. With `--bodies decoded` or `raw` a recording of the
  system bus, which the helper's group exists to keep to that group, held message contents that any local
  user could read. These files are now created with mode 0600. The mode is given when the file is created,
  so the umask can only take bits from it, and a file that exists already keeps its mode. `dbustell scrub
  --out` and `bundle` keep the ordinary mode on purpose, since what they write is made to be attached to a
  report. A recording an earlier release wrote keeps the mode it was created with. The capture format's code
  is mirrored again from lamco-dsi-tools for this.

- **`dbustell import` panicked on a pcapng file with a short Simple Packet Block.** A block of that kind
  under 16 bytes long made the reader slice backwards, so the program exited 101 with a Rust panic and no
  JSON error. It now says the block is too short and exits 1 like any other file it can't read.
- **`dbustell scrub` and `bundle` left the reply values and error text of `dbusdo` captures.** Only the
  bodies of `bus-messages` records were removed, so the reply of a call and the bus's error text, which
  usually repeats an argument, stayed in a file meant to be attached to a report. They are now removed from
  every `driver-acts` record, and the bodies of `relay-messages` records go as well.
- **The services read a request line without a limit.** Any local user could connect to `dbuskeep kernel`,
  whose socket is open to all and which answers `status` to anyone, and send bytes with no end of line
  until the service's memory ran out, or open connections without end, one thread each. A request is now
  read only up to 64 KiB and 10 seconds, a service takes at most 64 connections at once and 16 from one
  user other than root, and the system units set `MemoryMax` and `TasksMax`. `dbuskeep run` has the same
  limits. The kernel part itself needs `CAP_BPF` and is covered by the shared reading code's tests, not by
  a run.
- **The helper's known-flaw guard let a replaced dbus-daemon through.** After a package upgrade the system
  bus normally keeps running the old program, whose `/proc` link ends in `(deleted)`. The helper couldn't run
  that name, took the missing version as no flaw, and attached a privileged monitor to a daemon that might
  be older than 1.16.4. It now refuses when the version of a dbus-daemon can't be read, and says to restart
  the bus; `--accept-known-flaw` still goes on. `dbussee record` and `dbuskeep run` on the system bus refuse
  a dbus-daemon whose version they couldn't read the same way. The helper's own run as root is covered by
  its tests of the decision and of a fake `/proc`, not by a setuid run.
- **An untrusted bus could make `dbussee` and `dbuskeep` run a program of its choosing.** The bus's own
  answer to `GetConnectionCredentials` names the process behind it, and the tool ran that process's program
  with `--version` as the user who started it, which could be root. The program is now run only when `/proc`
  says the process belongs to that user or to root and the program is `dbus-daemon`, `dbus-broker` or
  `dbus-broker-launch`; otherwise the version is recorded as not read, with the reason. The machine's own
  system bus is read as before even though its daemon runs as an account of its own (`messagebus` or `dbus`):
  The address must be the default one, and the directory that holds its socket must belong to root and be
  closed to everyone else, which no other user can arrange. Reading another user's bus as root no longer
  reports its version, and a bus program of another name isn't run.
- **`dbusdo replay` exited 0 when it replayed nothing, and said nothing under `--quiet`.** A recording made
  with the default `--bodies length` keeps no call's arguments, so every call was left out and the command
  reported "0 calls sent again" and succeeded; a replay used as a regression check passed without sending
  anything. It now exits 1 when no call was sent, whether the recording was left out for its bodies, went to
  unique names, or `--service` matched none, and it says what it left out on standard error under `--quiet`.
- **A huge number panicked instead of giving a usage error.** `dbusdo pause 1e300`, `call --timeout 1e300`,
  `own n 1e300`, `load 1e-320 1`, `play rec.dbusdo 1e-30` and a script or recording line starting with a huge
  `@` offset exited 101 with a Rust panic, which isn't a documented exit code, and wrote no JSON error under
  `--json`. A length is now 0 or more and at most a year, a speed is from 0.000001 to 1000000, and a `load`
  rate is at least one a year; anything else is a usage error. `dbussee stats --every` and `record --stats`
  hold to the same year.
- **A signature with a character that isn't ASCII panicked `dbusdo`.** A type was cut at a byte offset that
  could fall inside a multi-byte character, so `dbusdo call ... 'a{é}'` exited 101. It's now refused as not a
  signature. A fuzz target for the reader of scripts, recordings and chains, `chain`, found it within a
  minute.
- **`dbuskeep run --socket PATH` changed the mode of the path's parent directory and deleted what was at
  PATH.** The service applied the mode of its own directory to the parent of any path given, so as root
  `--socket /tmp/x.sock` set `/tmp` to 0755 and dropped its sticky bit, and as a user a shared directory
  became 0700, and a file at the path was removed whether or not it was a socket. The mode is now set only on
  a directory the service made or its own, a directory another user owns is refused, and an existing path is
  replaced only when it's a socket of the same user that nobody answers on. `dbuskeep kernel --socket` has
  the same rules.
- **The README said `dbussee` "calls only the bus itself".** It also reads the system's files and runs a few
  read-only programs: The bus's own with `--version`, the package manager, `systemctl`, `systemd-analyze`,
  `journalctl` and `flatpak`. The README now says so, as the command reference already did.
- **Version and status statements didn't match the tree.** `fuzz/Cargo.lock` held 0.4.2, so `cargo check
  --locked` of the fuzz crate failed. CI read the reference captures of lamco-dsi-tools v0.4.0 while the
  format code is mirrored from v0.5.0, so five newer captures were never read; it now reads the tag from
  `docs/reference/mirrored-sources.md`. The README and the documentation index said 0.4.2, the README's
  record of reading the reference captures named 0.4.0, and the project notes said no command that acts on a
  bus existed and that the crate wasn't published.
- **No dependency policy, and `chrono` was flagged unmaintained.** `deny.toml` now holds the licenses the
  toolkit's dependencies use, the registry they come from and the advisory check, and `cargo deny check`
  passes with no exception. The only advisory was RUSTSEC-2026-0543, chrono's. The toolkit used chrono for
  nothing but writing a capture's `timestamp` and reading it back, so it's replaced by a small module that
  does both, compared with chrono's output on thousands of instants and edge cases, and the dependency is
  gone along with the crates only it needed.

## [0.4.2] - 2026-12-10

The toolkit finds the trick of CVE-2026-143951 and CVE-2026-143952, a message posing as the answer to a call,
in any recording, and `dbusdo call` no longer falls for it. A dbus-daemon's version is now judged by the
package behind it, so a distribution's package carrying a fix isn't called flawed.

### Added

- **The package behind the bus.** `bus-identity` asks dpkg, rpm or pacman which package owns the bus's
  program and records it as `driver_package`, and `dbussee check` and `dbustell health` say it under the
  bus's version. A distribution carries a fix under the upstream version it patched, so the version alone
  can't say whether a flaw fixed upstream is there.
- **The finding `BUS-005`: This dbus-daemon is an upstream build without the reply fixes of 1.16.6**, a
  problem, for dbus-daemon before 1.16.6 that no package owns (CVE-2026-143951 and CVE-2026-143952).
- **The finding `BUS-006`: This dbus-daemon's upstream version predates fixes its package may carry**, a
  notice, for a distribution's package of dbus-daemon before 1.16.4 or 1.16.6, or one whose package
  wasn't read. It names the package and its release. Debian 12's and Ubuntu 24.04's 1.14.10 packages
  carry both fixes, and the [distribution packages](docs/measurements/distribution-packages/README.md)
  measurement shows what's said of them.

- **The finding `CALL-006`: A message was sent to a caller as though it answered its call.** A signal or
  a method call carrying a pending call's serial as its reply serial, as in CVE-2026-143951 and
  CVE-2026-143952, or a return from a connection other than the one called. A recording holds such a
  message whether the bus delivers it or not, so the detail says what this bus does with it, as the
  tests measured: dbus-daemon 1.16.6 drops it, dbus-broker 37 delivers it, and dbus-daemon before
  1.16.6 takes it as the reply and refuses the true answer. The calls lens no longer pairs such a
  message with the call, so the true answer still pairs and is timed; `dbustell calls` says how many
  there were, and its JSON has `posed_as_answers`.
- **The use case [a forged answer to a call](docs/use-cases/a-forged-answer-to-a-call/README.md)**: A service
  sends its caller a signal, a method call and another connection's return, each posing as the answer,
  on dbus-daemon 1.16.6 and 1.16.4 and dbus-broker 37. libdbus 1.16.4 prints the forged signal as the
  method's reply on dbus-daemon 1.16.4 and on dbus-broker 37, and `CALL-006` is in every recording.

### Fixed

- **`dbusdo call` took a signal or a method call carrying the call's serial as its answer**, as libdbus
  did before 1.16.6 (CVE-2026-143951). It now takes only a method return or an error, from the bus or
  the unique name called when either is the destination, and counts in `not_answers` what else carried
  the serial. On dbus-broker 37, which delivers a signal carrying a reply serial, a service could make
  `dbusdo` report the signal's values as the reply.

### Changed

- **`BUS-003` is raised only for an upstream build.** It was raised for every dbus-daemon before 1.16.4,
  so Debian 12 and Ubuntu 24.04, whose packages carry the fix, were told they had the flaw. Their packages
  now give `BUS-006`.

- **The capture format is mirrored from lamco-dsi-tools 0.5.0**, from 0.4.0. The schema is still `v1`.
  A file a reader is given that isn't there, is empty, or ends before its document does is now said
  to be that, under the kind of error it had before, and the timing code has the rule that a time on
  `CLOCK_MONOTONIC` is never later than when its record arrived.
- **Dependencies:** zbus 6.6.0 from 6.5.0, serde_json 1.0.157 and 19 other compatible updates, none of
  which changes what the toolkit does. Continuous integration and the release build use Rust 1.100.1.
- The tests call a recorder's bus once it listens, which it says through a file the tests name
  (`LAMCO_DBUS_TOOLS_TEST_READY_FILE`), rather than after a guessed wait that a full test run sometimes
  outlasted.
- The tests can run in a container without systemd or a journal, as a continuous integration runner of
  one's own may be. The tests that have dbus-broker start a service, and those that read what was logged
  in the journal, say NOT RUN with the reason when `LAMCO_DBUS_TOOLS_ALLOW_MISSING` names
  `dbus-broker-activation` or `journal`, and fail otherwise.
- `LAMCO_DBUS_TOOLS_TEST_DIR` names a shorter directory for the test buses' sockets, for a checkout deep
  enough that dbus-daemon refuses the path. A bus that makes no socket now says what it printed.

## [0.4.1] - 2026-12-04

The crate is published on crates.io from this release, and one fix to `dbuskeep` goes with it.

### Added

- **The crate on crates.io.** `cargo install lamco-dbus-tools` installs the five programs, and `--features
  kernel` adds the kernel part. `cargo binstall lamco-dbus-tools` takes a release's tarball instead of a
  build.

### Fixed

- **`dbuskeep run` said it was ready before it was.** It printed where it answers, and answered readers,
  before the bus had made it a monitor, and dated its history from then. Messages sent in that moment
  weren't kept, though its history claimed them, so a recording that started from the history right after
  the service began could miss them. It now announces itself and answers only once it's a monitor, and
  its history starts then. A reader that connects sooner waits.

### Changed

- The manifest names the product page, <https://lamco.ai/products/lamco-dbus-tools/>, as its homepage.
- The kernel part's limit of 8 watched buses for a user other than root has been run against the loaded
  part, and its reference page says so.
- The activation tests give a recorder two seconds to attach before they act, in place of 700 ms, which
  wasn't enough under a machine's full load.

## [0.4.0] - 2026-12-04

This is the first release. Its version follows lamco-dsi-tools 0.4.0, whose capture format it shares. The README
lists every command with what it does, and its table under "What has been run, and where" says what was
run, on which system and when.

### Added

- **`dbussee`**, which watches. It asks the bus (session, system, accessibility, or any by address) what it
  is and which program serves it, lists every name and connection with its credentials, and records a
  service, a set of match rules or everything, in memory, as a stream, or as a ring of the last seconds that
  an error, a call left waiting or a signal fires. `watch` prints each message as it passes, `pending`
  shows who waits on whom, and `journal` and `stats` read the bus's own log lines and counters. It reads
  what each Flatpak application, Snap profile and Firejail profile is granted on each bus, introspects a
  service without starting it, and collects a machine's bus policy, service files, units and polkit rules
  for an audit. It calls only the bus itself, with the flag that forbids starting a service.
- **`dbusdo`**, which drives. It calls methods, sends signals, sets properties, holds names, starts
  services, plays back a recording, replays a recording's calls, puts a stated load on a bus, and runs a
  program behind a recording relay. Commands chain, with `pause`, `retry` and `soft`, from the command
  line, standard input or a script. Every act is written to the capture with its timing. `policy probe`
  gives a policy file to dbus-daemon and dbus-broker on private buses, and `sandbox probe` tests the
  host's xdg-dbus-proxy against a grant and for the three flaws fixed in 2026.
- **`dbustell`**, which analyzes and connects to nothing. `timing` gives the distribution of each method's
  answers at the bus, and with `--caller` at the caller too. `pending`, `names`, `errors`, `signals` and
  `activation` read a capture's waits, owners, errors, signal rates and service starts, and `health` and
  `findings` give 57 findings with stable identifiers. `compare` and `drift` say what changed between two
  captures or two interface descriptions, with JUnit output for CI. `audit`, `policy` and `sandbox` read a
  collection, with SARIF output. `import` and `export` read and write the pcap files of `busctl capture`
  and `dbus-monitor --pcap`. `scrub` and `bundle` make a capture fit for a bug report.
- **`dbuskeep`**, an optional service that keeps the last minutes of a bus with one monitor, so a fault can
  be taken after it happened. With the `kernel` feature, `dbuskeep kernel` loads eBPF hooks that stamp each
  message as the kernel passes it between sockets, which splits a call's time into its trips and the
  service's work. It needs `CAP_BPF` and `CAP_PERFMON`, not root, and can also refuse connections to a bus
  from one control group.
- **`dbussee-monitor`**, a setuid helper that lets the members of the group `lamco-dbus-monitor` record the
  system bus without root. It reads and guards in a process of its own, so a recorder stopped at its
  terminal doesn't stall the bus. `scripts/install-helper` installs it.
- **The guard**: A recorder that falls behind lets go of the bus before the bus has to act, and its capture
  says where it stopped.
- **Policy evaluation** for each implementation: Whether a user may send a call or own a name, on
  dbus-daemon and on dbus-broker, and the rule that decided. Eleven cases are held to both real daemons.
- **The capture format**, shared with lamco-dsi-tools 0.4.0. Each toolkit reads the other's captures.
- **Release tarballs** for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`: Static programs
  with the kernel part, signed.
- Man pages for each program, systemd units for `dbuskeep` and its kernel part, and documentation in four
  parts: Tutorials, how-to guides, reference and explanation, with seventeen use cases run for real and the
  measurements behind every figure.

[0.4.3]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.3
[0.4.2]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.2
[0.4.1]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.1
[0.4.0]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.0
