# Contributing to lamco-dbus-tools

## Reporting a problem

Open an issue on <https://github.com/lamco-admin/lamco-dbus-tools/issues>. A report about a bus is most
useful with a capture of it, scrubbed:

```bash
dbussee check --out capture.json                  # reads and records; changes nothing
dbustell bundle capture.json --out report         # the scrubbed capture and every report of it
```

Attach the `report` directory, packed with `tar czf report.tar.gz report`, not `capture.json`. A capture
holds your host name, your login name and what crossed the bus. The bundle removes every message body and
replaces the names listed in [SECURITY.md](SECURITY.md). The scrub is a best effort, so read
`report/capture.json` before you attach it.

Say also which bus implementation and which version of it, which version of the toolkit
(`dbussee --version`), whether it's a release tarball or your own build and with which features, and the
command that went wrong with what it printed. If the problem is with a command other than `check`, the
capture that command wrote with `--out`, bundled the same way, is what shows it.

A vulnerability isn't reported in an issue. See [SECURITY.md](SECURITY.md).

An issue stays open until a release holds the fix, not until the fix is written.

## How this repository works

Development happens in a private tree. This public repository is a mirror of it: It gets one commit for
each release, and its files are written by the release process and never edited here.

So a pull request isn't merged with the button. It's read as a patch. One that's taken is applied in the
development tree, sometimes reworked or extended to the other places the same problem shows, and it reaches
this repository with the next release. Its author is credited by name in that release's commit and in its
release notes. The pull request is closed when that release is out, with a note that names it.

A small, focused patch with the reason for it is the easiest to take. For anything larger, open an issue
first and say what you have in mind.

## Building

Rust 1.89 or later. The repository is one Cargo package.

```bash
cargo build --release                       # every program, without the kernel part
cargo build --release --features kernel     # with dbuskeep kernel
```

The `kernel` feature compiles the in-kernel programs with clang for the BPF target, so it needs clang and
libbpf's headers (`clang` and `libbpf-dev` on Debian and Ubuntu). The default build needs nothing but
Rust. `docs/how-to/build.md` has the static builds and the rest.

## The checks a change has to pass

`scripts/gate` runs every check and says which it couldn't run. Run it before sending a patch:

```bash
scripts/gate
```

It checks the format, runs clippy with and without the kernel feature, runs the tests twice (the second
time with `dbuskeep` beside every bus the tests start), builds the static programs, and holds every command
line the documentation quotes to the programs it built. It also checks that the six mirrored files match
their table, that every command, flag, finding and mechanism has its pages, and that no stored output names
the machine it was made on.

The CI workflow (`.github/workflows/ci.yml`) runs the same checks on GitHub's runners, with four
differences. It doesn't run `scripts/doc-scrub --check`, which compares the documentation with the identity
of the machine it runs on and so means nothing on a runner; run it on your own machine. It builds the
aarch64 programs but can't run them. Where a runner has no systemd, the tests that need dbus-broker to start
a service say `NOT RUN`, as the next paragraphs describe. And it adds three checks the gate doesn't: A build
with the oldest Rust the package declares, `cargo deny check` against `deny.toml` (licenses, sources and
advisories, with an advisory shown as a warning there so a new one can't fail a change that touched
nothing), and a minute of each fuzz target
(`cargo +nightly fuzz run <target> -- -max_total_time=60`, from an empty corpus). A fuzz crash is a real
finding and leaves its input under `fuzz/artifacts/`.

Clippy's pedantic group is denied, and a newer clippy raises lints an older one doesn't. CI lints with the
Rust version named at the top of its workflow file, so that's the version to match.

The tests start private buses of their own, and no test touches a bus of the machine it runs on. They need
dbus-daemon and dbus-broker. A test of an implementation that isn't installed fails, unless
`LAMCO_DBUS_TOOLS_ALLOW_MISSING` names it, and then it prints `NOT RUN` with the reason. The gate repeats
those lines, so read them: A green run with one didn't run that test. Installing dbus-broker on some
distributions makes it the machine's own bus at the next boot. `docs/how-to/build.md` says how to run its
tests from an unpacked copy instead, with `LAMCO_DBUS_BROKER_DIR`. Where you have no login session, as on
a CI runner, dbus-broker needs the user's service manager started first; the same page says how.

The kernel part's own tests need `CAP_BPF` and print `NOT RUN` without it. A test you add should need no
privilege and no desktop, and should use the harness in `tests/harness` for any bus it needs.

## What the code holds itself to

- `unsafe` is forbidden.
- No `#[allow(...)]`. Use `#[expect(..., reason = "...")]`, and check it with and without the kernel
  feature, because an expectation that isn't met is an error.
- A command that changes the bus goes in `dbusdo` and never in `dbussee`. Nothing `dbustell` is built from
  may reach a bus.
- Each protocol is recorded faithfully, in its own terms. Health and every other verdict is an
  interpretation that reads records and never replaces them. Every record carries its time, with the clock
  named.
- A command that didn't do its job exits non-zero. Nothing is reported as "none found" unless it was looked
  for.
- A command is added in three places in one patch: Its parser (`src/program.rs` or `src/chain.rs`), its
  entry in `src/help.rs`, and its reference page under `docs/reference/commands/`. A test fails when the
  parser and the help disagree.
- The README and the built-in help describe what the code does. A change to a command changes both in the
  same patch. The help output and the man pages under `doc/` are held by snapshots. After a deliberate
  change, write them again with `LAMCO_DBUS_TOOLS_UPDATE_SNAPSHOTS=1 cargo test --lib`, also after the
  version changes, since each page carries it.
- Six files hold the capture format, which belongs to lamco-dsi-tools: `src/record.rs`, `src/timing.rs`,
  `src/capture.rs`, `src/capture_stream.rs`, `src/fault.rs` and `src/help_core.rs`. They're copied from
  that toolkit's public repository at a release tag by `scripts/mirror-capture-format` and aren't edited
  here. `docs/reference/mirrored-sources.md` names the tag. A change to them is made there first.
- A finding's identifier never changes meaning once released.
- Nothing that names a real machine, a real login or a real person goes into code, help text, output or a
  fixture.
- Comments say why, not what.

Commit messages follow the conventional form (`feat:`, `fix:`, `refactor:`, `docs:`, `test:`, `chore:`),
with the reason in the body.

## Running the tools while you work

`dbussee` and `dbustell` read and record and are safe to run anywhere. A `dbusdo` command acts on the bus
it's pointed at: It calls methods, sends signals, sets properties, holds names, starts services, plays
back a recording or puts load on the bus, and on a user's real session bus that reaches the desktop's own
services. Point it at a private bus, as the tests
do, or run it on a machine nobody else is using.

## License

The toolkit is licensed under either of the Apache License, Version 2.0 or the MIT license, at your option.
The in-kernel programs under `kernel/` are licensed under either of the GNU General Public License,
version 2, or the MIT license, since the kernel requires a GPL-compatible license of a program that uses
its GPL-only helpers. Unless you state otherwise, a contribution you submit for inclusion is licensed the
same way as the part it changes, with no additional terms.
