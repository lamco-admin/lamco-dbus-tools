# Changelog

All notable changes to lamco-dbus-tools are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). A version names the toolkit as a whole: The
programs `dbussee`, `dbusdo`, `dbustell`, `dbuskeep` and `dbussee-monitor` are released together.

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

[Unreleased]: https://github.com/lamco-admin/lamco-dbus-tools/compare/v0.4.2...HEAD
[0.4.2]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.2
[0.4.1]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.1
[0.4.0]: https://github.com/lamco-admin/lamco-dbus-tools/releases/tag/v0.4.0
