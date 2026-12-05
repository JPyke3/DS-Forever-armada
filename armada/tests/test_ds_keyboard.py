import sys
import unittest
from pathlib import Path
from time import monotonic, sleep

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


class DSKeyboardTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        try:
            from ds_keyboard import DSKeyboard
            from gi.repository import Gdk, GLib, Gtk
        except (ImportError, ValueError) as exc:
            raise unittest.SkipTest("Needs GTK 4 and PyGObject") from exc
        if not Gtk.init_check() or Gdk.Display.get_default() is None:
            raise unittest.SkipTest("Needs a GTK display")
        cls.keyboard = DSKeyboard
        cls.gtk = Gtk
        cls.context = GLib.MainContext.default()

    def setUp(self):
        self.events = []
        self.widget = self.keyboard(
            lambda text: self.events.append(("text", text)),
            lambda action: self.events.append(("action", action)),
            lambda: self.events.append(("close",)),
        )

    def show(self, width, height):
        window = self.gtk.Window(default_width=width, default_height=height, decorated=False, child=self.widget)
        self.addCleanup(window.destroy)
        window.present()
        deadline = monotonic() + 3
        while self.widget.get_width() == 0 and monotonic() < deadline:
            while self.context.pending():
                self.context.iteration(False)
            sleep(0.005)
        self.assertEqual((self.widget.get_width(), self.widget.get_height()), (width, height))
        self.drag = next(c for c in self.widget.observe_controllers() if isinstance(c, self.gtk.GestureDrag))

    def tap(self, x, y):
        self.drag.emit("drag-begin", x, y)
        self.drag.emit("drag-end", 0., 0.)

    def pad(self, *buttons):
        for button in buttons:
            self.assertTrue(self.widget.press(button))

    def test_controller_cursor_wraps_and_uses_nearest_column(self):
        self.pad("PAD1", "PADDLEFT", "PAD1", "PADDRIGHT", "PADDUP", "PAD1", "PADDUP", "PAD1")
        self.assertEqual(self.events, [("text", c) for c in "alq1"])
        self.assertFalse(self.widget.press("PADLSHOULDER"))

    def test_shift_latches_once_and_lock_toggles(self):
        self.pad("PADRTRIGGER", "PAD4", "PAD1", "PAD1", "PADRTRIGGER", "PADRTRIGGER", "PAD1",
                 "PADDRIGHT", "PAD1", "PADRTRIGGER", "PAD1")
        self.assertEqual(self.events, [("text", c) for c in " AaASs"])

    def test_edit_keys_and_close_do_not_depend_on_a_local_text_field(self):
        self.pad("PADLTRIGGER", "PAD3", "PADFORWARD", "PAD2")
        self.assertEqual(self.events, [("action", "backspace"), ("action", "tab"), ("action", "enter"), ("close",)])

    def test_touch_types_on_release_and_follows_the_finger(self):
        self.show(620, 540)
        self.drag.emit("drag-begin", 41., 270.)
        self.drag.emit("drag-update", 56., 0.)
        self.assertEqual(self.events, [])
        self.drag.emit("drag-end", 56., 0.)
        self.pad("PAD1")
        self.drag.emit("drag-begin", 41., 270.)
        self.drag.emit("cancel", None)
        self.drag.emit("drag-end", 0., 0.)
        self.tap(9., 270.)
        self.assertEqual(self.events, [("text", "w"), ("text", "w")])

    def test_scaled_symbols_page_keeps_punctuation_and_bottom_actions(self):
        self.show(830, 720)
        # At this viewport the reference height scales to two thirds.
        self.tap(75., 665.)  # ?123
        self.tap(133., 360.)  # @
        self.tap(682., 555.)  # |
        self.tap(205., 665.)  # Tab
        self.tap(752., 665.)  # Enter
        self.tap(752., 555.)  # Backspace
        self.tap(75., 665.)  # abc
        self.tap(90., 458.)  # a
        self.tap(747., 38.)  # Close
        self.assertEqual(self.events, [("text", "@"), ("text", "|"), ("action", "tab"),
                                       ("action", "enter"), ("action", "backspace"), ("text", "a"), ("close",)])


if __name__ == "__main__":
    unittest.main()
