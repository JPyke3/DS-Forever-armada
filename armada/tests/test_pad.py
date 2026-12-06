import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from armada.pad import COMPOSITE, OUTPUT, button_for, steam_face_swap, xbox_session


class InputPlumberButtons(unittest.TestCase):
    def test_navigation_uses_button_down_only(self):
        self.assertEqual(button_for("ui_accept", 1.0), "accept")
        self.assertEqual(button_for("DBus:ui_down", 1.0), "down")
        self.assertIsNone(button_for("ui_accept", 0.0))
        self.assertIsNone(button_for("ui_accept", 0.5))
        self.assertIsNone(button_for("ui_accept", True))
        self.assertIsNone(button_for("ui_screenshot", 1.0))


class SteamFaceLayout(unittest.TestCase):
    def test_uses_the_launch_accounts_primary_controller_preference(self):
        with TemporaryDirectory() as tmp:
            steam = Path(tmp)
            config = steam / "config"
            config.mkdir()
            info = config / "virtualgamepadinfo.txt"
            info.write_text("[slot 0]\nVID=0x28de\nPID=0x12f0\n"
                            "[slot 1]\nVID=0x045e\nPID=0x028e\n")
            (config / "loginusers.vdf").write_text(
                '"users"\n{\n "76561197960265729"\n {\n "AccountName" "other"\n }\n'
                ' "76561197960265730"\n {\n "AccountName" "player"\n }\n}\n'
            )
            configs = steam / "steamapps/common/Steam Controller Configs"
            for account in ("1", "2"):
                (configs / account / "config").mkdir(parents=True)
            other = configs / "1/config/preferences_28de-12f0-1.vdf"
            secondary = configs / "2/config/preferences_45e-28e-2.vdf"
            active = configs / "2/config/preferences_28de-12f0-2.vdf"
            for preference in (other, secondary):
                preference.write_text('"reverse_button_diamond_layout_v2" "1"\n')
            env = {"SteamVirtualGamepadInfo": str(info), "SteamAppUser": "player",
                   "SDL_GAMECONTROLLER_USE_BUTTON_LABELS": "1"}
            with patch.dict(os.environ, env, clear=True):
                active.write_text('"reverse_button_diamond_layout_v2" "0"\n')
                self.assertIsNone(steam_face_swap())
                with patch.dict(os.environ, {"SteamClientLaunch": "1"}):
                    self.assertIs(steam_face_swap(), False)
                    active.write_text('"reverse_button_diamond_layout_v2" "1"\n')
                    self.assertIs(steam_face_swap(), True)
                    active.write_text('"reverse_button_diamond_layout_v2" "-1"\n')
                    self.assertIsNone(steam_face_swap())
                    active.unlink()
                    self.assertIsNone(steam_face_swap())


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
