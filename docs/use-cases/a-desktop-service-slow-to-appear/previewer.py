#!/usr/bin/python3
"""A made-up desktop service for the page: com.example.Previewer at /preview,
which loads a cache for LOAD_SECONDS before it takes its name, as a service
that reads its state at start does, then answers Ping at once."""
import os, time
from gi.repository import Gio, GLib

XML = """<node><interface name="com.example.Previewer">
  <method name="Ping"><arg type="s" direction="out"/></method>
</interface></node>"""

time.sleep(float(os.environ.get("LOAD_SECONDS", "0")))
print("cache loaded", flush=True)

def on_call(conn, sender, path, iface, method, params, invocation):
    invocation.return_value(GLib.Variant("(s)", ("pong",)))

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
node = Gio.DBusNodeInfo.new_for_xml(XML)
bus.register_object("/preview", node.interfaces[0], on_call)
Gio.bus_own_name_on_connection(bus, "com.example.Previewer", Gio.BusNameOwnerFlags.NONE, None, None)
GLib.MainLoop().run()
