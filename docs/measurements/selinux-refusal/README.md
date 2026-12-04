# An SELinux refusal of a D-Bus message

*Run 2026-12-02 on Fedora 44 Workstation (a test VM, SELinux enforcing, the system bus dbus-broker 37), with
version 0.1.0 at stage 13. `run.sh` ran it, `asker.py` is the client, and `run.txt` is its output.*

## Making one, with no policy changed

SELinux refuses by not allowing, so a refusal needs a sender whose domain the policy doesn't let talk to the
receiver. Running a program in a confined domain from a login needs a transition the policy doesn't give. But a
process may label the sockets it makes, through `/proc/thread-self/attr/sockcreate`, and the bus judges a
connection by its socket's label. So `asker.py` labels its socket, connects to the system bus, and calls logind's
`Peer.Ping`, the messages built by GLib on its own socket.

As root, with the socket labelled each of these, before the toolkit's run:

| The socket's label | logind's answer |
|---|---|
| `unconfined_t` | A reply |
| `sshd_t` | A reply |
| `chronyd_t`, `httpd_t`, `named_t`, `cupsd_t` | `org.freedesktop.DBus.Error.AccessDenied: Sender is not authorized to send message` |

## What the toolkit makes of it

The system bus recorded as root while `asker.py` called as `sshd_t`, answered, and as `cupsd_t`, refused.

The recording kept the two lines the bus logged about the refusal: SELinux's access vector record, through the
audit system, and dbus-broker's own:

```
USER_AVC pid=722 uid=81 ... msg='avc:  denied  { send_msg } for  scontext=system_u:system_r:cupsd_t:s0 tcontext=system_u:system_r:systemd_logind_t:s0 tclass=dbus permissive=0 ...'
A security policy denied :1.102 to send method call /org/freedesktop/login1:org.freedesktop.DBus.Peer.Ping to org.freedesktop.login1.
```

At first `dbustell errors` counted the `AccessDenied` and said no more: It joined a refusal only to dbus-daemon's
`Rejected send message` line, and the how-to said dbus-broker logged nothing it found. Now it joins dbus-broker's
line too, and SELinux's record beside it:

```
      1  org.freedesktop.DBus.Error.AccessDenied, answering org.freedesktop.login1 org.freedesktop.DBus.Peer.Ping
         the bus logged: A security policy denied :1.102 to send method call /org/freedesktop/login1:org.freedesktop.DBus.Peer.Ping to org.freedesktop.login1.
         SELinux denied send_msg from system_u:system_r:cupsd_t:s0 to system_u:system_r:systemd_logind_t:s0
```

`CALL-004` says the same, and `dbussee --bus system journal` shows both lines without a recording. A unit test
holds the join to these lines, and to dbus-daemon's own.
