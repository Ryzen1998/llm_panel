"""Test only, private display: a stand-in for the desktop portal's settings, for themes-system.txt. It says
whether the desktop is dark or light as the last line of FILE says ("dark", "light", "none"), and tells when
that changes. Only on a private bus: it refuses the user's own.

usage: DBUS_SESSION_BUS_ADDRESS=<the private bus> scheme-portal.py FILE"""
import os, sys
import dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

if "/run/user/" in os.environ.get("DBUS_SESSION_BUS_ADDRESS", "/run/user/"):
    sys.exit("refusing: not a private bus")
NS, KEY, IFACE = "org.freedesktop.appearance", "color-scheme", "org.freedesktop.portal.Settings"
VALUES = {"none": 0, "dark": 1, "light": 2}


def asked():
    try:
        return VALUES.get(open(sys.argv[1]).read().split()[-1], 0)
    except (OSError, IndexError):
        return 0


class Settings(dbus.service.Object):
    now = asked()

    def value(self, ns, key):
        if (ns, key) != (NS, KEY):
            raise dbus.exceptions.DBusException("not here", name="org.freedesktop.portal.Error.NotFound")
        return dbus.UInt32(self.now, variant_level=1)

    @dbus.service.method(IFACE, in_signature="ss", out_signature="v")
    def ReadOne(self, ns, key):
        return self.value(ns, key)

    @dbus.service.method(IFACE, in_signature="ss", out_signature="v")
    def Read(self, ns, key):
        return dbus.UInt32(self.value(ns, key), variant_level=2)

    @dbus.service.method(IFACE, in_signature="as", out_signature="a{sa{sv}}")
    def ReadAll(self, _):
        return {NS: {KEY: dbus.UInt32(self.now, variant_level=1)}}

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, _, name):
        return dbus.UInt32(2, variant_level=1)

    @dbus.service.signal(IFACE, signature="ssv")
    def SettingChanged(self, ns, key, value):
        pass

    def look(self):
        to = asked()
        if to != self.now:
            self.now = to
            self.SettingChanged(NS, KEY, dbus.UInt32(to, variant_level=1))
            print("scheme", to, flush=True)
        return True


DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.freedesktop.portal.Desktop", bus, do_not_queue=True)
portal = Settings(bus, "/org/freedesktop/portal/desktop")
GLib.timeout_add(100, portal.look)
print("ready", flush=True)
GLib.MainLoop().run()
