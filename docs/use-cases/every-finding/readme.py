#!/usr/bin/python3
"""Writes README.md from run.txt: Each section's output quoted as the run
printed it, with what made it happen. Run after run.sh."""
import re

run = open("run.txt").read()
sections, order = {}, []
for block in re.split(r"(?m)^== ", run)[1:]:
    title, _, body = block.partition("\n")
    key = title.split(":")[0]
    sections[key] = (title, body.rstrip("\n"))
    order.append(key)
shown = sorted(set(re.findall(r"(?m)(?:^|  )([A-Z]{3,5}-[0-9]{3})", run)))
catalog = len(set(re.findall(r'"([A-Z]{2,6}-[0-9]{3})"', open("../../../src/lens/findings.rs").read())))
why = {
    "BUS-001": "A recording or a snapshot of a bus that isn't there still writes a capture, and says why there was nothing to read. Made by giving an address where no bus listens.",
    "BUS-002": "The toolkit tells dbus-daemon from dbus-broker by the program behind the bus. Made by running dbus-daemon itself under another file name, `a-bus`.",
    "NAME-001": "A bus whose policy refuses `GetConnectionCredentials` won't say who is behind each connection, the bus's own included, so `BUS-002` comes with it here for that reason. A connection is on the bus, the queue of `NAME-002`, so there is someone to ask about.",
    "NAME-002": "Two connections of one program asked for one name without giving up their place: The second waits behind the first.",
    "NAME-003, NAME-004, CALL-003, CALL-005, SIG-001": "One recording of a busy few seconds: A call answered after 1.2 s (`CALL-005`); a call to a service that exits without answering, which the bus answers with `NoReply` (`CALL-003`); `dbusdo own --replace` taking the slow service's name, which allowed replacement, and giving it up a second later (`NAME-003`, then `NAME-004` for both names, the leaver having exited); and 300 signals in one second (`SIG-001`).",
    "NAME-005": "A connection that asked for every signal and was then held stopped, while 5,000 signals of 2 KiB a second for three seconds were sent: The bus held what it wasn't reading. `SIG-001` comes with it, for the load.",
    "INS-002": "The recorder reads through its helper and is held stopped while 20 MB of signals pass. The helper, still reading, holds them for it past the recorder's budget of 1 MiB and lets go, as it's there to: The recording ends at the message where it let go, and is whole up to there.",
    "INS-001, INS-004": "A recording's messages written beside it as a standard capture file, then imported: The file's stamps are its writer's wall clock, and it names no machine or boot, so the imported capture names none either.",
    "INS-003": "No test has seen the instrument lose a message, and none was made to. The finding is shown on the recording of the section before, with one message record taken out by `jq`: It's what the finding says when positions in what the monitor read have no record.",
    "DRIFT-001, -003, -004, -006, -007, -008, -009, -012": "Two descriptions of one interface, `old.xml` and `new.xml`, made to differ by one change of each kind. `DRIFT-002`, `-005` and `-011` are shown by [the changed-signature use case](../a-client-broken-by-a-changed-signature/README.md).",
    "DRIFT-010": "A service exporting two objects, read with `introspect`, then the same service exporting one, read again: `--objects` compares the objects of two live readings.",
    "POL-002, POL-005, POL-006, POL-007, AUD-004": "A tree of files read with `audit collect --root --no-bus`: The machine's own `system.conf`, a `passwd` and `group` naming root and messagebus, and the files of `policy/`: One letting every user send to every name, one for a user the tree hasn't got, an `at_console` block, one that isn't well-formed, and a system service file whose name isn't its bus name. The file letting everyone send also owns a name with a rule dbus-broker reads more widely, so `POL-004` comes too.",
    "BUS-004": "dbus-broker 37 never applies a match rule's `destination` ([match rules](../../reference/match-rules.md)), so `--service`, which is `sender` or `destination`, takes everything there: The recorder says so before it begins, and the capture gives `BUS-004`. dbus-broker is started as the tests start it, from `LAMCO_DBUS_BROKER_DIR` when it's unpacked there.",
    "SBX-003, SBX-006": "The flaw probes of `dbusdo sandbox probe` against xdg-dbus-proxy 0.1.6, built from its tag: It has all three flaws. The toolkit's evaluator of a proxy's filter models the fixed proxy, so the flawed one decides a probe otherwise, and `SBX-006` says so: The finding for a proxy the evaluator doesn't match.",
}
out = [f"""# Every finding, made to happen

*Written by `readme.py` from a run on 2026-12-01 on Debian 13, against private dbus-daemon 1.16.2 and dbus-broker
37 buses, with a development build, version 0.1.0. Everything is in this folder: `run.sh` ran it, `actors.py` is the
made-up programs, `old.xml` and `new.xml` the two interface descriptions, `policy/` the crafted files, and
`run.txt` what it printed, quoted below as it was.*

A finding is only worth reading if it means what it says. This page makes each one happen on purpose, from
something small and known, and shows what the toolkit said: {len(shown)} of the catalog's {catalog} here, the
rest in the use cases and measurements the [coverage table](../../reference/coverage.md) names. Two can't be
made on a test machine: `AUD-007` needs a live system service whose owner runs in another unit than its files
name, and `SBX-005` a running Flatpak whose proxy's options can't be read back.

Paths like `/var/tmp/every-finding.XXXXXX` are the run's own scratch directory.
"""]
for key in order:
    title, body = sections[key]
    out.append(f"## {title}\n\n{why[key]}\n\n```text\n{body}\n```\n")
out.append("""## Running it

```bash
./run.sh /path/to/the/binaries /path/to/xdg-dbus-proxy-0.1.6
./readme.py
```

It needs dbus-daemon, dbus-broker (installed, or unpacked where `LAMCO_DBUS_BROKER_DIR` says, with bwrap),
Python with GObject introspection, `jq`, and for the last section a build of xdg-dbus-proxy 0.1.6. Everything
it starts it stops, and it removes its scratch directory.
""")
open("README.md", "w").write("\n".join(out))
print(f"{len(shown)} findings shown")
