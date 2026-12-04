#!/usr/bin/python3
"""A made-up service for the page: com.example.Settings at /settings, with a
Theme property and an Apply method. The bug: Apply exits the service when the
theme is "dark". Started by the bus from its service file."""
import os
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Settings">
  <property name="Theme" type="s" access="readwrite"/>
  <method name="Apply"/>
</interface></node>"""
state = {"Theme": "light"}

def call(conn, sender, path, iface, method, params, inv):
    if state["Theme"] == "dark":
        os._exit(1)
    inv.return_value(None)

def get(conn, sender, path, iface, prop):
    return GLib.Variant("s", state[prop])

def set_(conn, sender, path, iface, prop, value):
    state[prop] = value.unpack()
    return True

bus = Gio.DBusConnection.new_for_address_sync(
    os.environ["DBUS_STARTER_ADDRESS"],
    Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION)
bus.register_object("/settings", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], call, get, set_)
bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
              GLib.Variant("(su)", ("com.example.Settings", 4)), None, 0, -1, None)
GLib.MainLoop().run()
