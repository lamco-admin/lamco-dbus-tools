#!/usr/bin/python3
"""A made-up settings application for the page: It sets the theme to dark
and applies it, through the session bus it's given."""
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.call_sync("com.example.Settings", "/settings", "org.freedesktop.DBus.Properties", "Set",
              GLib.Variant("(ssv)", ("com.example.Settings", "Theme", GLib.Variant("s", "dark"))),
              None, 0, 2000, None)
try:
    bus.call_sync("com.example.Settings", "/settings", "com.example.Settings", "Apply", None, None, 0, 2000, None)
    print("applied")
except GLib.Error as e:
    print("apply failed:", e.message)
