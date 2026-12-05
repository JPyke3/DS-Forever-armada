from contextlib import contextmanager
import os
import re


SERVICE = "org.shadowblip.InputPlumber"
INTERFACE = "org.shadowblip.Input.DBusDevice"
TARGET = re.compile(r"/org/shadowblip/InputPlumber/devices/target/dbus[0-9]+\Z")
BUTTONS = {"ui_accept": "accept", "ui_back": "back", "ui_up": "up", "ui_down": "down",
           "ui_left": "left", "ui_right": "right"}
COMPOSITE = "org.shadowblip.Input.CompositeDevice"
OUTPUT = "org.shadowblip.Input.Target"
MANAGER = "/org/shadowblip/InputPlumber"


def thor_targets(objects):
    devices = [(path, interfaces[COMPOSITE]) for path, interfaces in objects.items()
               if interfaces.get(COMPOSITE, {}).get("Name") == "AYN Thor"]
    if len(devices) != 1:
        return None
    path, device = devices[0]
    if device.get("InterceptMode") != 0:
        return None
    types = tuple(objects.get(target, {}).get(OUTPUT, {}).get("DeviceType")
                  for target in device.get("TargetDevices", ()))
    if not types or not all(isinstance(item, str) and item for item in types):
        return None
    return path, types


@contextmanager
def xbox_session(snapshot, change):
    current = thor_targets(snapshot())
    if current is None or current[1].count("deck-uhid") != 1 or "xb360" in current[1]:
        yield
        return
    path, before = current
    during = tuple("xb360" if target == "deck-uhid" else target for target in before)
    applied = change(path, during)
    try:
        yield
    finally:
        if applied and (live := thor_targets(snapshot())) is not None:
            if live[0] == path and sorted(live[1]) == sorted(during):
                change(path, before)


@contextmanager
def desktop_gamepad():
    if "KDE" not in os.environ.get("XDG_CURRENT_DESKTOP", "").split(":"):
        yield
        return
    from gi.repository import Gio, GLib

    try:
        bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
    except GLib.Error:
        yield
        return

    def snapshot():
        try:
            reply = bus.call_sync(SERVICE, MANAGER, "org.freedesktop.DBus.ObjectManager", "GetManagedObjects",
                                  None, None, Gio.DBusCallFlags.NONE, 1500, None)
            return reply.unpack()[0]
        except GLib.Error:
            return {}

    def change(path, targets):
        try:
            bus.call_sync(SERVICE, path, COMPOSITE, "SetTargetDevices", GLib.Variant("(as)", (targets,)),
                          None, Gio.DBusCallFlags.NONE, 2000, None)
            return True
        except GLib.Error:
            return False

    with xbox_session(snapshot, change):
        yield


def button_for(name, value):
    if isinstance(name, str) and type(value) in (float, int) and value == 1:
        return BUTTONS.get(name.removeprefix("DBus:"))
    return None


def watch(window, callback):
    from gi.repository import Gio, GLib

    try:
        bus = Gio.bus_get_sync(Gio.BusType.SYSTEM, None)
    except GLib.Error:
        return

    def received(_bus, _sender, path, _interface, _signal, payload):
        if window.is_active() and TARGET.fullmatch(path):
            direction = button_for(*payload.unpack())
            if direction:
                callback(direction)

    subscription = bus.signal_subscribe(SERVICE, INTERFACE, "InputEvent", None, None,
                                        Gio.DBusSignalFlags.NONE, received)
    app = window.get_application()

    def removed(_app, closed):
        if closed is window:
            bus.signal_unsubscribe(subscription)
            app.disconnect(handler)

    handler = app.connect("window-removed", removed)
