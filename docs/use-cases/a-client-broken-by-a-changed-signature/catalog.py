#!/usr/bin/env python3
"""A made-up catalog service in three versions. 1: Lookup(s) -> s.
2: Lookup(s, u flags) -> s, an argument added to the method. 2b: Lookup as
in 1, and a new method LookupWithFlags(s, u) -> s beside it."""
import sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

VERSION = sys.argv[1]
LOOKUP = {
    "1": "<method name='Lookup'><arg name='key' type='s' direction='in'/><arg type='s' direction='out'/></method>",
    "2": "<method name='Lookup'><arg name='key' type='s' direction='in'/><arg name='flags' type='u' direction='in'/>"
         "<arg type='s' direction='out'/></method>",
    "2b": "<method name='Lookup'><arg name='key' type='s' direction='in'/><arg type='s' direction='out'/></method>"
          "<method name='LookupWithFlags'><arg name='key' type='s' direction='in'/><arg name='flags' type='u' direction='in'/>"
          "<arg type='s' direction='out'/></method>",
}[VERSION]
XML = f"<node><interface name='com.example.Catalog'>{LOOKUP}</interface></node>"

def on_call(conn, sender, path, iface, member, params, invocation):
    invocation.return_value(GLib.Variant("(s)", ("found " + params.unpack()[0],)))

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
bus.register_object("/com/example/Catalog", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
Gio.bus_own_name_on_connection(bus, "com.example.Catalog", Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
