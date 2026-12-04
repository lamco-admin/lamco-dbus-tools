#!/usr/bin/python3
"""A made-up busy bus for the page: One connection emits com.example.Feed.Tick
as fast as it can, and 20 others each ask the bus for it, so the bus copies
every signal 20 times. Runs for FLOOD_SECONDS."""
import os, time
from gi.repository import Gio, GLib

flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
listeners = [Gio.DBusConnection.new_for_address_sync(os.environ["BUS"], flags) for _ in range(20)]
for c in listeners:
    c.signal_subscribe(None, "com.example.Feed", "Tick", None, None, 0, lambda *a: None)
sender = Gio.DBusConnection.new_for_address_sync(os.environ["BUS"], flags)
loop = GLib.MainLoop()
end = time.monotonic() + float(os.environ.get("FLOOD_SECONDS", "8"))
sent = 0

def tick():
    global sent
    for _ in range(200):
        sender.emit_signal(None, "/feed", "com.example.Feed", "Tick", GLib.Variant("(u)", (sent,)))
        sent += 1
    if time.monotonic() > end:
        print(f"flood: {sent} signals sent, each to 20 listeners")
        loop.quit()
        return False
    return True

GLib.idle_add(tick)
loop.run()
