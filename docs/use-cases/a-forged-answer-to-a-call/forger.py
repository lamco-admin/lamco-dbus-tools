#!/usr/bin/python3
"""A made-up service on the bus in $BUS that owns com.example.Forged and
answers com.example.Forged.Ask with "true" after 200 ms. Before it answers,
it sends the caller three messages carrying the call's serial that aren't
its answer: A signal and a method call from itself, each with the call's
serial as its reply serial, and a method return from a second connection.
GDBus checks a reply's type itself, so it sends them as easily as anything."""
import os
from gi.repository import Gio, GLib

FLAGS = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION


def connect():
    return Gio.DBusConnection.new_for_address_sync(os.environ["BUS"], FLAGS)


service, other = connect(), connect()


def body(text):
    return GLib.Variant("(s)", (text,))


def ask(conn, sender, path, iface, method, params, inv):
    call = inv.get_message()
    serial = call.get_serial()
    signal = Gio.DBusMessage.new_signal("/forged", "com.example.Forged", "Answer")
    signal.set_destination(sender)
    signal.set_reply_serial(serial)
    signal.set_body(body("forged signal"))
    service.send_message(signal, Gio.DBusSendMessageFlags.NONE)
    posing = Gio.DBusMessage.new_method_call(sender, "/forged", "com.example.Forged", "Answer")
    posing.set_flags(Gio.DBusMessageFlags.NO_REPLY_EXPECTED)
    posing.set_reply_serial(serial)
    posing.set_body(body("forged call"))
    service.send_message(posing, Gio.DBusSendMessageFlags.NONE)
    forged = call.new_method_reply()
    forged.set_body(body("forged return"))
    other.send_message(forged, Gio.DBusSendMessageFlags.NONE)

    def answer():
        inv.return_value(body("true"))
        return False

    GLib.timeout_add(200, answer)


xml = '<node><interface name="com.example.Forged"><method name="Ask"><arg type="s" direction="out"/></method></interface></node>'
service.register_object("/forged", Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0], ask, None, None)
service.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                  GLib.Variant("(su)", ("com.example.Forged", 4)), None, 0, -1, None)
GLib.MainLoop().run()
