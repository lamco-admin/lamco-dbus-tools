#!/usr/bin/python3
"""A made-up service for the page: com.example.Lookup at /lookup, whose Find
answers at once, except every tenth call, which takes 15 ms when SLOW=1."""
import os, time
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Lookup">
  <method name="Find"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
</interface></node>"""
slow = os.environ.get("SLOW") == "1"
calls = 0

def on_call(conn, sender, path, iface, method, params, invocation):
    global calls
    calls += 1
    if slow and calls % 10 == 0:
        time.sleep(0.015)
    invocation.return_value(GLib.Variant("(s)", ("found " + params[0],)))

bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["BUS"], Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
bus.register_object("/lookup", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
              GLib.Variant("(su)", ("com.example.Lookup", 4)), None, 0, -1, None)
GLib.MainLoop().run()
