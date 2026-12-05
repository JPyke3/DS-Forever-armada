import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import game_keyboard


class GameKeyboardTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.flavor = Path(directory.name)
        self.executable = self.flavor / "Wow-ARM64.exe"
        self.executable.touch()
        self.available = True
        self.activations = []
        self.session_bus = SimpleNamespace(call_sync=self.call_kwin)
        gio = SimpleNamespace(bus_get_sync=lambda *_: self.session_bus, BusType=SimpleNamespace(SESSION=1),
                              DBusCallFlags=SimpleNamespace(NONE=0))
        glib = SimpleNamespace(Variant=lambda signature, value: value, Error=type("DBusError", (Exception,), {}))
        repository = SimpleNamespace(Gio=gio, GLib=glib)
        self.enterContext(patch.dict(sys.modules, {"gi.repository": repository}))
        self.focus = self.enterContext(patch.object(game_keyboard, "activate_game", side_effect=self.focus_game))
        self.focused = False

    def focus_game(self, executables, on_focused):
        self.assertEqual(executables, {self.executable.resolve()})
        self.focused = True
        on_focused()

    def call_kwin(self, service, path, interface, method, args, *_):
        self.assertEqual((service, path), ("org.kde.KWin", "/VirtualKeyboard"))
        if method == "Get":
            self.assertEqual(interface, "org.freedesktop.DBus.Properties")
            client_interface, prop = args
            self.assertEqual(client_interface, "org.kde.kwin.VirtualKeyboard")
            value = {"available": self.available, "activeClientSupportsTextInput": False}[prop]
            return SimpleNamespace(unpack=lambda: (value,))
        self.assertEqual((interface, method), ("org.kde.kwin.VirtualKeyboard", "forceActivate"))
        self.assertTrue(self.focused)
        self.activations.append(args)

    def test_opens_kwin_keyboard_for_game_without_wayland_text_input(self):
        game_keyboard.show_keyboard(self.flavor)
        self.assertEqual(self.activations, [None])

    def test_unavailable_keyboard_does_not_change_focus(self):
        self.available = False
        with self.assertRaises(game_keyboard.KeyboardUnavailable):
            game_keyboard.show_keyboard(self.flavor)
        self.assertFalse(self.focused)
        self.assertEqual(self.activations, [])

    def test_failed_focus_does_not_open_keyboard(self):
        self.focus.side_effect = game_keyboard.KeyboardUnavailable
        with self.assertRaises(game_keyboard.KeyboardUnavailable):
            game_keyboard.show_keyboard(self.flavor)
        self.assertEqual(self.activations, [])
