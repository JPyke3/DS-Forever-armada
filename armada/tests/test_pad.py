import unittest

from armada.pad import button_for


class InputPlumberButtons(unittest.TestCase):
    def test_navigation_uses_button_down_only(self):
        self.assertEqual(button_for("ui_accept", 1.0), "accept")
        self.assertEqual(button_for("DBus:ui_down", 1.0), "down")
        self.assertIsNone(button_for("ui_accept", 0.0))
        self.assertIsNone(button_for("ui_accept", 0.5))
        self.assertIsNone(button_for("ui_accept", True))
        self.assertIsNone(button_for("ui_screenshot", 1.0))


if __name__ == "__main__":
    unittest.main()
