#!/usr/bin/python3
"""Calls a system service from a socket labelled with another SELinux context:
The context is written to /proc/thread-self/attr/sockcreate before the socket
is made, so the bus judges the connection as that domain. The messages are
built and read by GLib; the socket is this program's own.
usage: asker.py CONTEXT DESTINATION PATH INTERFACE.MEMBER"""
import os, socket, sys
from gi.repository import Gio

ctx, dest, path, method = sys.argv[1:5]
iface, member = method.rsplit(".", 1)
with open("/proc/thread-self/attr/sockcreate", "w") as f:
    f.write(ctx)
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
with open("/proc/thread-self/attr/sockcreate", "w") as f:
    f.write("")
s.connect("/run/dbus/system_bus_socket")
s.sendall(b"\0AUTH EXTERNAL " + str(os.getuid()).encode().hex().encode() + b"\r\n")
if not s.recv(256).startswith(b"OK"):
    sys.exit("authentication refused")
s.sendall(b"BEGIN\r\n")
buf = b""
def read_message():
    global buf
    while True:
        if len(buf) >= 16:
            need = Gio.DBusMessage.bytes_needed(buf[:16])
            if need and len(buf) >= need:
                m = Gio.DBusMessage.new_from_blob(buf[:need], Gio.DBusCapabilityFlags.NONE)
                buf = buf[need:]
                return m
        chunk = s.recv(65536)
        if not chunk:
            sys.exit("the bus closed the connection")
        buf += chunk
hello = Gio.DBusMessage.new_method_call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "Hello")
hello.set_serial(1)
s.sendall(hello.to_blob(Gio.DBusCapabilityFlags.NONE))
while True:
    m = read_message()
    if m.get_reply_serial() == 1:
        print("connected as", m.get_body().unpack()[0], "with the socket labelled", ctx)
        break
call = Gio.DBusMessage.new_method_call(dest, path, iface, member)
call.set_serial(2)
s.sendall(call.to_blob(Gio.DBusCapabilityFlags.NONE))
while True:
    m = read_message()
    if m.get_reply_serial() == 2:
        if m.get_message_type() == Gio.DBusMessageType.ERROR:
            print("answered with", m.get_error_name() + ":", m.get_body().unpack()[0] if m.get_body() else "")
        else:
            print("answered with a reply")
        break
