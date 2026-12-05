import unittest

from armada.pad import COMPOSITE, OUTPUT, button_for, xbox_session


class InputPlumberButtons(unittest.TestCase):
    def test_navigation_uses_button_down_only(self):
        self.assertEqual(button_for("ui_accept", 1.0), "accept")
        self.assertEqual(button_for("DBus:ui_down", 1.0), "down")
        self.assertIsNone(button_for("ui_accept", 0.0))
        self.assertIsNone(button_for("ui_accept", 0.5))
        self.assertIsNone(button_for("ui_accept", True))
        self.assertIsNone(button_for("ui_screenshot", 1.0))


class DesktopGamepad(unittest.TestCase):
    def setUp(self):
        self.targets = ("keyboard", "deck-uhid", "mouse")
        self.changed = []
        self.intercept = 0

    def snapshot(self):
        targets = {f"/target/{index}": {OUTPUT: {"DeviceType": target}}
                   for index, target in enumerate(self.targets)}
        return {**targets, "/thor": {COMPOSITE: {"Name": "AYN Thor", "InterceptMode": self.intercept,
                                                 "TargetDevices": list(targets)}}}

    def switch(self, path, targets):
        self.assertEqual(path, "/thor")
        self.targets = targets
        self.changed.append(targets)
        return True

    def test_xinput_session_preserves_keyboard_and_mouse_and_restores_after_failure(self):
        original = self.targets
        with self.assertRaises(ValueError), xbox_session(self.snapshot, self.switch):
            self.assertEqual(self.targets, ("keyboard", "xb360", "mouse"))
            raise ValueError("launch stopped")
        self.assertEqual(self.targets, original)

    def test_does_not_overwrite_a_change_made_during_play(self):
        with xbox_session(self.snapshot, self.switch):
            self.targets = ("keyboard", "mouse", "ds5")
        self.assertEqual(self.targets, ("keyboard", "mouse", "ds5"))
        self.assertEqual(len(self.changed), 1)

    def test_does_not_change_intercepted_input(self):
        self.intercept = 1
        with xbox_session(self.snapshot, self.switch):
            self.assertFalse(self.changed)
        self.assertFalse(self.changed)


if __name__ == "__main__":
    unittest.main()
