# The hooks' cost to sockets that aren't a bus's, before and after the length check

*Run 2026-12-02 on Debian 13 (a test VM, kernel 6.12.118, 3 CPUs), with version 0.1.0. `run.sh` ran it and
`run.txt` is its output. "before" is the build before the change, "after" the build with it.*

Each write and read on a local stream socket passes the hooks while the kernel part runs. A socket with an
address of its own had it copied, up to 108 bytes, and looked up among the buses each time, and since the
sd-bus fix its peer's too. The change keeps a table of the watched buses' address lengths, and a socket whose
address is of any other length passes without the copy or the lookup.

The host wasn't quiet: Its load was 5.22 at the start and 2.12 at the end. So each of five repetitions ran both
builds, each without hooks and then with its own, the user's session bus watched, and the figures below are the
medians of the five, each run against its own no-hooks run beside it. A figure is one byte written and read
back, the median of 5 runs of 200,000.

| | Added by the hooks, unnamed pair | Added by the hooks, bound to a path | The path's part: bound less unnamed |
|---|---|---|---|
| Before | 402 ns | 562 ns | 164 ns |
| After | 420 ns | 467 ns | 41 ns |

- **The path's part** fell from 164 ns to 41 ns a write and read: A socket bound to a path now costs about what
  an unnamed one does.
- **The rest,** about 0.4 µs a write and read with either build, is the four hooks' entry and exit themselves,
  which this change doesn't touch. An unnamed socket has no address to look up.
- **Every call is still split:** Both builds passed the split tests, on dbus-daemon and dbus-broker, with the
  service whose socket has an address of its own among them.

A run from a build in a directory with a long name failed first: Its tests' sockets, under that directory, were
longer than a socket's address may be. Both builds were then built under `/var/tmp`, as stage 11's were.
