# Stage 14: Filtered recordings through the service

Run 2026-12-01 on a Debian 13 workstation (kernel 6.12.118) against private buses: dbus-daemon 1.16.2 and dbus-broker 37,
as the gate runs them. `oracle.txt` is what the tests printed, `cost.txt` the cost runs.

## The done criterion

> The agreement holds for every rule on both implementations, the stage 9 suite passes with filtered
> recordings reading through the service, and the cost is measured and stated.

- **Every rule agrees.** `tests/filter.rs` takes 23 rules covering every key, alone and together, and for each
  records the same traffic twice at once: With a monitor of its own given the rule, so the bus filters, and
  through `dbuskeep`, which filters by `src/listen/rule.rs`. On both implementations each rule's two recordings
  hold the same messages, counted, for every rule. The traffic was made for the keys: Signals on paths in and out
  of a namespace; string, object path and namespace arguments, and one that is neither; a call answered, a call
  refused and a call to the bus; a well-known name changing hands mid-traffic; a call to a name being started;
  and the quoting the two buses read differently.
- **A ring with a rule** fires on the service's history, filtered: 5 of 10 signals, on both buses.
- **The suite through the service.** The gate's second pass, with `dbuskeep` beside every bus, now sends every
  `--service` and `--match` recording through the service too. Three gate runs in a row passed.
- **The cost** is below.

## Where the buses differ

Found reading the source, then held to the running bus by the test; [the match rules
reference](../../reference/match-rules.md) has each.

| Found | dbus-daemon 1.16.2 | dbus-broker 37 |
|---|---|---|
| `destination` in a monitor's rule | Applied | Ignored: `destination='com.example.Echo'` took 77 messages, everything in the window, where dbus-daemon took 18 |
| `path_namespace='/'` | 60 messages: Every path | 15: Only the owner changes the recorder always asks for, no path but `/` |
| `arg1=\,` unquoted | The comma kept in the value | The value ends, as the specification says |
| `NameAcquired` for a name nobody owned, to `destination` that name | Not taken: Sent before the owner is recorded | Not applicable |

The test's runs found the first, second and fourth of these as disagreements between the bus and the service,
each then confirmed in the implementation's source before the evaluator was changed to follow it. The quoting
difference was found in the source first, when the specification's own example failed a unit test against
dbus-daemon's reading, and the test confirms it on both buses.

## Found on the way

- **dbus-broker disconnects monitors past a user's descriptor quota.** With 46 recorders starting at once, each
  snapshot asked for every connection's process descriptor, and dbus-broker logged `UID 1000 exceeded its
  'FDs' quota` and disconnected monitors, `dbuskeep`'s among them ("Monitor :1.1 is being disconnected as it
  does not have the resources to receive a message it subscribed to"). The test starts its recorders 120 ms
  apart and six rules at a time. What it says of the snapshot is a follow-up in the plan.
- **Twelve recorders at a time, not 46.** With all 23 rules at once, the load slowed a start in the activation
  tests running beside it past `ACT-002`'s two seconds. In batches of six rules, three gate runs passed.

## What a filtered recording costs

`dbusdo load 20000 5`, 100,000 signals in 5 seconds, with `dbuskeep` running in every case, as when it keeps
the bus anyway. CPU time of the bus's processes and of `dbuskeep` over the load, the median of three runs, in
milliseconds:

| Rule | Recorder | dbus-daemon | its dbuskeep | dbus-broker | its dbuskeep |
|---|---|---|---|---|---|
| Takes none (`member='NeverSent'`) | none | 1,080 | 1,160 | 1,020 | 1,250 |
| | own monitor | 1,070 | 1,150 | 1,040 | 1,250 |
| | through the service | 1,080 | 1,190 | 1,010 | 1,270 |
| Takes all (`interface='io.lamco.DbusTools.Load'`) | none | 1,110 | 1,160 | 1,000 | 1,190 |
| | own monitor | 1,140 | 1,150 | 1,040 | 1,180 |
| | through the service | 1,120 | 1,520 | 1,010 | 1,520 |

- **A narrow rule costs nothing measurable either way:** Within the runs' spread of about 50 ms.
- **A broad rule** costs the bus about 30 to 40 ms per 100,000 messages with a monitor of its own, 3 to 4%, and
  nothing through the service; the service pays instead, about 330 to 360 ms, or 3.5 µs a message it filters
  and sends.
- So reading through the service moves a recording's cost from the bus, which every program waits on, to the
  service, which nothing waits on, and brings the history with it.
