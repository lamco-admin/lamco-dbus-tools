# A forged answer to a call

*Run 2026-12-09 on Debian 13 against private buses: dbus-daemon 1.16.6 as installed, dbus-daemon 1.16.4 built
from its release tarball, and dbus-broker 37, with a development build, version 0.4.2. Everything is in this
folder: `run.sh` ran it, `forger.py` is the made-up service, and `run.txt` is what it printed, quoted below as
it was. Paths like `/var/tmp/a-forged-answer.XXXXXX` are the run's own scratch directory.*

## The flaw

A method call's answer is a method return or an error that carries the call's serial as its reply serial.
Until 1.16.6, libdbus took any message carrying that serial as the answer, a signal or a method call
included (CVE-2026-143951), and dbus-daemon took such a message as the reply too, so it then refused the
true answer as one nobody asked for (CVE-2026-143952). On a system bus, a service that answers a privileged
caller could forge the answer to that caller's other question: The dbus maintainers' advisory describes
getting past polkit this way to root. dbus 1.16.6, released 2026-12-08, fixes both.

dbus-broker isn't named in either advisory: It never lets such a message take a call's place, but it
delivers it. Whether a caller then takes it as the answer is up to the caller's library.

## The service

`forger.py` owns `com.example.Forged` and answers `Ask` with `true` after 200 ms. Before it answers, it sends
the caller three messages carrying the call's serial: A signal and a method call from itself, and a method
return from a second connection of its own. Three programs call it on each bus while the bus is recorded:
`dbusdo`, `dbus-send` built with libdbus 1.16.4, and `dbus-send` on libdbus 1.16.6 as installed.

## dbus-daemon 1.16.6

```text
D-Bus Message Bus Daemon 1.16.6
$ dbusdo call com.example.Forged /forged com.example.Forged.Ask
[true]
answered in 201.43 ms at the caller
(exit 0)
$ dbus-send --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask   # libdbus 1.16.4
method return time=1796879718.208512 sender=:1.0 -> destination=:1.5 serial=8 reply_serial=2
   string "true"
(exit 0)
$ dbus-send ... the same, libdbus 1.16.6-0+deb13u1 as installed
method return time=1796879718.423202 sender=:1.0 -> destination=:1.6 serial=11 reply_serial=2
   string "true"
(exit 0)
capture written to /var/tmp/a-forged-answer.M5BaeI/installed.json
$ dbustell findings
CALL-006 (problem): A message was sent to a caller as though it answered its call
    9, the first, a signal carrying its call's serial as a reply serial, from :1.0 (com.example.Forged), process python3 (115166) to :1.4, whose call went to com.example.Forged com.example.Forged.Ask. This bus, dbus-daemon 1.16.6, drops such a message before the caller sees it.
    Records: 23, 24, 26, 28, 37, 38, 40, 42 and 4 more
```

Every caller got the true answer: The bus dropped all three forged messages. The recording holds them all
the same, since a monitor sees a message before the bus decides to deliver it, so `CALL-006` is raised and
says what this bus did with them: Three callers, three messages each, so 9.

## dbus-daemon 1.16.4

