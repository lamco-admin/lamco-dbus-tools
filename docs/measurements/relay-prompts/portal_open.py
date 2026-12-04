#!/usr/bin/env python3
"""Ask the file chooser portal to open a file, and wait for the person at the
screen to choose one or cancel: The portal's Response signal carries it."""
import sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
me = bus.get_unique_name()
token = "lamco_relay_test"
path = "/org/freedesktop/portal/desktop/request/" + me[1:].replace(".", "_") + "/" + token
loop = GLib.MainLoop()
got = {}

def on_response(conn, sender, obj, iface, signal, params):
    code, results = params.unpack()
    got["code"] = code
    got["uris"] = results.get("uris", [])
    loop.quit()

bus.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response",
                     path, None, Gio.DBusSignalFlags.NO_MATCH_RULE, on_response)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "AddMatch",
              GLib.Variant("(s)", (f"type='signal',interface='org.freedesktop.portal.Request',path='{path}'",)),
              None, Gio.DBusCallFlags.NONE, -1, None)
handle = bus.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
                       "org.freedesktop.portal.FileChooser", "OpenFile",
                       GLib.Variant("(ssa{sv})", ("", "lamco-dbus-tools: a test through the relay",
                                                  {"handle_token": GLib.Variant("s", token)})),
                       GLib.VariantType("(o)"), Gio.DBusCallFlags.NONE, -1, None).unpack()[0]
GLib.timeout_add_seconds(180, loop.quit)
loop.run()
names = {0: "chosen", 1: "cancelled", 2: "ended otherwise"}
if "code" not in got:
    print(f"as {me}: no answer in 180 s (request {handle})")
    sys.exit(4)
print(f"as {me}: response {got['code']} ({names.get(got['code'], '?')}), uris={got['uris']}")
sys.exit(0 if got["code"] == 0 else 3)
