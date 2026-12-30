import dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
from pathlib import Path

DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
interface = "org.kde.StatusNotifierWatcher"
name = dbus.service.BusName(interface, bus)
class Host(dbus.service.Object):
    @dbus.service.method(interface, in_signature="s", out_signature="", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, service, sender=None):
        Path("evidence/tray-service").write_text(str(sender if service.startswith("/") else service))

    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, iface, prop):
        if prop == "IsStatusNotifierHostRegistered":
            return dbus.Boolean(True)
        raise dbus.DBusException("Unsupported property")

host = Host(bus, "/StatusNotifierWatcher")
GLib.MainLoop().run()
