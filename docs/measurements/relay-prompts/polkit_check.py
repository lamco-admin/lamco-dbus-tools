#!/usr/bin/env python3
"""Ask polkit whether this program may do an administrator's action, letting
it ask the person at the screen. The subject is this program's own bus name,
so polkit finds who's asking through the bus, which behind the relay names
the relay's process. Nothing is changed: The answer is all that's wanted."""
import sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

ACTION = sys.argv[1] if len(sys.argv) > 1 else "org.freedesktop.hostname1.set-static-hostname"
bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
me = bus.get_unique_name()
subject = ("system-bus-name", {"name": GLib.Variant("s", me)})
try:
    r = bus.call_sync("org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority",
                      "org.freedesktop.PolicyKit1.Authority", "CheckAuthorization",
                      GLib.Variant("((sa{sv})sa{ss}us)", (subject, ACTION, {}, 1, "")),
                      GLib.VariantType("((bba{ss}))"), Gio.DBusCallFlags.ALLOW_INTERACTIVE_AUTHORIZATION,
                      180000, None)
    authorized, challenge, details = r.unpack()[0]
    print(f"as {me}: authorized={authorized} challenge={challenge} details={dict(details)}")
    sys.exit(0 if authorized else 3)
except GLib.Error as e:
    print(f"as {me}: error {e.message}")
    sys.exit(4)
