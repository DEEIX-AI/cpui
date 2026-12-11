"""A stand-in for the XDG desktop portal's Settings, FileChooser and GlobalShortcuts interfaces,
for scripts/portal-test.sh.

Settings reports a dark color scheme and subpixel text in BGR order with slight hinting, and
switches to light and grayscale 1.5 seconds after the first read. FileChooser chooses, in the
current folder asked for, a file named after the title, two with "multiple", and fails for the
title "fail"; saving is cancelled.

GlobalShortcuts makes sessions for the application "com.example.CpuiTest" that registered itself,
binds every shortcut but one with "f12" in its id, which it refuses,
and presses each shortcut it bound 0.2 seconds later. It never answers a bind with "f11" in an id, as a
user who leaves the desktop's question open. It ends a bind in failure when the preferred
trigger of "mod-shift-space" is not written as the shortcuts specification does.
"""
import urllib.parse

import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

INTERFACE = "org.freedesktop.portal.Settings"
APPEARANCE = ("org.freedesktop.appearance", "color-scheme")
GNOME = "org.gnome.desktop.interface"


class NotFound(dbus.DBusException):
    _dbus_error_name = "org.freedesktop.portal.Error.NotFound"


class Settings(dbus.service.Object):
    scheduled = False
    values = {
        APPEARANCE: dbus.UInt32(1),
        (GNOME, "font-antialiasing"): dbus.String("rgba"),
        (GNOME, "font-rgba-order"): dbus.String("bgr"),
        (GNOME, "font-hinting"): dbus.String("slight"),
    }

    @dbus.service.method(INTERFACE, in_signature="ss", out_signature="v")
    def Read(self, namespace, key):
        if not self.scheduled:
            self.scheduled = True
            GLib.timeout_add(1500, self.switch)
        value = self.values.get((namespace, key))
        if value is None:
            raise NotFound(f"{namespace} {key}")
        # The real portal wraps the value in a variant twice.
        return type(value)(value, variant_level=2)

    @dbus.service.signal(INTERFACE, signature="ssv")
    def SettingChanged(self, namespace, key, value):
        pass

    def switch(self):
        self.SettingChanged(*APPEARANCE, dbus.UInt32(2, variant_level=1))
        self.SettingChanged(GNOME, "font-antialiasing", dbus.String("grayscale", variant_level=1))
        return False


class FileChooser(dbus.service.Object):
    @dbus.service.method(
        "org.freedesktop.portal.FileChooser",
        in_signature="ssa{sv}",
        out_signature="o",
        sender_keyword="sender",
    )
    def OpenFile(self, parent, title, options, sender):
        folder = bytes(options["current_folder"]).rstrip(b"\0")
        names = [title, title + "2"] if options.get("multiple") else [title]
        uris = ["file://" + urllib.parse.quote(folder + b"/" + n.encode()) for n in names]
        if title == "fail":
            return self.answer(sender, options, 2, {})
        return self.answer(sender, options, 0, {"uris": dbus.Array(uris, signature="s")})

    @dbus.service.method(
        "org.freedesktop.portal.FileChooser",
        in_signature="ssa{sv}",
        out_signature="o",
        sender_keyword="sender",
    )
    def SaveFile(self, parent, title, options, sender):
        return self.answer(sender, options, 1, {})

    def answer(self, sender, options, code, results):
        token = options["handle_token"]
        path = f"/org/freedesktop/portal/desktop/request/{sender[1:].replace('.', '_')}/{token}"
        request = Request(bus, path)
        if code is not None:
            GLib.timeout_add(100, lambda: request.Response(code, results) and False)
        return dbus.ObjectPath(path)


SHORTCUTS = "org.freedesktop.portal.GlobalShortcuts"


class Session(dbus.service.Object):
    @dbus.service.method("org.freedesktop.portal.Session", in_signature="", out_signature="")
    def Close(self):
        self.remove_from_connection()


class Registry(dbus.service.Object):
    """Remembers which application a connection registered as."""

    apps = {}

    @dbus.service.method("org.freedesktop.host.portal.Registry", in_signature="sa{sv}", out_signature="", sender_keyword="sender")
    def Register(self, app_id, options, sender):
        Registry.apps[sender] = app_id


class NotAllowed(dbus.DBusException):
    _dbus_error_name = "org.freedesktop.portal.Error.NotAllowed"


class GlobalShortcuts(Registry):
    @dbus.service.method(dbus.PROPERTIES_IFACE, in_signature="ss", out_signature="v")
    def Get(self, interface, name):
        if (interface, name) == (SHORTCUTS, "version"):
            return dbus.UInt32(2, variant_level=1)
        raise NotFound(f"{interface} {name}")

    @dbus.service.method(SHORTCUTS, in_signature="a{sv}", out_signature="o", sender_keyword="sender")
    def CreateSession(self, options, sender):
        if Registry.apps.get(sender) != "com.example.CpuiTest":
            raise NotAllowed("An app id is required")
        token = options["session_handle_token"]
        path = f"/org/freedesktop/portal/desktop/session/{sender[1:].replace('.', '_')}/{token}"
        Session(bus, path)
        return self.answer(sender, options, 0, {"session_handle": path})

    @dbus.service.method(
        SHORTCUTS, in_signature="oa(sa{sv})sa{sv}", out_signature="o", sender_keyword="sender"
    )
    def BindShortcuts(self, session, shortcuts, parent, options, sender):
        if any("f11" in shortcut_id for shortcut_id, _ in shortcuts):
            return self.answer(sender, options, None, {})  # The user has not answered yet.
        bound = []
        for shortcut_id, details in shortcuts:
            if "f12" in shortcut_id:
                continue
            if shortcut_id == "mod-shift-space" and details["preferred_trigger"] != "CTRL+SHIFT+space":
                return self.answer(sender, options, 2, {})
            bound.append((shortcut_id, {"trigger_description": dbus.String("a key")}))
        results = {"shortcuts": dbus.Array(bound, signature="(sa{sv})")}
        for shortcut_id, _ in bound:
            GLib.timeout_add(200, lambda i=shortcut_id: self.Activated(session, i, 0, {}) and False)
        return self.answer(sender, options, 0, results)

    @dbus.service.signal(SHORTCUTS, signature="osta{sv}")
    def Activated(self, session, shortcut_id, timestamp, options):
        pass


class Request(dbus.service.Object):
    @dbus.service.signal("org.freedesktop.portal.Request", signature="ua{sv}")
    def Response(self, code, results):
        pass


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.freedesktop.portal.Desktop", bus)


class Portal(Settings, FileChooser, GlobalShortcuts):
    """All the interfaces on the one object."""


portal = Portal(bus, "/org/freedesktop/portal/desktop")
GLib.MainLoop().run()
