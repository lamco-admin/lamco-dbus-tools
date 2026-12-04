# Documentation

lamco-dbus-tools 0.4.1 reads a bus, records its traffic with the host's
journal beside it, records the system bus through its helper, analyzes the recordings, and drives a bus:
Calls timed at the caller, replays, load, and one program run behind a recording relay. It reads and
tests what each sandbox is granted, and audits a machine's bus policy and what's behind each name. What's here is
the explanation of why it works as it does, the tutorials, the how-to and reference pages for what's built,
the use cases, and the measurements behind every figure. The man pages are generated from the built-in help
into `doc/`.

| Read this | To learn |
|---|---|
| `explanation/what-it-is.md` | What the toolkit is for, and what it isn't |
| `explanation/layers.md` | The eight layers of intrusion, and which program may enter which |
| `explanation/doing-no-harm.md` | How a monitor can hurt a bus, with the measurements, and the guards |
| `explanation/time-on-a-bus.md` | What can and can't be timed on D-Bus |
| `explanation/two-bus-implementations.md` | Where dbus-daemon and dbus-broker differ, measured |
| `explanation/what-it-cannot-see.md` | The limits, stated plainly |
| `explanation/sandboxes.md` | How sandboxes grant D-Bus openings, and how the toolkit reads and tests them |
| `explanation/policy-and-exposure.md` | What the audit reads, evaluates and reports, and what it can't know |
| `explanation/existing-tools.md` | The tools that exist, what each does well and where each stops |
| `how-to/record-traffic.md` | Record a bus's traffic, watch it, find what's stuck, and trade files with Wireshark, busctl and dbus-monitor |
| `how-to/record-the-system-bus.md` | Install the helper, record the system bus as yourself, and the known flaw on Debian 13 |
| `reference/helper.md` | What the helper does, what it writes, and what it does with its privilege |
| `tutorial/driving-a-service.md` | Call a service, time it from both ends, replay it, and run a program behind the relay |
| `how-to/time-a-call.md` | Time one call, repeat it for a distribution, and join the caller's figures to a recording's |
| `how-to/replay-a-capture.md` | Send a recording's calls again, and load a bus at a stated rate |
| `how-to/run-a-program-behind-the-relay.md` | Run one program under observation, and what the bus sees instead of it |
| `how-to/list-what-applications-may-reach.md` | What each sandboxed application may reach, its running connections, and what it used |
| `how-to/test-a-grant.md` | Test a grant against the host's own proxy, and the proxy for its known flaws |
| `how-to/look-from-inside-a-sandbox.md` | Run the static program inside a sandbox, and what it sees |
| `tutorial/auditing-a-machine.md` | Audit your machine's system bus, ask one question, and see a change against a baseline |
| `how-to/audit-a-machine.md` | Collect, the per-name table, the findings, SARIF |
| `how-to/ask-may-this-send-that.md` | May this user send that, and a policy file probed on both real daemons |
| `how-to/keep-a-baseline.md` | Next month's audit against this month's |
| `how-to/check-an-interface-in-ci.md` | A running service's interfaces, two versions compared, and the check in a service's own CI |
| `reference/drift-rules.md` | What counts as breaking, for new clients only, or information, and where the rules come from |
| `reference/match-rules.md` | How a rule is read and applied, as the bus applies a monitor's, and the four places dbus-daemon and dbus-broker differ |
| `reference/kernel-part.md` | `dbuskeep kernel`: What the hooks see and cost, who gets which bus's events, the refusal, the two capabilities, and the split of a call |
| `how-to/run-the-service.md` | `dbuskeep` for yourself and for the system, who may use it, and the last minutes at once |
| `how-to/enable-the-kernel-part.md` | Check the machine, build with the feature, run `dbuskeep kernel`, split calls with it, and refuse a connection |
| `reference/service.md` | The service's socket, who may ask it, what it answers, and the units |
| `reference/policy-evaluation.md` | The policy as each implementation reads and decides it, the oracle, SARIF |
| `reference/sandbox-filter.md` | The proxy's filter, rule by rule, as the toolkit evaluates it |
| `how-to/time-a-service-start.md` | Time a service's start, see why one failed, find a program not reading, and a refusal's log line |
| `how-to/read-a-recording.md` | Timing, what's stuck, names, errors, signals, comparing two captures, and a bundle for a bug report |
| `how-to/` | The other tasks: Build it, which bus, who owns a name, over ssh, a recorded chain |
| `reference/` | Captures, findings, layers, exit codes and flags, chains, mirrored sources |
| `measurements/watch-limit/README.md` | The kernel part's limit on watched buses, against the loaded part |
| `measurements/release-0.4.0/README.md` | The release process's own tarballs on Fedora 44, Ubuntu 26.04 and Debian 13 for 64-bit ARM, and the verifier's refusal the first run found |
| `measurements/stage-2/README.md` | What the recorder costs, measured on both bus implementations |
| `use-cases/README.md` | Four problems worked from symptom to cause on real machines: A stall, a refusal on the system bus, a Flatpak application's missing grant, a policy file on dbus-broker |
| `measurements/relay-prompts/README.md` | A polkit prompt and the file chooser through the relay, answered at a desktop's screen |
| `measurements/snap-firejail/README.md` | A Snap and Firejail live on Ubuntu 24.04, and the probe on xdg-dbus-proxy 0.1.5, upstream's and Ubuntu's |
| `measurements/stage-10/README.md` | systemd 257 against 262, held to a reading by hand |
| `measurements/stage-14/README.md` | Every match rule key agreeing with both buses through the service, the differences found, and what filtering costs |
| `measurements/stage-11/README.md` | The kernel part on four machines: Every call split at each socket, the hooks' cost to other sockets, and the refusal |
| `measurements/stage-9/README.md` | The service: The ring at once, the tests with and without it, the guard through it, both units on Fedora 45 |
| `measurements/stage-12/README.md` | The activation findings on both buses, and what building them found |
| `measurements/stage-8/README.md` | The audit: The oracle cases on three daemon builds, both machines' tables, the baseline |
| `measurements/stage-7/README.md` | Sandboxes: The done criterion on Fedora, the evaluator against the proxy, the flaws |
| `measurements/stage-6/README.md` | Both ends of a call, the relay's cost, and what the bus sees through it |
| `measurements/research-2026-11-27/` | The bench program and the policy cases measured before the build began |
