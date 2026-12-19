"""Exercise WebKitGTK on a private headless display with synthetic pages.

The fixtures never contact Battle.net. They cannot verify live CAPTCHA,
authenticator or provider behavior, Wine DPAPI, or game acceptance on a Thor.
"""

from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import monotonic
import unittest
from unittest.mock import Mock


class BrowserTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("cage") and shutil.which("dbus-run-session"),
                         "headless WebKit check needs Cage and dbus-run-session")
    def test_private_webkit_session(self):
        with TemporaryDirectory() as tmp:
            env = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", HOME=tmp, XDG_RUNTIME_DIR=tmp,
                       GTK_A11Y="none", GDK_BACKEND="wayland", GSK_RENDERER="cairo",
                       WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1")
            result = subprocess.run(
                ["dbus-run-session", "--", "cage", "--", "/usr/bin/python3", "-I", "-B",
                 __file__, "--fixture"], env=env, capture_output=True, timeout=45,
            )
            if result.stdout == b"Missing WebKitGTK\n":
                self.skipTest("install PyGObject and WebKitGTK 6.0 for the window check")
            self.assertEqual((result.returncode, result.stdout), (0, b"Passed\n"),
                             result.stderr.decode(errors="replace"))


def exercise_window():
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    try:
        from browser import Dialog, GLib, WebKit
    except (ImportError, ValueError):
        print("Missing WebKitGTK")
        return
    check = unittest.TestCase()
    for query, expected in (("ST=main", 0), ("ST=one&ST=two", 5)):
        dialog = Dialog()
        session = dialog.view.get_network_session()
        check.assertTrue(session.is_ephemeral())
        check.assertEqual(session.get_tls_errors_policy(), WebKit.TLSErrorsPolicy.FAIL)
        check.assertFalse(session.get_persistent_credential_storage_enabled())
        session.set_proxy_settings(WebKit.NetworkProxyMode.CUSTOM,
                                   WebKit.NetworkProxySettings.new("http://127.0.0.1:0"))
        game, bridge = Mock(), Mock()
        bridge.device.return_value = b"device"
        game.challenge.return_value = "https://test.battle.net/login"
        game.verify.return_value = b"game"
        bridge.launch.return_value = 0
        html = ('<iframe src="http://localhost:0/?ST=iframe"></iframe>'
                f'<meta http-equiv="refresh" content="1;url=http://localhost:0/?{query}">')
        dialog.view.load_uri = lambda url: dialog.view.load_html(html, url)
        check.assertEqual(dialog.run(game, bridge, monotonic() + 10), expected)
        if expected == 0:
            game.verify.assert_called_once_with(b"device", b"main")
            bridge.launch.assert_called_once_with(b"game")
        else:
            game.verify.assert_not_called()
            bridge.launch.assert_not_called()

    for expected in (2, 4, 6, 7):
        dialog = Dialog()
        game, bridge = Mock(), Mock()
        game.challenge.return_value = "https://test.battle.net/login"
        dialog.view.load_uri = lambda url: None
        if expected == 2:
            GLib.idle_add(dialog.cancel.emit, "clicked")
        elif expected == 4:
            game.challenge.side_effect = ConnectionError
        elif expected == 7:
            bridge.device.side_effect = ValueError
        check.assertEqual(dialog.run(game, bridge, monotonic() + 1), expected)
        bridge.launch.assert_not_called()
    print("Passed")


if __name__ == "__main__":
    if sys.argv[1:] == ["--fixture"]:
        exercise_window()
    else:
        unittest.main()
