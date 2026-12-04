#!/usr/bin/python3
"""A made-up service for the page: com.example.Dialogs at /dialogs, whose Ask
answers at once, except every third call, which it never answers."""
import os
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Dialogs">
  <method name="Ask"><arg name="question" type="s" direction="in"/><arg name="answer" type="s" direction="out"/></method>
</interface></node>"""
calls = 0
held = []

def on_call(conn, sender, path, iface, method, params, inv):
    global calls
    calls += 1
    if calls % 3 == 0:
        held.append(inv)  # kept, never answered
        return
    inv.return_value(GLib.Variant("(s)", ("yes",)))

bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["BUS"], Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
bus.register_object("/dialogs", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], on_call, None, None)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
              GLib.Variant("(su)", ("com.example.Dialogs", 4)), None, 0, -1, None)
GLib.MainLoop().run()
