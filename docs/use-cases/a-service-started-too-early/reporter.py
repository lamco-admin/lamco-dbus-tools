#!/usr/bin/env python3
"""A made-up session service that reads its settings directory from its
environment when it starts, as many do."""
import os
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

SETTINGS = os.environ.get("EXAMPLE_SETTINGS_DIR", "")
XML = ("<node><interface name='com.example.Reporter'>"
       "<method name='Settings'><arg type='s' direction='out'/></method>"
       "<method name='Quit'/></interface></node>")
loop = GLib.MainLoop()

def on_call(conn, sender, path, iface, member, params, invocation):
    if member == "Settings":
        invocation.return_value(GLib.Variant("(s)", (SETTINGS or "no settings directory: using defaults",)))
    else:
        invocation.return_value(None)
        GLib.idle_add(loop.quit)

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
bus.register_object("/com/example/Reporter", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
Gio.bus_own_name_on_connection(bus, "com.example.Reporter", Gio.BusNameOwnerFlags.NONE, None, None)
loop.run()
