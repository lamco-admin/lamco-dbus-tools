# A running Flatpak application, read from outside, from inside, and replayed

Run 2026-11-28, 14:03 to 14:08 UTC, on Fedora 45 with Flatpak 1.18.4, xdg-dbus-proxy 0.1.9 and dbus-broker 37.
`org.gnome.TextEditor` was installed for the user from Flathub and started with `sh` as its command, so
that its sandbox and proxy ran with no window. `flat.sh` and `replay.sh` are the scripts. The kernel's
`ptrace_scope` was 1, and the proxy's arguments were still readable by another process of the same user.
Home directory paths are as the guest had them.

## What the checks showed

1. The grant in the application's metadata file and what `flatpak info --show-permissions` prints are the same.
2. The running instance has a directory under the runtime directory with `info`, `bwrapinfo.json` and `pid`.
3. The proxy's exact arguments were read back from `/proc/PID/fd`: The session bus grant, with the names
   Flatpak always adds, and the accessibility bus grant after it.
4. From inside, the application saw 11 well-known names where the session bus had 134, and a call to a
   name outside the grant answered `ServiceUnknown`. The static test binary ran inside the sandbox from
   the application's own data directory.
5. The same grant, given to the host's proxy in front of a private bus, allowed owning a name under the
   application's own prefix and hid everything else.

## Output

