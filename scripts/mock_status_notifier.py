"""A stand-in for a panel that hosts status icons, for scripts/portal-test.sh.

It owns the StatusNotifierWatcher, and 0.3 seconds after an item registers it reads the item, as
a panel does: its id and icon pixmaps (the first pixel of each must be an opaque red one, as
ARGB), and its menu with GetLayout (a menu of "Open", "Open at login" with a check mark, a
separator, "Recent" with "a.txt" in it, and "Quit"). If it finds all of that it activates the
item, then picks "Open" and "a.txt" in the menu, and picks nothing otherwise, so that the test
that waits for the picks fails.
"""
import dbus
import dbus.mainloop.glib
import dbus.service
from gi.repository import GLib

WATCHER = "org.kde.StatusNotifierWatcher"
ITEM = "org.kde.StatusNotifierItem"
MENU = "com.canonical.dbusmenu"
OPAQUE_RED = [255, 255, 0, 0]


def label(node):
    return str(node[1].get("label", ""))


def inspect(service):
    item = bus.get_object(service, "/StatusNotifierItem")
    props = dbus.Interface(item, dbus.PROPERTIES_IFACE)
    if props.Get(ITEM, "Id") != "com.example.CpuiTest":
        return
    pixmaps = props.Get(ITEM, "IconPixmap")
    if not pixmaps or any([int(b) for b in p[2][:4]] != OPAQUE_RED for p in pixmaps):
        return
    menu = dbus.Interface(bus.get_object(service, "/MenuBar"), MENU)
    revision, (root, _, children) = menu.GetLayout(0, -1, [])
    if revision < 2:
        return
    nodes = [(int(c[0]), c[1], c[2]) for c in children]
    if [str(n[1].get("label", n[1].get("type", ""))) for n in nodes] != [
        "Open",
        "Open at login",
        "separator",
        "Recent",
        "Quit",
    ]:
        return
    login, recent = nodes[1], nodes[3]
    if login[1].get("toggle-type") != "checkmark" or int(login[1].get("toggle-state")) != 1:
        return
    if recent[1].get("children-display") != "submenu" or label(recent[2][0]) != "a.txt":
        return
    dbus.Interface(item, ITEM).Activate(0, 0)
    menu.Event(nodes[0][0], "clicked", dbus.Int32(0), dbus.UInt32(0))
    menu.Event(int(recent[2][0][0]), "clicked", dbus.Int32(0), dbus.UInt32(0))


class Watcher(dbus.service.Object):
    @dbus.service.method(WATCHER, in_signature="s", out_signature="")
    def RegisterStatusNotifierItem(self, service):
        GLib.timeout_add(300, lambda: inspect(service) and False)


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName(WATCHER, bus)
watcher = Watcher(bus, "/StatusNotifierWatcher")
GLib.MainLoop().run()
