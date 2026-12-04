#!/usr/bin/python3
"""A made-up service for the page: com.example.Catalog at /catalog, whose
Find answers with a title's shelf. VERSION=2 is the upgrade: Find takes three
times as long, and the service also takes com.example.Catalog.Indexer."""
import os, time
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Catalog">
  <method name="Find"><arg name="title" type="s" direction="in"/><arg name="shelf" type="s" direction="out"/></method>
</interface></node>"""
v2 = os.environ.get("VERSION") == "2"

def on_call(conn, sender, path, iface, method, params, inv):
    time.sleep(0.006 if v2 else 0.002)
    inv.return_value(GLib.Variant("(s)", ("shelf 7 for " + params[0],)))

bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["BUS"], Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
bus.register_object("/catalog", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
for name in ["com.example.Catalog"] + (["com.example.Catalog.Indexer"] if v2 else []):
    bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                  GLib.Variant("(su)", (name, 4)), None, 0, -1, None)
GLib.MainLoop().run()
