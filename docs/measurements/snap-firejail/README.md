# A Snap and Firejail, live

Run 2026-11-30 on ubuntu-24.04-sway (a test VM: Ubuntu 24.04.5, snapd 2.76.3, the session bus
dbus-daemon 1.14.10, xdg-dbus-proxy 0.1.5), with the static build of
version 0.1.0. The test snap is `lamco-dbus-probe/`, packed with `snap pack` and installed with
`--dangerous`; the Firejail profile is `firejail-probe.profile`. `run.sh` installed both, ran everything and
removed both, the VM going back to its baseline. Then on Debian 13 here: xdg-dbus-proxy 0.1.5 built from
its tag, and Ubuntu's own 0.1.5-1ubuntu0.2 package unpacked, each probed with the same grant.

## The Snap

The snap plugs `desktop` and `home` and has a `dbus` slot owning `com.example.SnapProbe` on the session
bus.

| | The toolkit's reading | A call from inside, with `dbus-send` |
|---|---|---|
| The portal, which `desktop` grants | `dbus (send) bus=session interface=org.freedesktop.DBus.Properties path=/org/freedesktop/portal/desktop{,/**} peer=(name=org.freedesktop.portal.Desktop)` among 54 rules | Delivered: The portal answered, `InvalidArgs` for an interface this desktop's portal lacks |
| The user's service manager, which nothing grants | No rule | `AccessDenied`, "An AppArmor policy prevents this sender…", and a `DENIED` line in the journal |
| The secrets service, which needs a plug it hasn't | No rule | The same |
| Its own name | `dbus (bind) bus=session name=com.example.SnapProbe` and the names below it | |

`snap-show.txt` has the 54 rules, `snap-calls.txt` the calls and `snap-denials.txt` AppArmor's lines.

Found:

- `dbussee sandbox show lamco-dbus-probe` found nothing: It matched only a profile's whole label,
  `snap.lamco-dbus-probe.probe`. A snap's name now gives every profile of the snap, its apps and hooks.
- Inside the snap, `dbussee sandbox inside` said no bus answered, because the profile allows no
  `ListNames`. It now says the bus answered, gives its id, says the names were refused and why, and gives
  the AppArmor label it runs under. That's checked on a private bus whose policy refuses `ListNames`, not
  yet inside a snap.
- `busctl` can't connect from inside a strict snap at all: `Failed to connect to bus: Operation not
  permitted`, for the call the profile allows too. `dbus-send` and libdbus can. A test of a snap's grant
  made with `busctl` says nothing about the grant.

## Firejail

Firejail 0.9.72, the profile `dbus-user filter`, `dbus-user.talk org.freedesktop.portal.Desktop`,
`dbus-system none`.

| | The toolkit's reading | A call from inside, with `dbus-send` |
|---|---|---|
| The grant | `--filter --talk=org.freedesktop.portal.Desktop` on the session bus, none on the system bus | |
| The portal | Talk | Delivered, the same `InvalidArgs` |
| The user's service manager | Hidden | `ServiceUnknown`: Hidden by the proxy |

`busctl` under Firejail failed differently: The proxy logged `Invalid message header read` and dropped the
connection. xdg-dbus-proxy learned pipelined authentication, "such as sdbus and zbus", after 0.1.5
(upstream commit 4607d58), and `busctl` is sd-bus.

## The probe on xdg-dbus-proxy 0.1.5

On the VM, `dbusdo sandbox probe` with the Firejail grant said only 36 of 81 calls went as the evaluator
said. The proxy wasn't misbehaving: The probe misread its log. Before 0.1.6 the proxy renumbered the
client's messages, each message it made up itself (`fake AddMatch`, `fake GetNameOwner`) taking a serial
and every later client message going to the bus, and into the log, that many higher. The probe joined
each decision to its call by serial, so after the first made-up message every decision belonged to
another call. It now asks the proxy's version, and before 0.1.6 counts the `fake` lines as it reads the
log and takes their number off.

With the same grant and stand-ins for the portal and the service manager, here:

| Proxy | Calls as the evaluator said | CVE-2026-34080 | CVE-2026-93676 | CVE-2026-94422 |
|---|---|---|---|---|
| 0.1.6, Debian 13's | 24 of 24 | fixed | fixed | fixed |
| 0.1.5, built from upstream's tag | 23 of 24, the one the eavesdrop flaw | flawed | fixed | flawed |
| 0.1.5-1ubuntu0.2, Ubuntu 24.04's security update | 24 of 24 | fixed | fixed | flawed |

Ubuntu's update says `xdg-dbus-proxy 0.1.5` like upstream's and carries the fix for CVE-2026-34080, as
its changelog says; only the probe tells the two apart. It doesn't carry the fix for CVE-2026-94422. Which
of the two builds the VM had wasn't recorded.

## Not done

- `sandbox inside` from inside a real snap, with the change above: It needs the VM again. Run later the
  same day and again on 2026-12-01: `docs/measurements/relay-prompts/README.md`.
- A snap's grant can't be probed by execution from outside, as Flatpak's and Firejail's can: The bus asks
  AppArmor about each message, and there's no proxy to run. The toolkit reads the rules.
