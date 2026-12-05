import argparse
import fcntl
import os
import subprocess
import sys
import threading
from pathlib import Path

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk

import addons
from launch import Settings, game_at, launch_spec, runtime_at


APP_ID = "io.github.JPyke3.DSForeverArmada"
HERE = Path(__file__).resolve().parent
HOME = Path.home()
REGIONS = ("us", "eu", "kr", "tw")


def storage(variable, fallback):
    value = Path(os.environ.get(variable, fallback))
    return (value if value.is_absolute() else HOME / fallback) / "ds-forever-armada"


class Launcher(Gtk.Application):
    def __init__(self, options):
        super().__init__(application_id=APP_ID)
        self.options = options
        self.data = storage("XDG_DATA_HOME", ".local/share")
        self.config = storage("XDG_CONFIG_HOME", ".config")
        self.state = storage("XDG_STATE_HOME", ".local/state")
        self.settings = self.config / "settings.json"
        self.window = None
        self.chooser = None
        self.busy = False
        self.cancelled = threading.Event()

    def do_activate(self):
        if self.window:
            if not self.busy or self.window.get_visible():
                self.window.present()
            return
        for directory in (self.data, self.config, self.state):
            directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.window = Gtk.ApplicationWindow(application=self, title="DS Forever Armada", default_width=550)
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
        for side in ("top", "bottom", "start", "end"):
            getattr(box, f"set_margin_{side}")(24)
        self.window.set_child(box)
        title = Gtk.Label(label="DS Forever Armada", xalign=0)
        title.add_css_class("title-1")
        box.append(title)
        self.status = Gtk.Label(xalign=0, wrap=True, selectable=True)
        box.append(self.status)
        controls = Gtk.Box(spacing=10)
        box.append(controls)
        self.region = Gtk.DropDown.new_from_strings(list(REGIONS))
        if self.options.region:
            self.region.set_selected(REGIONS.index(self.options.region))
        controls.append(self.region)
        self.install = Gtk.Button(label="Download game")
        self.install.add_css_class("suggested-action")
        self.install.connect("clicked", lambda _: self.start(self.data / "game", True))
        controls.append(self.install)
        self.choose = Gtk.Button(label="Use existing folder")
        self.choose.connect("clicked", self.choose_folder)
        controls.append(self.choose)
        self.window.connect("close-request", self.close_requested)
        self.window.present()
        self.show("Download World of Warcraft: Forever from Blizzard, or choose your existing Windows client folder. Sign in to the game with your own Battle.net account.")
        if self.options.game_root:
            self.start(self.options.game_root, self.options.download)
        elif self.options.download:
            self.start(self.data / "game", True)
        elif not self.options.choose:
            settings = Settings.read(self.settings)
            if settings:
                if not self.options.region and settings.region in REGIONS:
                    self.region.set_selected(REGIONS.index(settings.region))
                self.start(settings.root, False)

    def close_requested(self, _):
        if not self.busy:
            return False
        self.cancelled.set()
        self.show("Stopping setup. Downloaded data is kept for the next attempt.")
        return True

    def show(self, message):
        self.status.set_text(message)
        return GLib.SOURCE_REMOVE

    def progress(self, message):
        if self.cancelled.is_set():
            raise InterruptedError("Setup cancelled.")
        print(message, flush=True)
        GLib.idle_add(self.show, message)

    def choose_folder(self, _):
        if self.chooser is None:
            self.chooser = Gtk.FileChooserNative.new("Select WoW Forever folder", self.window, Gtk.FileChooserAction.SELECT_FOLDER, "Use folder", "Cancel")
            self.chooser.connect("response", self.folder_chosen)
        self.chooser.show()

    def folder_chosen(self, chooser, response):
        if response == Gtk.ResponseType.ACCEPT and (file := chooser.get_file()) and (path := file.get_path()):
            self.start(Path(path), False)
        chooser.destroy()
        self.chooser = None

    def start(self, root, download):
        if self.busy:
            return
        self.busy = True
        self.cancelled.clear()
        self.install.set_sensitive(False)
        self.choose.set_sensitive(False)
        self.region.set_sensitive(False)
        self.show("Checking Armada’s Proton and the game files…")
        region = REGIONS[self.region.get_selected()]
        threading.Thread(target=self.play, args=(root, region, download), daemon=True).start()

    def play(self, root, region, download):
        companion = None
        error = None
        try:
            with (self.state / "session.lock").open("a") as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    raise RuntimeError("DS Forever is already running.") from None
                runtime = runtime_at(HOME)
                root = root.expanduser().resolve()
                if download:
                    import client_install

                    client_install.install(root, region, self.progress)
                game = game_at(root)
                if not game:
                    raise RuntimeError("Choose the folder that contains .build.info, Data, and the Windows ARM64 Forever client.")
                addons.prepare(game.flavor, HERE / "assets", product=game.product, region=region)
                Settings(game.root, region).write(self.settings)
                command, env = launch_spec(runtime, game, self.data / "compatdata")
                self.progress("Starting World of Warcraft with Armada’s Proton…")
                with (self.state / "session.log").open("w", encoding="utf-8") as log:
                    with subprocess.Popen(command, cwd=game.flavor, env=env, stdout=log, stderr=subprocess.STDOUT) as process:
                        companion = subprocess.Popen([sys.executable, str(HERE / "companion.py"), str(game.flavor)], stdout=log, stderr=subprocess.STDOUT)
                        GLib.idle_add(self.window.set_visible, False)
                        if result := process.wait():
                            raise RuntimeError(f"Proton exited with status {result}. See {self.state / 'session.log'}.")
        except Exception as exc:
            error = str(exc) or type(exc).__name__
        finally:
            if companion is not None and companion.poll() is None:
                companion.terminate()
                try:
                    companion.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    companion.kill()
                    companion.wait()
            GLib.idle_add(self.finished, error)

    def finished(self, error):
        self.busy = False
        if error is None or self.cancelled.is_set():
            self.quit()
        else:
            self.show(error)
            print(error, file=sys.stderr, flush=True)
            self.install.set_sensitive(True)
            self.choose.set_sensitive(True)
            self.region.set_sensitive(True)
            self.window.present()
        return GLib.SOURCE_REMOVE


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description="DS Forever for Armada Linux")
    parser.add_argument("--game-root", type=Path)
    parser.add_argument("--region", choices=REGIONS)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--download", action="store_true")
    action.add_argument("--choose", action="store_true")
    return Launcher(parser.parse_args()).run([sys.argv[0]])


if __name__ == "__main__":
    raise SystemExit(main())
