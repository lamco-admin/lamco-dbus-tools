# Stage 7 measurements: Sandboxes

*Measured 2026-11-29. Here: Debian 13, x86_64, with xdg-dbus-proxy `0.1.6-1+deb13u3`, bubblewrap 0.12.0,
dbus-daemon 1.16.2 and an unpacked dbus-broker 37. On a machine with Flatpak: Fedora 45 Workstation,
kernel 7.3.6, GNOME Shell 51.1 logged in at the console, Flatpak 1.18.4, xdg-dbus-proxy 0.1.9, dbus-broker
only, `kernel.yama.ptrace_scope` 1. The raw output of the Fedora run is in `fedora45/`, with the scripts
that made it.*

## 1. The done criterion, on Fedora 45

| Criterion | Result |
|---|---|
| The inventory matches `flatpak info --show-permissions` for each application | The one installed, `io.lamco.rdp-server`: The same on both buses (`fedora45/show.out2`) |
| The offline evaluator and the probe agree on every probe | 385 of 385 probes of the application's grant from its files, and 390 of 390 of its running proxy's options, with the session bus's 77 names mirrored on a private dbus-broker; every name list and broadcast as the evaluator said (`probe-app.txt`, `probe-inst.out`) |
| A running application's connection is tied to it | The application run as `flatpak run --command=.../dbusdo ... own io.lamco.rdp-server.Probe 25`: Its proxy, process 3804, found by its `/.flatpak-info`, and its connection `:1.129` found as the one whose process the bus names as that proxy (`list.out2`) |

The application's server never ran: Its sandbox was run with a command of the toolkit's own, which held a
name under the application's own prefix and called the portal once. Nothing of the application's was
changed.

## 2. The evaluator against the real proxy, here

| Run | Probes | Result |
|---|---|---|
| The research's grant (T10, section 1.5) with this machine's 46 session-bus names mirrored | 252 | All agreed; the names shown and all 42 broadcasts as said |
| The research's grant with its own connections, on each bus implementation (`tests/sandbox.rs`) | 74 | All agreed |
| 150 stand-ins, on each bus implementation | 765 | All agreed |

## 3. The three flaws, by behavior

| Proxy | Its version string | CVE-2026-34080 | CVE-2026-93676 | CVE-2026-94422 |
|---|---|---|---|---|
| Debian 13 `0.1.6-1+deb13u3` | 0.1.6 | fixed | fixed | fixed |
| Fedora 45 `0.1.9-1.fc45` | 0.1.9 | fixed | fixed | fixed |
| Upstream 0.1.6, built here | 0.1.6 | flawed | flawed | flawed |
| Upstream 0.1.8, built here | 0.1.8 | fixed | fixed | flawed |

As the advisories say. Debian's and upstream's 0.1.6 print the same version and behave differently. On
upstream 0.1.6 the grant probe also caught the first flaw by itself, as a disagreement on the eavesdrop
match.

## 4. A running application, end to end, here

An application laid out as Flatpak lays it out, its proxy run in bwrap with the application's
`/.flatpak-info` mounted and its options given through `--args`, with one name the files don't give
(`tests/sandbox.rs`, on each bus implementation):

- The instance found, its proxy tied to it, its connection tied to the proxy.
- `SBX-001` for the grant of the host-command service, and `SBX-002` for the extra name.
- With a recording beside it, the application's call to one granted name seen, and `SBX-004` for the two
  it didn't use.
- From inside, with the static `dbussee`: The three names its grant allows, and not the hidden one.

## 5. From inside, on Fedora 45

`flatpak run --command=/var/tmp/lamco/dbussee --filesystem=/var/tmp/lamco io.lamco.rdp-server sandbox inside`
saw 4 well-known names, the bus and three portals, where the session bus had 77, and none of the names
that amount to leaving a sandbox (`fedora45/inside.out`).

## 6. The live checks carried to this stage

| Check | Result |
|---|---|
| A running Flatpak instance | Run, above |
| The proxy's arguments under a stricter ptrace setting | Read back with `ptrace_scope` 1, from a process of the same user that isn't the proxy's ancestor. Stricter settings weren't run |
| A Snap | Not run: No machine here has snapd. The reading of `snapd`'s profiles is tested on their written form only |

## 7. A fault found and fixed

The probe first read the proxy's `--log` only when the proxy ended. Past about 64 KiB the pipe filled, and
the proxy stopped at its next log line, at about the 395th message, so a grant probed against a desktop's
whole set of names stalled. Seen on Fedora with 77 names; reproduced here with 120 stand-ins on
dbus-daemon, which ruled out the bus. An ordinary client made 1000 hidden calls through the same proxy
without trouble, which ruled out the proxy. The log is now read as it's written, and a test of 765 probes
covers it.
