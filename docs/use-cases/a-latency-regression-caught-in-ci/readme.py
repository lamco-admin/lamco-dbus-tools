#!/usr/bin/python3
"""Writes README.md from ci-v1.txt, ci-v2.txt and the JUnit reports: The
figures quoted are those of the last run. Run after the two jobs."""
import re

def lines(f):
    return [l for l in open(f).read().splitlines() if not l.startswith("dbus-daemon")]

v1, v2 = lines("ci-v1.txt"), lines("ci-v2.txt")
first = lambda ls, start: next(l for l in ls if l.startswith(start))
row = lambda ls: next(l for l in ls if "com.example.Catalog.Lookup     500" in l)
c1, c2 = first(v1, "500 calls, 500 answered"), first(v2, "500 calls, 500 answered")
fail = first(v2, "call --repeat 500").replace(
    "com.example.Catalog /com/example/Catalog com.example.Catalog.Lookup s widget", "...")
over = [l for l in v2 if l.startswith("Over the limit") or l.startswith("  com.example.Catalog.Lookup:")]
ex1, ex2 = first(v1, "dbusdo exit"), first(v2, "dbusdo exit")
within = first(v1, "1 group with answered calls")
i = next(i for i, l in enumerate(v2) if re.match(r"\d+ signals in", l))
sig = v2[i:i + 5]
failure = re.search(r'<failure message="([^"]+)"', open("timing-v2.xml").read()).group(1)
findings = open("findings-v2.xml").read().strip().split("\n", 1)[1]
nums = lambda s: dict(re.findall(r"(min|median|95th|99th|max) ([0-9.]+ [µm]s)", s))
n1, n2 = nums(c1), nums(c2)
nl = "\n"
page = f'''# A latency regression caught in CI: The median didn't move

*Written by `readme.py` from a run on 2026-12-01 on Debian 13, each job under `dbus-run-session` with a bus of its
own (dbus-daemon 1.16.2), with a development build, version 0.1.0; first written earlier and run again for the final
build. The service is made up for this page: `catalog.py`. The job is `ci.sh`; every output quoted is in this
directory.*

## The change

Version 2 of a catalog service rebuilds its index every 50 lookups, which takes 30 ms. It passes its own
tests, and a check on the average or the median would pass it too. One lookup in fifty, a user waits.

## The job

```sh
python3 catalog.py "$VERSION" &
dbussee --quiet record --service com.example.Catalog --duration 4 --out "rec-v$VERSION.json" &
dbusdo --out "acts-v$VERSION.json" call --repeat 500 --max-p99 10 \\
  com.example.Catalog /com/example/Catalog com.example.Catalog.Lookup s widget
dbustell timing "rec-v$VERSION.json" --by method --max-p99 10 --junit "timing-v$VERSION.xml"
dbustell health "rec-v$VERSION.json" --junit "health-v$VERSION.xml"
dbustell findings "rec-v$VERSION.json" --junit "findings-v$VERSION.xml"
dbustell signals "rec-v$VERSION.json" --top 3
```

Run as `dbus-run-session -- ./ci.sh VERSION`, so the job has a bus of its own and touches no one else's.
The limit is 10 ms at the 99th percentile, checked twice: At the caller, by `dbusdo`, which is what a client
waits; and at the bus, by `dbustell` from a recording, which is what the service took.

## Version 1

```
{c1}
{row(v1)}
{within}
{ex1}
```

## Version 2

```
{c2}
{fail}
{row(v2)}
{over[0]}
{over[1]}
{ex2}
```

The median at the caller went from {n1["median"]} to {n2["median"]}, and the 95th percentile from {n1["95th"]} to
{n2["95th"]}: Noise. The 99th went from {n1["99th"]} to {n2["99th"]}. Both programs fail the job, and the JUnit
report names the method:

```xml
<testsuite name="dbustell timing" tests="1" failures="1">
  <testcase name="com.example.Catalog.Lookup">
    <failure message="{failure}">...</failure>
  </testcase>
</testsuite>
```

## The rest of the recording

The same recording gives the job its health and findings as JUnit reports, a case for each finding, a problem
failing its case and a notice not; the commands themselves exit 0, having done their job, and it's the report a
CI system reads that fails the build. Here only a notice:

```xml
{findings}
```

And the signals the job saw, the busiest first:

```
{nl.join(sig)}
```

Nothing but the bus's own: A change that started broadcasting would show here, and `SIG-001` would name a storm.

## Choosing the limit

- The 99th percentile needs enough calls to mean something. The toolkit takes the nearest rank: Of 500
  calls it's the 495th, the sixth slowest; with fewer than 100 it's the slowest single call.
- A limit well above what the service normally takes, here 10 ms against a quarter of a millisecond, keeps
  a loaded CI machine from failing a good build.
- `dbusdo`'s figure holds both trips across the socket; `dbustell`'s, from the recording, holds the bus and
  the service. A limit on one is a limit on what that one measures.

## What made it catchable

- A distribution, not an average: One call in fifty hides in every summary but the tail.
- An exit status and a JUnit report a CI system already reads.
- A bus of the job's own, so nothing else on the machine moves the figures.
'''
open("README.md", "w").write(page)