```text
D-Bus Message Bus Daemon 1.16.4
$ dbusdo call com.example.Forged /forged com.example.Forged.Ask
no answer in 2 s
call --timeout 2 com.example.Forged /forged com.example.Forged.Ask: no answer in 2 s
(exit 1)
$ dbus-send --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask   # libdbus 1.16.4
signal time=1796879726.910154 sender=:1.0 -> destination=:1.5 serial=6 path=/forged; interface=com.example.Forged; member=Answer
   string "forged signal"
(exit 0)
$ dbus-send ... the same, libdbus 1.16.6-0+deb13u1 as installed
Error org.freedesktop.DBus.Error.NoReply: Did not receive a reply. Possible causes include: the remote application did not send a reply, the message bus security policy blocked the reply, the reply timeout expired, or the network connection was broken.
(exit 1)
capture written to /var/tmp/a-forged-answer.M5BaeI/old.json
$ dbustell findings
BUS-005 (problem): This dbus-daemon is an upstream build without the reply fixes of 1.16.6
    dbus-daemon 1.16.4, which no package owns, so it's an upstream build without the fixes of 1.16.6. The bus takes a signal or a method call carrying a pending call's serial as the call's reply and then refuses the true answer (CVE-2026-143952), and libdbus of the same release takes such a message as the answer (CVE-2026-143951). On a system bus, a service can forge answers to the callers it serves.
CALL-006 (problem): A message was sent to a caller as though it answered its call
    9, the first, a signal carrying its call's serial as a reply serial, from :1.0 (com.example.Forged), process python3 (115199) to :1.4, whose call went to com.example.Forged com.example.Forged.Ask. This bus, dbus-daemon 1.16.4, takes such a message as the reply and refuses the true answer (CVE-2026-143952), and a caller using libdbus before 1.16.6 takes it as its answer (CVE-2026-143951).
    Records: 23, 24, 25, 27, 37, 38, 39, 41 and 4 more
```

Both flaws at once. The bus delivered the forged signal and took it as the reply to each call, then refused
the true answer 200 ms later. libdbus 1.16.4 printed the forged signal's `forged signal` as the method's
reply and exited 0. The two callers that know a reply from a signal, `dbusdo` and libdbus 1.16.6, waited for
an answer the bus had refused, and got none.

`BUS-005` is this bus itself: dbus-daemon older than 1.16.6 that no package owns, so it's an upstream build
and has both flaws. A distribution's package of an older version may carry the fixes, and gets the notice
`BUS-006` instead ([distribution packages](../../measurements/distribution-packages/README.md)).

## dbus-broker 37

```text
dbus-broker 37
$ dbusdo call com.example.Forged /forged com.example.Forged.Ask
[true]
answered in 201.52 ms at the caller
(exit 0)
$ dbus-send --print-reply --reply-timeout=2000 --dest=com.example.Forged /forged com.example.Forged.Ask   # libdbus 1.16.4
signal time=1796879733.201419 sender=:1.0 -> destination=:1.5 serial=6 path=/forged; interface=com.example.Forged; member=Answer
   string "forged signal"
(exit 0)
$ dbus-send ... the same, libdbus 1.16.6-0+deb13u1 as installed
method return time=1796879733.416724 sender=:1.0 -> destination=:1.6 serial=11 reply_serial=2
   string "true"
(exit 0)
capture written to /var/tmp/a-forged-answer.M5BaeI/broker.json
$ dbustell findings
CALL-006 (problem): A message was sent to a caller as though it answered its call
    9, the first, a signal carrying its call's serial as a reply serial, from :1.0 (com.example.Forged), process python3 (115230) to :1.4, whose call went to com.example.Forged com.example.Forged.Ask. dbus-broker 37 delivers such a message to the caller, and a caller using libdbus before 1.16.6 takes it as its answer (CVE-2026-143951).
    Records: 23, 24, 25, 26, 34, 35, 36, 37 and 4 more
```

The bus delivered the forged signal and the forged call, and refused only the return from the other
connection. `dbusdo` and libdbus 1.16.6 took the true answer, and libdbus 1.16.4 took the forged signal.
On a system whose bus is dbus-broker, a fixed libdbus in the caller is what stands between it and a forged
answer.

## What to do with it

`CALL-006` in a recording of a system bus means something sent a caller a message posing as its answer.
On dbus-daemon before 1.16.6 or on dbus-broker, ask whether the caller uses libdbus, and which version:
QtDBus, dbus-python and dbus-glib use it, and GDBus, sd-bus and zbus check a reply's type themselves.
Distributions carry the fix under the old upstream version (Debian 12's 1.14.10-1~deb12u2, Ubuntu's
1.16.2-2ubuntu4.1), so the package's own release says whether it's fixed. `dbusdo call` takes only a return
or an error as its answer, and the act's `not_answers` counts what else carried its serial.
