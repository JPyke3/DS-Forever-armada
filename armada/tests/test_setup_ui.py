import argparse
from pathlib import Path
import os
import tempfile
import sys
import time
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))


@unittest.skipUnless(os.environ.get("DSF_GTK_SMOKE") == "1", "Needs a GTK compositor")
class SetupUiTest(unittest.TestCase):
    def test_install_and_choose_actions_use_the_same_setup_window(self):
        from gi.repository import GLib
        import launcher

        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            with patch.dict(os.environ, {key: directory for key in ("XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME")}):
                options = argparse.Namespace(region="eu", choose=True, download=False, update=False, game_root=None)
                app = launcher.Launcher(options)
            app.register()
            app.activate()
            self.addCleanup(app.window.destroy)
            if app.top:
                self.addCleanup(app.top.destroy)
            until = time.monotonic() + 5
            while app.busy and time.monotonic() < until:
                while GLib.MainContext.default().pending():
                    GLib.MainContext.default().iteration(False)
                time.sleep(.01)
            self.assertFalse(app.busy)
            self.assertTrue(app.window.get_visible())
            self.assertEqual(app.heading.get_text(), "Where is WoW Forever?")
            self.assertEqual(app.region.get_selected_item().get_string(), "EU")
            self.assertEqual(app.window.get_focus(), app.install)
            self.assertFalse(app.progress_bar.get_visible())
            with patch.object(app, "start") as start:
                app.install.emit("clicked")
                start.assert_called_once_with(home / "ds-forever-armada" / "game", True)
            app.saved_login_marker.parent.mkdir(parents=True, exist_ok=True)
            app.saved_login_marker.touch()
            app.configure_login(None)
            from gi.repository import Gtk
            dialog = next(window for window in Gtk.Window.list_toplevels() if isinstance(window, Gtk.Dialog)
                          and window.get_title() == "Configure Login")
            self.assertIsNone(dialog.get_widget_for_response(10))
            self.assertEqual(dialog.get_widget_for_response(11).get_label(), "Forget saved login")
            dialog.response(Gtk.ResponseType.CANCEL)
            self.assertIsNone(app.credentials)
            app.choose.emit("clicked")
            self.assertTrue(app.chooser.get_visible())
            app.chooser.emit("response", -6)
            self.assertIsNone(app.chooser)
            monitor_count = app.window.get_display().get_monitors().get_n_items()
            with patch("launcher.threading.Thread") as thread:
                app.start(home / "different-game", False)
            request = launcher.SetupRequest(home / "different-game", launcher.Operation.CHECK)
            self.assertEqual(thread.call_args.kwargs["args"], (request, "eu", None, False, monitor_count))


if __name__ == "__main__":
    unittest.main()
