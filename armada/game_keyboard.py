"""Standalone Plasma keyboard diagnostic. The companion uses ds_keyboard instead."""

import ctypes as C
from os import fsdecode
from pathlib import Path
import sys
from time import sleep


class KeyboardUnavailable(RuntimeError):
    pass


class _ClientMessage(C.Structure):
    _fields_ = [("type", C.c_int), ("serial", C.c_ulong), ("send_event", C.c_int),
                ("display", C.c_void_p), ("window", C.c_ulong), ("message_type", C.c_ulong),
                ("format", C.c_int), ("data", C.c_long * 5)]


class _Event(C.Union):
    _fields_ = [("client", _ClientMessage), ("padding", C.c_long * 24)]


def _game_executable(pid):
    try:
        command = bytearray()
        with (Path("/proc") / str(pid) / "cmdline").open("rb") as cmdline:
            for _ in range(4096):
                byte = cmdline.read(1)
                if byte == b"\0":
                    break
                if not byte:
                    return None
                command += byte
            else:
                return None
        if command[:3].lower() == b"z:\\":
            return Path(fsdecode(bytes(command[2:])).replace("\\", "/")).resolve()
    except (OSError, ValueError):
        return None
    return None


def activate_game(executables, on_focused):
    x = C.CDLL("libX11.so.6")

    def fn(name, result, *args):
        method = getattr(x, name)
        method.restype, method.argtypes = result, args
        return method

    ptr, integer, ulong = C.c_void_p, C.c_int, C.c_ulong
    opendisplay = fn("XOpenDisplay", ptr, C.c_char_p)
    close = fn("XCloseDisplay", integer, ptr)
    root_window = fn("XDefaultRootWindow", ulong, ptr)
    atom = fn("XInternAtom", ulong, ptr, C.c_char_p, integer)
    free = fn("XFree", integer, ptr)
    get = fn("XGetWindowProperty", integer, ptr, ulong, ulong, C.c_long, C.c_long, integer, ulong,
             C.POINTER(ulong), C.POINTER(integer), C.POINTER(ulong), C.POINTER(ulong), C.POINTER(ptr))
    send = fn("XSendEvent", integer, ptr, ulong, integer, C.c_long, C.POINTER(_Event))
    flush = fn("XFlush", integer, ptr)
    display = opendisplay(None)
    if not display:
        raise KeyboardUnavailable("WoW’s game window is not available on this display.")
    try:
        root = root_window(display)

        def values(window, prop, limit=1):
            actual, fmt, count, remaining, data = ulong(), integer(), ulong(), ulong(), ptr()
            try:
                result = get(display, window, atom(display, prop, 1), 0, limit, 0, 0, C.byref(actual),
                             C.byref(fmt), C.byref(count), C.byref(remaining), C.byref(data))
                if result == 0 and fmt.value == 32 and data and not remaining.value:
                    return C.cast(data, C.POINTER(ulong))[:count.value]
                return []
            finally:
                if data:
                    free(data)

        candidates = []
        for window in values(root, b"_NET_CLIENT_LIST", 512):
            pids = values(window, b"_NET_WM_PID")
            if (len(pids) == 1 and values(window, b"WM_STATE", 2)[:1] == [1]
                    and _game_executable(pids[0]) in executables):
                candidates.append((window, pids[0]))
        if len(candidates) != 1:
            raise KeyboardUnavailable("WoW does not have a unique visible window yet.")
        target, pid = candidates[0]

        if values(root, b"_NET_ACTIVE_WINDOW") != [target]:
            event = _Event()
            event.client = _ClientMessage(33, 0, 1, display, target, atom(display, b"_NET_ACTIVE_WINDOW", 0), 32)
            event.client.data[0] = 2
            if not send(display, root, 0, (1 << 19) | (1 << 20), C.byref(event)):
                raise KeyboardUnavailable("The window manager could not focus WoW.")
            flush(display)
            for _ in range(12):
                if values(root, b"_NET_ACTIVE_WINDOW") == [target]:
                    break
                sleep(.05)

        if (values(target, b"_NET_WM_PID") != [pid] or values(target, b"WM_STATE", 2)[:1] != [1]
                or values(root, b"_NET_ACTIVE_WINDOW") != [target]):
            raise KeyboardUnavailable("The window manager did not focus WoW.")
        on_focused()
    finally:
        close(display)


def show_keyboard(flavor):
    try:
        from gi.repository import Gio, GLib
    except ImportError:
        raise KeyboardUnavailable("Could not open Armada’s on-screen keyboard.") from None

    executables = {path.resolve() for path in flavor.iterdir()
                   if path.name.casefold() in ("wow-arm64.exe", "wowb-arm64.exe") and path.is_file()}
    if not executables:
        raise KeyboardUnavailable("WoW is not running from this folder.")
    try:
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        service, path, interface = "org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard"
        available = bus.call_sync(service, path, "org.freedesktop.DBus.Properties", "Get",
                                  GLib.Variant("(ss)", (interface, "available")),
                                  None, Gio.DBusCallFlags.NONE, 1500, None)
        if not available.unpack()[0]:
            raise KeyboardUnavailable("Armada’s on-screen keyboard is not available in this session.")

        def open_panel():
            # KWin forwards key events to focused clients without the Wayland text-input protocol.
            bus.call_sync(service, path, interface, "forceActivate", None, None, Gio.DBusCallFlags.NONE, 1500, None)

        activate_game(executables, open_panel)
    except (OSError, GLib.Error):
        raise KeyboardUnavailable("Could not open Armada’s on-screen keyboard.") from None


if __name__ == "__main__":
    try:
        show_keyboard(Path(sys.argv[1]).resolve())
    except KeyboardUnavailable as exc:
        raise SystemExit(str(exc)) from None
    except (OSError, AttributeError, IndexError):
        raise SystemExit("Could not open Armada’s on-screen keyboard.") from None
