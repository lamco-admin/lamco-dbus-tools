#!/usr/bin/python3
"""Made-up programs for the page, each keeping its connection as long as it
runs, one by its first argument, on the bus in
$BUS: slow answers com.example.Slow.Wait after 1.2 s; leaver takes
com.example.Leaver and exits on a call without answering; queue holds
com.example.Queue with a second connection waiting for it; deaf subscribes
to every signal and is then stopped by the script, so it never reads;
shelves N exports N objects /com/example/Shelf/1 to N as com.example.Shelves."""
import os, sys, time
from gi.repository import Gio, GLib

FLAGS = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION

def connect():
    return Gio.DBusConnection.new_for_address_sync(os.environ["BUS"], FLAGS)

def request(conn, name, flags):
    return conn.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
                          "RequestName", GLib.Variant("(su)", (name, flags)), None, 0, -1, None)

def serve(name, method, on_call, flags=4):
    xml = f'<node><interface name="{name}"><method name="{method}"/></interface></node>'
    conn = connect()
    conn.register_object("/", Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0], on_call, None, None)
    request(conn, name, flags)
    return conn

mode = sys.argv[1]
if mode == "slow":
    def wait(conn, sender, path, iface, method, params, inv):
        time.sleep(1.2)
        inv.return_value(None)
    # Replacement allowed (1), so another connection can take the name.
    kept = serve("com.example.Slow", "Wait", wait, 5)
elif mode == "leaver":
    kept = serve("com.example.Leaver", "Go", lambda *a: os._exit(0))
elif mode == "queue":
    first, second = connect(), connect()
    request(first, "com.example.Queue", 0)
    request(second, "com.example.Queue", 0)
elif mode == "shelves":
    xml = '<node><interface name="com.example.Shelf"><property name="Books" type="u" access="read"/></interface></node>'
    conn = connect()
    iface = Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0]
    for n in range(1, int(sys.argv[2]) + 1):
        conn.register_object(f"/com/example/Shelf/{n}", iface, None, lambda *a: GLib.Variant("u", 3), None)
    request(conn, "com.example.Shelves", 4)
elif mode == "deaf":
    conn = connect()
    conn.signal_subscribe(None, None, None, None, None, 0, lambda *a: None)
GLib.MainLoop().run()
