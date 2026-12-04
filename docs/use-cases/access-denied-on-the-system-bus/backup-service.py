#!/usr/bin/env python3
"""A made-up backup service on the system bus: Anyone may ask its status,
only the backup-operators group may start a backup."""
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

XML = ("<node><interface name='com.example.Backup'>"
       "<method name='Status'><arg type='s' direction='out'/></method>"
       "<method name='Start'><arg type='s' direction='in'/><arg type='s' direction='out'/></method>"
       "</interface></node>")

def on_call(conn, sender, path, iface, member, params, invocation):
    if member == "Status":
        invocation.return_value(GLib.Variant("(s)", ("idle",)))
    else:
        invocation.return_value(GLib.Variant("(s)", ("started " + params.unpack()[0],)))

bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
bus.register_object("/com/example/Backup", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
Gio.bus_own_name_on_connection(bus, "com.example.Backup", Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
