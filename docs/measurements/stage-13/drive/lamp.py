#!/usr/bin/python3
"""A made-up service for the how-to: com.example.Lamp at /com/example/Lamp,
with a Brightness property that can be set, taking its name so that another
connection may replace it."""
import os
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Lamp">
  <property name="Brightness" type="u" access="readwrite"/>
</interface></node>"""
state = {"Brightness": 1}

def get(conn, sender, path, iface, prop):
    return GLib.Variant("u", state[prop])

def set_(conn, sender, path, iface, prop, value):
    state[prop] = value.unpack()
    conn.emit_signal(None, path, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                     GLib.Variant("(sa{sv}as)", (iface, {prop: value}, [])))
    return True

bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["DBUS_STARTER_ADDRESS"],
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
bus.register_object("/com/example/Lamp", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], None, get, set_)
loop = GLib.MainLoop()
# Allow replacement (1); when replaced, the name is lost and the lamp exits.
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
              GLib.Variant("(su)", ("com.example.Lamp", 1)), None, 0, -1, None)
bus.signal_subscribe("org.freedesktop.DBus", "org.freedesktop.DBus", "NameLost", None, None, 0,
                     lambda *a: loop.quit())
loop.run()
