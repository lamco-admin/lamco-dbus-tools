#!/usr/bin/env python3
"""A made-up catalog service. Version 2 rebuilds its index every 50
lookups, which takes 30 ms: A change that leaves the median where it was."""
import sys
import time
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

VERSION = int(sys.argv[1])
XML = ("<node><interface name='com.example.Catalog'>"
       "<method name='Lookup'><arg type='s' direction='in'/><arg type='s' direction='out'/></method>"
       "</interface></node>")
lookups = 0

def on_call(conn, sender, path, iface, member, params, invocation):
    global lookups
    lookups += 1
    if VERSION >= 2 and lookups % 50 == 0:
        time.sleep(0.030)
    invocation.return_value(GLib.Variant("(s)", ("found " + params.unpack()[0],)))

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
bus.register_object("/com/example/Catalog", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
Gio.bus_own_name_on_connection(bus, "com.example.Catalog", Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
