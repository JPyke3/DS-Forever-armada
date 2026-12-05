import argparse
import fcntl
import os
import subprocess
import sys
import threading
from pathlib import Path
from zipfile import BadZipFile

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk

import addons
from dependencies import install_dependencies
from game_art import cached_art, prepare_art
import keyring
from launch import Settings, game_at, launch_spec, runtime_at
from login import LoginCredentials, LoginError, stage_login
from pad import desktop_gamepad, watch as watch_pad
from ui import decorate, emblem, scene_layer, stacked_monitors, text


APP_ID = "io.github.JPyke3.DSForeverArmada"
HERE = Path(__file__).resolve().parent
HOME = Path.home()
REGIONS = ("us", "eu", "kr", "tw")
CHECKS = ("Armada Proton", "WoW Forever client", "Game art", "DS Forever add-ons", "Start World of Warcraft")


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
        self.saved_login_marker = self.config / "use-saved-login"
        self.skip_saved_login = False
        self.window = None
        self.top = None
        self.checks = []
        self.stage = -1
        self.chooser = None
        self.credentials = None
        self.pending_root = None
        self.saved_root = None
        self.art = None
        self.art_ready = False
        self.busy = False
        self.cancelled = threading.Event()

    def do_activate(self):
        if self.window:
            if not self.busy or self.window.get_visible():
                self.window.present()
            return
        for directory in (self.data, self.config, self.state):
            directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        settings = Settings.read(self.settings)
        root = self.options.game_root or (settings.root if settings else self.data / "game")
        self.art = cached_art(root.expanduser())
        display = self.setup_windows()
        if settings:
            self.polestar.set_active(settings.polestar)
        if display:
            self.top.fullscreen_on_monitor(display[0])
            self.top.present()
            self.window.fullscreen_on_monitor(display[1])
        self.window.present()
        self.install.grab_focus()
        self.window.set_focus_visible(True)
        self.show("Install the game from Blizzard, or choose the WoW Forever folder with .build.info and Data.")
        if self.options.game_root:
            self.start(self.options.game_root, self.options.download, update=self.options.update)
        elif self.options.download:
            self.start(self.data / "game", True)
        elif self.options.update and not settings:
            self.show("Choose an existing managed WoW Forever installation before updating.")
        elif settings:
            if not self.options.region and settings.region in REGIONS:
                self.region.set_selected(REGIONS.index(settings.region))
            if not self.options.choose:
                self.start(settings.root, False, update=self.options.update)
            else:
                self.add_play(settings.root)

    def setup_windows(self):
        self.window = Gtk.ApplicationWindow(application=self, title="DS Forever Armada", default_width=680, default_height=560)
        self.window.connect("close-request", self.close_requested)
        watch_pad(self.window, self.pad_pressed)
        decorate(self.window, self.art)
        display = stacked_monitors(self.window.get_display())
        page = Gtk.Overlay()
        self.window.set_child(page)
        if display:
            page.set_child(scene_layer(self.art))
        main = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, halign=Gtk.Align.CENTER,
                       valign=Gtk.Align.END if display else Gtk.Align.CENTER)
        for side in ("top", "bottom", "start", "end"):
            getattr(main, f"set_margin_{side}")(24)
        if display:
            page.add_overlay(main)
        else:
            page.set_child(main)
            main.append(emblem(96))
            main.append(text("DS Forever", "ds-title"))
        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        card.add_css_class("ds-panel")
        card.set_size_request(544, -1)
        main.append(card)
        self.heading = text("Where is WoW Forever?", "ds-heading")
        card.append(self.heading)
        self.status = text("", "ds-body", wrap=True, max_width_chars=49, justify=Gtk.Justification.CENTER)
        card.append(self.status)
        self.progress_bar = Gtk.ProgressBar(visible=False)
        card.append(self.progress_bar)
        region_row = Gtk.Box(spacing=10, halign=Gtk.Align.CENTER)
        region_row.append(text("Game region", "ds-muted"))
        self.region = Gtk.DropDown.new_from_strings(["US", "EU", "Korea", "Taiwan"])
        if self.options.region:
            self.region.set_selected(REGIONS.index(self.options.region))
        region_row.append(self.region)
        card.append(region_row)
        self.polestar = Gtk.CheckButton(label="Install the Polestar quest guide", halign=Gtk.Align.CENTER)
        card.append(self.polestar)
        controls = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9, homogeneous=True)
        card.append(controls)
        self.install = self.setup_choice("Install directly")
        self.install.connect("clicked", lambda _: self.start(self.data / "game", True))
        self.choose = self.setup_choice("Choose folder")
        self.choose.connect("clicked", self.choose_folder)
        self.controls = controls
        self.play_button = None
        self.update_button = Gtk.Button(label="Update and Play", halign=Gtk.Align.CENTER, visible=False)
        self.update_button.add_css_class("ds-action")
        self.update_button.connect("clicked", lambda _: self.start(self.saved_root, False, update=True))
        controls.append(self.install)
        controls.append(self.choose)
        self.login_button = Gtk.Button(label="Configure Login", halign=Gtk.Align.CENTER)
        self.login_button.add_css_class("ds-action")
        self.login_button.connect("clicked", self.configure_login)
        card.append(self.login_button)
        card.append(self.update_button)
        self.cancel = Gtk.Button(label="Cancel", halign=Gtk.Align.CENTER, visible=False)
        self.cancel.add_css_class("ds-action")
        self.cancel.connect("clicked", lambda _: self.close_requested(self.window))
        card.append(self.cancel)
        main.append(text("Sign in with your Battle.net account in the game.", "ds-muted"))
        if display:
            self.top = Gtk.ApplicationWindow(application=self, title="DS Forever startup checks", decorated=False)
            self.top.add_css_class("ds-screen")
            self.top.add_css_class("ds-scene")
            self.top.connect("close-request", self.close_requested)
            splash = Gtk.Overlay()
            splash.set_child(scene_layer(self.art))
            self.top.set_child(splash)
            panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
            panel.add_css_class("ds-panel")
            splash.add_overlay(panel)
            panel.append(text("Startup checks", "ds-title"))
            divider = Gtk.Separator()
            divider.add_css_class("ds-divider")
            panel.append(divider)
            for check in CHECKS:
                row = text(f"◇   {check}", "ds-check", "ds-body", xalign=0)
                self.checks.append(row)
                panel.append(row)
        return display

    @staticmethod
    def setup_choice(title):
        button = Gtk.Button()
        button.add_css_class("ds-action")
        button.add_css_class("ds-setup-card")
        button.set_child(text(title, "ds-heading"))
        return button

    def pad_pressed(self, action):
        if self.busy:
            if action == "back" and self.cancel.get_visible():
                self.close_requested(self.window)
            return
        if action in ("up", "left", "down", "right"):
            direction = Gtk.DirectionType.TAB_BACKWARD if action in ("up", "left") else Gtk.DirectionType.TAB_FORWARD
            self.window.child_focus(direction)
            self.window.set_focus_visible(True)
        elif action == "accept" and (focused := self.window.get_focus()):
            focused.activate()

    def add_play(self, root):
        self.saved_root = root
        if self.play_button is None:
            self.play_button = self.setup_choice("Play")
            self.play_button.connect("clicked", lambda _: self.start(self.saved_root, False))
            self.controls.prepend(self.play_button)
        self.update_button.set_visible((root / ".ds-streamed").is_file())
        self.play_button.grab_focus()
        self.heading.set_label("WoW Forever is installed")
        self.show("Play your configured game or choose another installation.")

    def configure_login(self, _):
        prompt = Gtk.Dialog(title="Configure Login", transient_for=self.window, modal=True)
        prompt.add_css_class("ds-screen")
        prompt.add_button("Use game sign-in", Gtk.ResponseType.CANCEL).add_css_class("ds-action")
        prompt.add_button("Use once", Gtk.ResponseType.ACCEPT).add_css_class("ds-action")
        remember_response, forget_response = 10, 11
        prompt.add_button("Remember login", remember_response).add_css_class("ds-action")
        if self.saved_login_marker.is_file():
            prompt.add_button("Forget saved login", forget_response).add_css_class("ds-action")
        prompt.set_default_response(Gtk.ResponseType.ACCEPT)
        form = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        form.add_css_class("ds-panel")
        prompt.get_content_area().append(form)
        form.append(text("Battle.net login", "ds-heading"))
        notice = text("Use this login once, or save it in Armada’s password storage for later launches.", "ds-muted", wrap=True, max_width_chars=50)
        form.append(notice)
        email = Gtk.Entry(placeholder_text="Battle.net email", input_purpose=Gtk.InputPurpose.EMAIL)
        form.append(email)
        password = Gtk.PasswordEntry(placeholder_text="Password", show_peek_icon=True)
        form.append(password)

        busy = False
        forget_armed = False

        def close_prompt(dialog):
            password.set_text("")
            email.set_text("")
            dialog.destroy()

        def done(saved, error):
            nonlocal busy
            busy = False
            if error:
                notice.set_label(error)
                for response in (Gtk.ResponseType.CANCEL, Gtk.ResponseType.ACCEPT, remember_response, forget_response):
                    if prompt.get_widget_for_response(response):
                        prompt.set_response_sensitive(response, True)
            else:
                self.skip_saved_login = not saved
                self.login_button.set_label("Saved login configured" if saved else "Configure Login")
                close_prompt(prompt)
            return GLib.SOURCE_REMOVE

        def store(picked):
            try:
                if picked is None:
                    keyring.forget()
                    self.saved_login_marker.unlink(missing_ok=True)
                else:
                    keyring.remember(picked)
                    self.saved_login_marker.touch(mode=0o600)
            except LoginError as exc:
                GLib.idle_add(done, False, str(exc))
            except OSError:
                GLib.idle_add(done, False, "Could not update the saved sign-in setting.")
            else:
                GLib.idle_add(done, picked is not None, None)

        def finish(dialog, response):
            nonlocal busy, forget_armed
            if busy:
                return
            if response in (Gtk.ResponseType.ACCEPT, remember_response):
                try:
                    picked = LoginCredentials(email.get_text(), password.get_text())
                except LoginError as exc:
                    notice.set_label(str(exc))
                    return
                if response == Gtk.ResponseType.ACCEPT:
                    self.credentials = picked
                    self.login_button.set_label("Login configured for next launch")
                    close_prompt(dialog)
                    return
            elif response == forget_response:
                if not forget_armed:
                    forget_armed = True
                    notice.set_label("Press Forget saved login again to remove it from Armada’s password storage.")
                    return
                picked = None
            else:
                if response == Gtk.ResponseType.CANCEL:
                    self.credentials = None
                    self.skip_saved_login = True
                    self.login_button.set_label("Configure Login")
                close_prompt(dialog)
                return
            self.credentials = None
            password.set_text("")
            email.set_text("")
            busy = True
            for choice in (Gtk.ResponseType.CANCEL, Gtk.ResponseType.ACCEPT, remember_response, forget_response):
                if dialog.get_widget_for_response(choice):
                    dialog.set_response_sensitive(choice, False)
            notice.set_label("Opening Armada’s password storage…")
            threading.Thread(target=store, args=(picked,), daemon=True).start()

        prompt.connect("response", finish)
        prompt.present()
        email.grab_focus()

    def art_checked(self, ready):
        self.art_ready = ready
        return self.set_stage(3)

    def set_stage(self, step, failed=False):
        self.stage = step
        for index, label in enumerate(self.checks):
            state, glyph = ("done", "✓") if index < step else ("current", "◆") if index == step else ("waiting", "◇")
            title = CHECKS[index]
            if index == 2 and step > 2 and not self.art_ready:
                state, glyph = "waiting", "◇"
                title = "Game art (not cached)"
            if failed and index == step:
                state, glyph = "failed", "×"
            label.set_css_classes(["ds-check", "ds-body", state])
            label.set_label(f"{glyph}   {title}")
        if step >= 0:
            self.progress_bar.set_fraction(step / len(CHECKS))
        return GLib.SOURCE_REMOVE

    def hide_setup(self):
        if self.top:
            self.top.set_visible(False)
        self.window.set_visible(False)
        return GLib.SOURCE_REMOVE

    def close_requested(self, _):
        if not self.busy:
            self.quit()
            return True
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

    def start(self, root, download, *, update=False):
        if self.busy:
            return
        self.busy = True
        self.pending_root = root.expanduser()
        self.cancelled.clear()
        self.install.set_sensitive(False)
        self.choose.set_sensitive(False)
        self.region.set_sensitive(False)
        self.login_button.set_sensitive(False)
        self.update_button.set_sensitive(False)
        self.polestar.set_sensitive(False)
        if self.play_button:
            self.play_button.set_sensitive(False)
        self.cancel.set_visible(True)
        self.heading.set_label("Preparing WoW Forever")
        self.progress_bar.set_visible(True)
        self.set_stage(0)
        self.show("Checking Armada’s Proton and the game files…")
        region = REGIONS[self.region.get_selected()]
        credentials, self.credentials = self.credentials, None
        self.login_button.set_label("Configure Login")
        use_saved = not self.skip_saved_login and self.saved_login_marker.is_file()
        threading.Thread(target=self.play, args=(root, region, download, update, credentials, self.polestar.get_active(), use_saved), daemon=True).start()

    def play(self, root, region, download, update, credentials, polestar, use_saved):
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
                GLib.idle_add(self.set_stage, 1)
                import client_install

                if download:
                    client_install.install(root, region, self.progress)
                elif update:
                    client_install.update(root, region, self.progress)
                elif (root / ".ds-streamed").is_file():
                    self.progress("Checking Blizzard’s WoW Forever build…")
                    try:
                        version = client_install.check_version(root)
                    except client_install.UpdateInterrupted:
                        raise RuntimeError("An interrupted update needs to finish. Choose Update and Play.") from None
                    except client_install.InstallError:
                        version = None
                    if version and version.update_available and version.local_version != version.remote_version:
                        raise RuntimeError(f"WoW Forever {version.remote_version} is available. Choose Update and Play.")
                game = game_at(root)
                if not game:
                    raise RuntimeError("Choose the folder that contains .build.info, Data, and the Windows ARM64 Forever client.")
                GLib.idle_add(self.set_stage, 2)
                self.progress("Preparing the game’s local art…")
                pack = prepare_art(game.root)
                GLib.idle_add(self.art_checked, pack is not None)
                self.progress("Installing the DS Forever add-ons…")
                addons.prepare(game.flavor, HERE / "assets", product=game.product, region=region)
                if game.product == "wowf":
                    try:
                        install_dependencies(game.flavor, polestar, self.progress)
                    except InterruptedError:
                        raise
                    except (OSError, BadZipFile, ValueError, client_install.InstallError):
                        print("Optional add-ons could not be prepared. Continuing without them.", file=sys.stderr)
                Settings(game.root, region, polestar).write(self.settings)
                command, env = launch_spec(runtime, game, self.data / "compatdata")
                if use_saved and credentials is None:
                    self.progress("Reading the saved login from Armada’s password storage…")
                    try:
                        credentials = keyring.lookup()
                    except LoginError as exc:
                        print(str(exc), file=sys.stderr, flush=True)
                GLib.idle_add(self.set_stage, 4)
                self.progress("Starting World of Warcraft with Armada’s Proton…")
                companion_env = os.environ.copy()
                if pack:
                    companion_env["DSF_ART_DIR"] = str(pack)
                with (desktop_gamepad(), stage_login(game.executable, credentials),
                      (self.state / "session.log").open("w", encoding="utf-8") as log):
                    credentials = None
                    with subprocess.Popen(command, cwd=game.flavor, env=env, stdout=log, stderr=subprocess.STDOUT) as process:
                        companion = subprocess.Popen(
                            [sys.executable, str(HERE / "companion.py"), str(game.flavor), "--game-controls"],
                            env=companion_env, stdout=log, stderr=subprocess.STDOUT,
                        )
                        GLib.idle_add(self.hide_setup)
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
            if self.pending_root and (self.pending_root / ".ds-streamed").is_file():
                self.add_play(self.pending_root)
            self.show(error)
            print(error, file=sys.stderr, flush=True)
            self.install.set_sensitive(True)
            self.choose.set_sensitive(True)
            self.region.set_sensitive(True)
            self.login_button.set_sensitive(True)
            self.update_button.set_sensitive(True)
            self.polestar.set_sensitive(True)
            if self.play_button:
                self.play_button.set_sensitive(True)
            self.cancel.set_visible(False)
            self.heading.set_label("WoW Forever couldn’t start")
            self.set_stage(self.stage, True)
            if self.top:
                self.top.present()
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
    action.add_argument("--update", action="store_true")
    return Launcher(parser.parse_args()).run([sys.argv[0]])


if __name__ == "__main__":
    raise SystemExit(main())
