import re


SERVICE = "org.shadowblip.InputPlumber"
INTERFACE = "org.shadowblip.Input.DBusDevice"
TARGET = re.compile(r"/org/shadowblip/InputPlumber/devices/target/dbus[0-9]+\Z")
BUTTONS = {"ui_accept": "accept", "ui_back": "back", "ui_up": "up", "ui_down": "down",
           "ui_left": "left", "ui_right": "right"}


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
