# Policy cases on both bus implementations, and the Flatpak proxy seen from a monitor

Run 2026-11-28, 05:43 to 05:45 UTC. `cases.sh` gives one policy file to a private dbus-daemon 1.16.2
(Debian 13) and to a private dbus-broker 37-9 (Fedora 45), and sends the same probes. `proxy.sh` puts
xdg-dbus-proxy 0.1.9 in front of a private dbus-broker with a monitor attached.

## The same policy, two answers

Every policy starts from "allow every send and receive". "Passed" means the call reached the service.

| Case | Probe | dbus-daemon 1.16.2 | dbus-broker 37 |
|---|---|---|---|
| 1. `deny send_interface="com.example.Svc"` | A call that names the interface | Denied | Denied |
| 1. the same | A call with no interface header | Denied | **Passed** |
| 1b. `deny send_destination="com.example.Svc"` | A call to the name | Denied | Denied |
| 2. 1b, then `allow send_destination_prefix="com.other" send_interface="com.example.Svc"` | A call to com.example.Svc | Denied | **Passed** |
| 3. 1b, then `allow send_error="com.example.Err"` | A call to the name | Passed | Passed |
| 4. `allow own="com.example.Svc"` and no other own rule | Own `com.example.Svc.Sub` | Denied | **Granted** |
| 4. the same | Own `com.example.Other` | Denied | Denied |
| 5. A `deny` inside `<policy user="no-such-user-xyz">` | A call to the name | Passed | Passed |

Three cases differ. In case 2 dbus-broker does not know `send_destination_prefix` and keeps the rest of
the rule, which then allows by interface alone. In case 4 an exact `own` rule also covers names below
it. Case 3 is the same on both and is a surprise on both: A rule that names only an error allows an
ordinary call, since a call has no error name to compare. dbus-daemon refuses to start on a rule that
names a member with no interface or path; the first form of case 2 found that.

## What a monitor on dbus-broker sees of a filtered program

The proxy was started with `--filter --see=com.example.Seen --talk=com.example.Talk`. Through it, a call
to a name outside the grant answered `ServiceUnknown`, and `ListNames` showed 1 well-known name where a
direct connection showed 2. The monitor on the bus recorded the proxy's own start (two `AddMatch`, two
`GetNameOwner`) and one `Ping` with an empty destination: The stand-in the proxy sends in place of a call
it hides. On dbus-daemon 1.16.2 the same stand-in is not shown to monitors (report T10). So on
dbus-broker a monitor can count the calls a sandbox proxy swallowed, and can't say which they were.

## Not done

VM 137 has Flatpak 1.18.4 and no application installed, so no running Flatpak instance was looked at.
The emulated 64-bit ARM machine could not be reached with any key at hand; the ARM build is checked as a
build only.