```
== 1. the grant, from files
[Context]
shared=ipc;
sockets=fallback-x11;wayland;
devices=dri;
filesystems=xdg-run/gvfsd;host;xdg-run/gvfs;

[Session Bus Policy]
org.gtk.vfs.*=talk
org.freedesktop.FileManager1=talk

-- flatpak info --show-permissions:
[Context]
shared=ipc;
sockets=fallback-x11;wayland;
devices=dri;
filesystems=xdg-run/gvfsd;host;xdg-run/gvfs;

[Session Bus Policy]
org.gtk.vfs.*=talk
org.freedesktop.FileManager1=talk
== 2. a running instance
1318800157	2764	2790	org.gnome.TextEditor	org.gnome.Platform
instance dir:
total 12
drwxr-xr-x. 2 USER USER  120 Nov 28 08:05 .
drwxr-xr-x. 5 USER USER  100 Nov 28 08:05 ..
-rw-r--r--. 1 USER USER  125 Nov 28 08:05 bwrapinfo.json
-rw-r--r--. 1 USER USER 2086 Nov 28 08:05 info
-rw-r--r--. 1 USER USER    4 Nov 28 08:05 pid
-rw-r--r--. 1 USER USER    0 Nov 28 08:05 .ref
-- info file, bus sections:
5:[Instance]
6-instance-id=1318800157
7-instance-path=/home/USER/.var/app/org.gnome.TextEditor
8-app-path=/home/USER/.local/share/flatpak/app/org.gnome.TextEditor/x86_64/stable/8effd3457368016ed2bcb2a7b7c5058938c7ad949050d282c4337951a91941a4/files
9-app-commit=8effd3457368016ed2bcb2a7b7c5058938c7ad949050d282c4337951a91941a4
10-app-extensions=org.gnome.TextEditor.Locale=dea9bd4a661662b93fc18ef6968cb45baa8a8d67b48e36adc613c2a2ce810e33
11-runtime-path=/home/USER/.local/share/flatpak/runtime/org.gnome.Platform/x86_64/51/8aba85f0de529e165481ae5e7162643aae8b85ef3522e09680b7fb7fa277dcac/files
--
27:[Session Bus Policy]
28-org.gtk.vfs.*=talk
29-org.freedesktop.FileManager1=talk
30-
31-[Environment]
32-ALSA_CONFIG_PATH=/usr/share/alsa/alsa-flatpak.conf
33-GI_TYPELIB_PATH=/app/lib/girepository-1.0
== 3. the proxy, read back from /proc
proxy pid 2787: /usr/bin/xdg-dbus-proxy --args=80 
  fd 80 -> /memfd:bwrap-args (deleted)
25
--fd=79
unix:path=/run/user/1000/bus
/run/user/1000/.dbus-proxy/session-bus-proxy-VQPNZ3
--filter
--own=org.gnome.TextEditor.*
--own=org.mpris.MediaPlayer2.org.gnome.TextEditor.*
--talk=org.gtk.vfs.*
--talk=org.freedesktop.FileManager1
--call=org.freedesktop.portal.*=*
--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*
unix:path=/run/user/1000/at-spi/bus
/run/user/1000/.dbus-proxy/a11y-bus-proxy-LCPNZ3
--filter
--sloppy-names
--broadcast=org.a11y.atspi.Registry=org.a11y.atspi.Registry.EventListenerRegistered@/org/a11y/atspi/registry
--broadcast=org.a11y.atspi.Registry=org.a11y.atspi.Registry.EventListenerDeregistered@/org/a11y/atspi/registry
--call=org.a11y.atspi.Registry=org.a11y.atspi.Socket.Embed@/org/a11y/atspi/accessible/root
--call=org.a11y.atspi.Registry=org.a11y.atspi.Socket.Unembed@/org/a11y/atspi/accessible/root
--call=org.a11y.atspi.Registry=org.a11y.atspi.Registry.GetRegisteredEvents@/org/a11y/atspi/registry
--call=org.a11y.atspi.Registry=org.a11y.atspi.DeviceEventController.GetKeystrokeListeners@/org/a11y/atspi/registry/deviceeventcontroller
--call=org.a11y.atspi.Registry=org.a11y.atspi.DeviceEventController.GetDeviceEventListeners@/org/a11y/atspi/registry/deviceeventcontroller
--call=org.a11y.atspi.Registry=org.a11y.atspi.DeviceEventController.NotifyListenersSync@/org/a11y/atspi/registry/deviceeventcontroller
--call=org.a11y.atspi.Registry=org.a11y.atspi.DeviceEventController.NotifyListenersAsync@/org/a11y/atspi/registry/deviceeventcontroller
--filter
--call=org.gnome.TextEditor.Sandboxed.*=org.a11y.atspi.Socket.Embedded
== 4. the bus's view (questions to the bus only)
connections on the session bus: 208, well-known names: 134
== 5. from inside the sandbox
address: unix:path=/run/flatpak/bus
system: 
total 0
drwx------. 7 USER USER 220 Nov 28 08:05 .
drwx------. 7 USER USER 200 Nov 28 08:05 ..
drwx------. 3 USER USER  60 Nov 28 08:05 app
srwxr-xr-x. 1 USER USER   0 Nov 28 08:05 at-spi-bus
srwxr-xr-x. 1 USER USER   0 Nov 28 08:05 bus
dr-x------. 2 USER USER   0 Dec 31  1969 doc
drwx------. 3 USER USER  60 Nov 28 08:05 .flatpak
drwx------. 2 USER USER 100 Nov 28 08:05 ld.so.conf.d
drwx------. 2 USER USER  60 Nov 28 08:05 p11-kit
-rw-------. 1 USER USER   0 Nov 28 08:05 per-app-dirs-ref
srwxr-xr-x. 1 USER USER   0 Nov 28 08:04 wayland-0
34
unique_name Some(":1.97")
names_total 22 well_known 11
  org.freedesktop.DBus
  org.freedesktop.portal.Desktop
  org.freedesktop.portal.Documents
  org.freedesktop.portal.IBus
  org.gtk.vfs.AfcVolumeMonitor
  org.gtk.vfs.Daemon
  org.gtk.vfs.GPhoto2VolumeMonitor
  org.gtk.vfs.GoaVolumeMonitor
  org.gtk.vfs.MTPVolumeMonitor
  org.gtk.vfs.Metadata
  org.gtk.vfs.UDisks2VolumeMonitor
-- a call from inside to a name outside the grant:
ERR other org.freedesktop.DBus.Error.ServiceUnknown: org.freedesktop.DBus.Error.ServiceUnknown
```

## The grant replayed

```
session grant replayed:
--filter
--own=org.gnome.TextEditor.*
--own=org.mpris.MediaPlayer2.org.gnome.TextEditor.*
--talk=org.gtk.vfs.*
--talk=org.freedesktop.FileManager1
--call=org.freedesktop.portal.*=*
--broadcast=org.freedesktop.portal.*=@/org/freedesktop/portal/*
  names                                    unique_name Some(":1.1") names_total 2 well_known 1 
  probe com.example.Svc com.example.Svc Echo ERR other org.freedesktop.DBus.Error.ServiceUnknown: org.freedesktop.DBus.Error.ServiceUnknown 
  own org.gnome.TextEditor.Probe           OK 
  own com.example.NotMine                  ERR fdo org.freedesktop.DBus.Error.ServiceUnknown: org.freedesktop.DBus.Error.ServiceUnknown
```
