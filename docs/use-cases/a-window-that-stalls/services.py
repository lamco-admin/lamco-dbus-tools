#!/usr/bin/env python3
"""Two services that wait on each other: The viewer, asked to open a file,
asks the thumbnailer for a thumbnail and waits; the thumbnailer, asked to
render, asks the viewer for its settings and waits. The viewer can't answer
while it waits, so the thumbnailer's call sits until its timeout."""
import sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

ROLE = sys.argv[1]  # viewer or thumbs
XML = {
    "viewer": "<node><interface name='com.example.Viewer'>"
              "<method name='Open'><arg type='s' direction='in'/><arg type='s' direction='out'/></method>"
              "<method name='Settings'><arg type='s' direction='out'/></method></interface></node>",
    "thumbs": "<node><interface name='com.example.Thumbs'>"
              "<method name='Render'><arg type='s' direction='in'/><arg type='s' direction='out'/></method></interface></node>",
}[ROLE]
NAME = {"viewer": "com.example.Viewer", "thumbs": "com.example.Thumbs"}[ROLE]
PATH = {"viewer": "/com/example/Viewer", "thumbs": "/com/example/Thumbs"}[ROLE]

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)

def call(dest, path, iface, member, args, timeout_ms):
    # A blocking call, as a program written in a hurry makes it.
    try:
        r = bus.call_sync(dest, path, iface, member, args, None, Gio.DBusCallFlags.NONE, timeout_ms, None)
        return r.unpack()[0]
    except GLib.Error as e:
        return "failed: " + e.message

def on_call(conn, sender, path, iface, member, params, invocation):
    if member == "Open":
        thumb = call("com.example.Thumbs", "/com/example/Thumbs", "com.example.Thumbs", "Render", params, 20000)
        invocation.return_value(GLib.Variant("(s)", ("opened, thumbnail " + thumb,)))
    elif member == "Settings":
        invocation.return_value(GLib.Variant("(s)", ("size=128",)))
    elif member == "Render":
        settings = call("com.example.Viewer", "/com/example/Viewer", "com.example.Viewer", "Settings", None, 15000)
        invocation.return_value(GLib.Variant("(s)", ("rendered with " + settings,)))

node = Gio.DBusNodeInfo.new_for_xml(XML)
bus.register_object(PATH, node.interfaces[0], on_call, None, None)
Gio.bus_own_name_on_connection(bus, NAME, Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
