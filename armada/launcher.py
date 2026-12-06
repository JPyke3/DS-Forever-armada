import argparse
from dataclasses import dataclass, replace
from enum import Enum, IntEnum
import fcntl
import os
import re
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from pathlib import Path
from zipfile import BadZipFile

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, GLib, Gtk, Pango

import addons
from dependencies import install_dependencies
from game_art import cached_art, prepare_art
from gaming_mode import bottom_display, bottom_environment, pause_bottom_shell
import keyring
from launch import Settings, game_at, launch_spec, launched_by_steam, runtime_at, wait_for_game_window
from loading_scene import LoadingScene
from login import LoginCredentials, LoginError, stage_login
from pad import desktop_gamepad, watch as watch_pad
from ui import install_theme, setup_monitors, text


APP_ID = "io.github.JPyke3.DSForeverArmada"
HERE = Path(__file__).resolve().parent
HOME = Path.home()
REGIONS = ("us", "eu", "kr", "tw")


class Step(IntEnum):
    FOLDER = 0
    BUILD = 1
    ART = 2
    RUNTIME = 3
    ADDONS = 4
    GAME = 5


CHECKS = ("Game folder", "Client build", "Game art", "ARM64 Proton", "Add-ons", "Start World of Warcraft")


class Operation(Enum):
    CHECK = "Checking WoW Forever"
    INSTALL = "Installing WoW Forever"
    UPDATE = "Updating WoW Forever"
    PLAY = "Preparing WoW Forever"


@dataclass(frozen=True)
class SetupRequest:
    root: Path
    operation: Operation
    play: bool = False
    missing_ok: bool = False


class UpdateRequired(RuntimeError):
    pass


def work_fraction(message):
    if percent := re.search(r"(\d+)\s*%", message):
        return min(1, int(percent[1]) / 100)
    if count := re.search(r"(\d+)\s*/\s*(\d+)", message):
        total = int(count[2])
        if total:
            return min(1, int(count[1]) / total)
    return None


def storage(variable, fallback):
    value = Path(os.environ.get(variable, fallback))
    return (value if value.is_absolute() else HOME / fallback) / "ds-forever-armada"


class Launcher(Gtk.Application):
    def __init__(self, options):
        super().__init__(application_id=APP_ID)
        self.options = options
        self.steam_launch = launched_by_steam(os.environ)
        self.data = storage("XDG_DATA_HOME", ".local/share")
        self.config = storage("XDG_CONFIG_HOME", ".config")
        self.state = storage("XDG_STATE_HOME", ".local/state")
        self.settings = self.config / "settings.json"
        self.saved_login_marker = self.config / "use-saved-login"
        self.window = None
        self.top = None
        self.checks = []
        self.stage = Step.FOLDER
        self.art_ready = False
        self.progress_amount = None
        self.chooser = None
        self.credentials = None
        self.login_skipped = False
        self.request = None
        self.saved_root = None
        self.art = None
        self.busy = False
        self.launching = False
        self.ready = False
        self.options_open = False
        self.message = ""
        self.cancelled = threading.Event()

    def do_activate(self):
        if self.window:
            if self.window.get_visible():
                self.window.present()
            return
        for directory in (self.data, self.config, self.state):
            directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        settings = Settings.read(self.settings)
        root = self.options.game_root or (settings.root if settings else self.data / "game")
        self.art = cached_art(root.expanduser())
        self.setup_windows()
        if settings:
            self.polestar.set_active(settings.polestar)
            self.smart_graphics.set_active(settings.smart_graphics)
            if not self.options.region and settings.region in REGIONS:
                self.region.set_selected(REGIONS.index(settings.region))
        self.present_setup()
        if self.options.update and not (settings or self.options.game_root):
            self.ask_folder("Choose an existing managed WoW Forever installation before updating.")
            return
        play = not self.options.choose and bool(
            self.options.game_root or self.options.download or self.options.update or (settings and self.steam_launch)
        )
        self.start(self.data / "game" if self.options.download else root, self.options.download,
                   update=self.options.update, play=play, missing_ok=not (settings or self.options.game_root))

    def present_setup(self):
        if self.top:
            self.top.fullscreen_on_monitor(self.displays[0])
            self.top.present()
            self.window.fullscreen_on_monitor(self.displays[1])
        else:
            self.window.fullscreen()
        self.window.present()
        self.window.set_focus_visible(True)

    def setup_monitor_pair(self, primary):
        if self.steam_launch and (socket := bottom_display(os.environ)):
            secondary = Gdk.Display.open(str(socket))
            if secondary is not None:
                upper = primary.get_monitors().get_item(0)
                lower = secondary.get_monitors().get_item(0)
                if upper is not None and lower is not None:
                    try:
                        pause_bottom_shell()
                    except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
                        print(f"Could not use the bottom screen for setup: {exc}", file=sys.stderr)
                    else:
                        return upper, lower
                secondary.close()
        return setup_monitors(primary)

    def apply_setup_theme(self):
        displays = {self.window.get_display()}
        if self.top:
            displays.add(self.top.get_display())
        for display in displays:
            install_theme(display, self.art)

    def setup_windows(self):
        self.window = Gtk.ApplicationWindow(application=self, title="DS Forever Armada", decorated=False)
        self.displays = self.setup_monitor_pair(self.window.get_display())
        if self.displays:
            self.window.set_display(self.displays[1].get_display())
        self.window.connect("close-request", self.close_requested)
        watch_pad(self.window, self.pad_pressed)
        self.window.add_css_class("ds-screen")
        self.window.add_css_class("ds-startup")
        self.scene = LoadingScene(self.art)
        page = Gtk.Overlay()
        page.set_child(self.scene.widget("bottom" if self.displays else "single"))
        self.window.set_child(page)
        main = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, halign=Gtk.Align.CENTER,
                       valign=Gtk.Align.END)
        for side in ("top", "bottom", "start", "end"):
            getattr(main, f"set_margin_{side}")(24)
        scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
        scroll.set_child(main)
        page.add_overlay(scroll)

        if self.displays:
            self.top = Gtk.ApplicationWindow(application=self, title="DS Forever startup checks", decorated=False)
            self.top.add_css_class("ds-screen")
            self.top.add_css_class("ds-startup")
            self.top.connect("close-request", self.close_requested)
            splash = Gtk.Overlay()
            splash.set_child(self.scene.widget("top"))
            self.top.set_child(splash)
            splash.add_overlay(self.build_checks(self.displays[0].get_geometry()))
            width = round(self.displays[1].get_geometry().width * 980 / 1240)
        else:
            main.append(self.build_checks())
            width = 580
        self.apply_setup_theme()

        self.card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        self.card.add_css_class("ds-panel")
        self.card.add_css_class("ds-setup-prompt")
        self.card.set_size_request(min(width, 700), -1)
        main.append(self.card)
        self.heading = text("Checking WoW Forever", "ds-heading", wrap=True, justify=Gtk.Justification.CENTER)
        self.card.append(self.heading)
        self.detail = text("", "ds-body", wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR,
                           max_width_chars=48, justify=Gtk.Justification.CENTER)
        self.card.append(self.detail)

        self.preferences = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)
        self.card.append(self.preferences)
        region_row = Gtk.Box(spacing=10, halign=Gtk.Align.CENTER)
        region_row.append(text("Game region", "ds-muted"))
        self.region = Gtk.DropDown.new_from_strings(["US", "EU", "Korea", "Taiwan"])
        if self.options.region:
            self.region.set_selected(REGIONS.index(self.options.region))
        region_row.append(self.region)
        self.preferences.append(region_row)
        self.polestar = Gtk.CheckButton(label="Install the Polestar quest guide", halign=Gtk.Align.CENTER)
        self.preferences.append(self.polestar)
        self.smart_graphics = Gtk.CheckButton(label="Install Forever Smart Graphics", halign=Gtk.Align.CENTER)
        self.preferences.append(self.smart_graphics)

        actions = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)
        self.card.append(actions)
        self.install = self.setup_choice("Install directly")
        self.install.connect("clicked", lambda _: self.start(self.data / "game", True))
        self.choose = self.setup_choice("Choose folder")
        self.choose.connect("clicked", self.choose_folder)
        self.login_button = self.setup_choice("Enter login")
        self.login_button.connect("clicked", self.configure_login)
        self.skip_login = self.setup_choice("Play without")
        self.skip_login.connect("clicked", self.use_game_login)
        self.update_button = self.setup_choice("Update")
        self.update_button.connect("clicked", self.update_game)
        self.retry = self.setup_choice("Try again")
        self.retry.connect("clicked", lambda _: self.begin(self.request))
        self.cancel = self.setup_choice("Cancel")
        self.cancel.connect("clicked", lambda _: self.close_requested(self.window))
        for button in (self.install, self.choose, self.login_button, self.skip_login, self.update_button, self.retry, self.cancel):
            button.set_visible(False)
            actions.append(button)
        self.actions = actions

        self.play_button = self.setup_choice("Play")
        self.play_button.add_css_class("ds-setup-play")
        self.play_button.set_halign(Gtk.Align.CENTER)
        self.play_button.set_visible(False)
        self.play_button.connect("clicked", lambda _: self.start(self.saved_root, play=True))
        main.append(self.play_button)
        self.menu = self.setup_choice("Menu")
        self.menu.add_css_class("ds-setup-menu")
        self.menu.set_halign(Gtk.Align.CENTER)
        self.menu.set_visible(False)
        self.menu.connect("clicked", self.show_menu)
        main.append(self.menu)
        self.status = text("Loading…", "ds-setup-status", "ds-body", width_chars=24,
                           wrap=True, max_width_chars=60, justify=Gtk.Justification.CENTER)
        main.append(self.status)
        self.render_status()
        timer = GLib.timeout_add(90, self.tick)
        self.connect("shutdown", lambda _app: GLib.source_remove(timer))

    def build_checks(self, geometry=None):
        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6,
                        halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        panel.add_css_class("ds-panel")
        panel.add_css_class("ds-setup-checks")
        panel.set_size_request(round(min(geometry.width * .86, geometry.height * 1000 / 1080)) if geometry else 580, -1)
        panel.append(text("World of Warcraft: Forever", "ds-title"))
        divider = Gtk.Separator()
        divider.add_css_class("ds-divider")
        panel.append(divider)
        for check in CHECKS:
            row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3)
            label = text(f"◆   {check}", "ds-check", "ds-body", xalign=0)
            row.append(label)
            self.checks.append((row, label))
            panel.append(row)
        self.progress_bar = Gtk.ProgressBar(visible=False, margin_start=35, margin_end=12)
        self.check_line = text("Loading…", "ds-setup-status", "ds-body", wrap=True,
                               max_width_chars=53, justify=Gtk.Justification.CENTER)
        panel.append(self.check_line)
        return panel

    def prompt(self, title, detail, buttons=(), *, preferences=False, play=False, menu=False, focus=None):
        self.card.set_visible(bool(title))
        self.heading.set_text(title)
        self.detail.set_text(detail)
        self.detail.set_visible(bool(detail))
        self.preferences.set_visible(preferences)
        for button in self.actions:
            button.set_visible(button in buttons)
        self.play_button.set_visible(play)
        self.menu.set_visible(menu)
        if focus is None:
            focus = buttons[0] if buttons else self.play_button if play else None
        if focus is not None:
            focus.grab_focus()
            self.window.set_focus_visible(True)

    def ask_folder(self, detail=""):
        self.reset_checks()
        self.prompt("Where is WoW Forever?", detail or
                    "Install it directly, or choose the folder with .build.info, Data, and the Windows ARM64 client.",
                    (self.install, self.choose), preferences=True)
        self.show("Waiting for the game folder")

    def show_ready(self):
        self.ready = True
        self.options_open = False
        self.show("Ready")
        if self.credentials is None and not self.login_skipped:
            self.prompt("Your Battle.net login", "Use your login once, or sign in directly in the game.",
                        (self.login_button, self.skip_login), menu=True)
        else:
            self.prompt("", "", play=True, menu=True)

    def use_game_login(self, _button):
        self.credentials = None
        self.login_skipped = True
        self.show_ready()

    def show_menu(self, _button):
        if self.options_open:
            self.show_ready()
            return
        self.options_open = True
        buttons = [self.choose, self.login_button]
        if (self.saved_root / ".ds-streamed").is_file():
            buttons.append(self.update_button)
        self.update_button.set_label("Update")
        self.prompt("Setup options", "", buttons, preferences=True, menu=True)

    def update_game(self, _button):
        self.start(self.saved_root, update=True)

    @staticmethod
    def setup_choice(title):
        button = Gtk.Button()
        button.add_css_class("ds-action")
        button.add_css_class("ds-setup-card")
        button.set_child(text(title, "ds-heading"))
        return button

    def pad_pressed(self, action):
        if action in ("up", "left", "down", "right"):
            direction = Gtk.DirectionType.TAB_BACKWARD if action in ("up", "left") else Gtk.DirectionType.TAB_FORWARD
            self.window.child_focus(direction)
            self.window.set_focus_visible(True)
        elif action == "accept" and (focused := self.window.get_focus()):
            focused.activate()
        elif action == "back":
            if self.busy and self.cancel.get_visible():
                self.close_requested(self.window)
            elif self.options_open and self.menu.get_visible():
                self.show_ready()

    def configure_login(self, _):
        prompt = Gtk.Dialog(title="Configure Login", transient_for=self.window, modal=True)
        prompt.add_css_class("ds-screen")
        prompt.add_button("Use game sign-in", Gtk.ResponseType.CANCEL).add_css_class("ds-action")
        prompt.add_button("Use once", Gtk.ResponseType.ACCEPT).add_css_class("ds-action")
        forget_response = 11
        if self.saved_login_marker.is_file():
            prompt.add_button("Forget saved login", forget_response).add_css_class("ds-action")
        prompt.set_default_response(Gtk.ResponseType.ACCEPT)
        form = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        form.add_css_class("ds-panel")
        prompt.get_content_area().append(form)
        form.append(text("Battle.net login", "ds-heading"))
        notice = text("Use this login once. The launcher writes a temporary login.txt beside the chosen client.",
                      "ds-muted", wrap=True, max_width_chars=50)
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

        def done(error):
            nonlocal busy
            busy = False
            if error:
                notice.set_label(error)
                for response in (Gtk.ResponseType.CANCEL, Gtk.ResponseType.ACCEPT, forget_response):
                    if prompt.get_widget_for_response(response):
                        prompt.set_response_sensitive(response, True)
            else:
                close_prompt(prompt)
                if self.ready:
                    self.show_ready()
            return GLib.SOURCE_REMOVE

        def forget_saved():
            try:
                keyring.forget()
                self.saved_login_marker.unlink(missing_ok=True)
            except LoginError as exc:
                GLib.idle_add(done, str(exc))
            except OSError:
                GLib.idle_add(done, "Could not clear the saved sign-in setting.")
            else:
                GLib.idle_add(done, None)

        def finish(dialog, response):
            nonlocal busy, forget_armed
            if busy:
                return
            if response == Gtk.ResponseType.ACCEPT:
                try:
                    self.credentials = LoginCredentials(email.get_text(), password.get_text())
                except LoginError as exc:
                    notice.set_label(str(exc))
                    return
                close_prompt(dialog)
                if self.ready:
                    self.show_ready()
                return
            elif response == forget_response:
                if not forget_armed:
                    forget_armed = True
                    notice.set_label("Press Forget saved login again to remove it from Armada’s password storage.")
                    return
            else:
                if response == Gtk.ResponseType.CANCEL:
                    self.credentials = None
                    self.login_skipped = True
                close_prompt(dialog)
                if self.ready and self.login_skipped:
                    self.show_ready()
                return
            self.credentials = None
            password.set_text("")
            email.set_text("")
            busy = True
            for choice in (Gtk.ResponseType.CANCEL, Gtk.ResponseType.ACCEPT, forget_response):
                if dialog.get_widget_for_response(choice):
                    dialog.set_response_sensitive(choice, False)
            notice.set_label("Opening Armada’s password storage…")
            threading.Thread(target=forget_saved, daemon=True).start()

        prompt.connect("response", finish)
        prompt.present()
        email.grab_focus()

    def reset_checks(self):
        self.art_ready = False
        self.set_stage(Step.FOLDER, working=False)

    def art_checked(self, pack):
        self.art_ready = pack is not None
        if pack != self.art:
            self.art = pack
            self.scene.set_art(pack)
            if pack:
                self.apply_setup_theme()
        return GLib.SOURCE_REMOVE

    def set_stage(self, step, *, failed=False, working=True):
        self.stage = step
        if parent := self.progress_bar.get_parent():
            parent.remove(self.progress_bar)
        for index, (row, label) in enumerate(self.checks):
            state, glyph = "waiting", "◆"
            title = CHECKS[index]
            if index < step and (index != Step.ART or self.art_ready):
                state, glyph = "done", "✓"
            elif index == Step.ART and index < step:
                title = "Game art (waiting for local files)"
            elif index == step:
                if failed:
                    state, glyph = "failed", "●"
                elif working:
                    state, glyph = "current", "◆"
                    row.append(self.progress_bar)
            label.set_css_classes(["ds-check", "ds-body", state])
            label.set_label(f"{glyph}   {title}")
        self.progress_bar.set_visible(working and not failed)
        self.progress_bar.set_fraction(0)
        self.progress_amount = None
        self.render_status()
        return GLib.SOURCE_REMOVE

    def launch_wait(self):
        self.launching = True
        self.prompt("", "")
        for row, _label in self.checks:
            row.hide()
        return self.show("Opening the game")

    def hide_setup(self):
        if self.top:
            self.top.hide()
        self.window.hide()
        return GLib.SOURCE_REMOVE

    def close_requested(self, _):
        if not self.busy:
            self.quit()
        elif not self.launching:
            self.cancelled.set()
            self.cancel.set_sensitive(False)
            self.show("Stopping setup. Downloaded data is kept for the next attempt.")
        return True

    def render_status(self):
        if not self.window.get_visible():
            return GLib.SOURCE_CONTINUE
        dots = "." * (1 + GLib.get_monotonic_time() // 500_000 % 3)
        line = f"{self.message or 'Loading'}{dots}" if self.launching or not self.message else self.message
        if self.check_line.get_text() != line:
            self.check_line.set_text(line)
            self.status.set_text(line)
        self.status.set_visible(self.top is not None and (not self.busy or self.launching))
        return GLib.SOURCE_CONTINUE

    def show(self, message):
        self.message = message
        self.render_status()
        return GLib.SOURCE_REMOVE

    def paint_progress(self, message):
        if self.cancelled.is_set():
            return GLib.SOURCE_REMOVE
        self.progress_amount = work_fraction(message)
        if self.progress_amount is not None:
            self.progress_bar.set_fraction(self.progress_amount)
        if not self.launching:
            self.detail.set_text(message)
            self.detail.show()
        return self.show(message)

    def progress(self, message):
        self.check_cancelled()
        print(message, flush=True)
        GLib.idle_add(self.paint_progress, message)

    def check_cancelled(self):
        if self.cancelled.is_set():
            raise InterruptedError("Setup cancelled.")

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

    def start(self, root, download=False, *, update=False, play=False, missing_ok=False):
        operation = (Operation.INSTALL if download else Operation.UPDATE if update else
                     Operation.PLAY if play else Operation.CHECK)
        self.begin(SetupRequest(root.expanduser(), operation, play, missing_ok))

    def begin(self, request):
        if self.busy:
            return
        self.request = request
        self.busy = True
        self.ready = False
        self.options_open = False
        self.art_ready = False
        self.cancelled.clear()
        self.cancel.set_sensitive(True)
        self.set_stage(Step.FOLDER)
        self.prompt(request.operation.value, "", (self.cancel,))
        self.show("")
        region = REGIONS[self.region.get_selected()]
        credentials = self.credentials if request.play else None
        settings = Settings(request.root, region, self.polestar.get_active(), self.smart_graphics.get_active())
        monitor_count = self.window.get_display().get_monitors().get_n_items()
        threading.Thread(target=self.run_setup, args=(request, settings, credentials, monitor_count),
                         daemon=True).start()

    def tick(self):
        if self.busy and self.window.get_visible() and self.progress_bar.get_visible() and self.progress_amount is None:
            self.progress_bar.pulse()
        return self.render_status()

    def prepare_game(self, game, settings, play):
        import client_install

        GLib.idle_add(self.set_stage, Step.ART)
        self.progress("Preparing the game’s local art…")
        stop_art = threading.Event()

        def art_cancelled():
            return stop_art.is_set() or self.cancelled.is_set()

        with ThreadPoolExecutor(max_workers=1) as pool:
            art = pool.submit(prepare_art, game.root, art_cancelled)
            try:
                GLib.idle_add(self.set_stage, Step.RUNTIME)
                self.progress("Checking Armada’s ARM64 Proton…")
                runtime = runtime_at(HOME)
                if play:
                    GLib.idle_add(self.set_stage, Step.ADDONS)
                    self.progress("Installing the DS Forever add-ons…")
                    addons.prepare(game.flavor, HERE / "assets", product=game.product, region=settings.region)
                    if game.product == "wowf":
                        try:
                            install_dependencies(game.flavor, settings.polestar, self.progress,
                                                 smart_graphics=settings.smart_graphics)
                        except InterruptedError:
                            raise
                        except (OSError, BadZipFile, ValueError, client_install.InstallError):
                            print("Optional add-ons could not be prepared. Continuing without them.", file=sys.stderr)
                pack = art.result()
            finally:
                stop_art.set()
        GLib.idle_add(self.art_checked, pack)
        return runtime, pack

    def run_setup(self, request, settings, credentials, monitor_count):
        game = None
        launched = False
        error = None
        try:
            with (self.state / "session.lock").open("a") as lock:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    raise RuntimeError("DS Forever is already running.") from None
                root = request.root.resolve()
                region = settings.region
                import client_install

                if request.operation is Operation.INSTALL:
                    client_install.install(root, region, self.progress, cancelled=self.cancelled)
                game = game_at(root)
                if game is None:
                    if request.missing_ok and request.operation is Operation.CHECK:
                        return
                    raise RuntimeError("Choose the folder that contains .build.info, Data, and the Windows ARM64 Forever client.")

                GLib.idle_add(self.set_stage, Step.BUILD)
                if request.operation is Operation.UPDATE:
                    client_install.update(root, region, self.progress, cancelled=self.cancelled)
                elif (root / ".ds-streamed").is_file() and request.operation is not Operation.INSTALL:
                    self.progress("Checking Blizzard’s WoW Forever build…")
                    try:
                        version = client_install.check_version(root)
                    except client_install.UpdateInterrupted:
                        raise UpdateRequired("An interrupted update needs to finish before you can play.") from None
                    except client_install.InstallError:
                        version = None
                    if version and version.update_available:
                        message = (f"WoW Forever {version.remote_version} is available."
                                   if version.local_version != version.remote_version else "Updated game files are available.")
                        raise UpdateRequired(message)

                runtime, pack = self.prepare_game(game, settings, request.play)
                self.check_cancelled()
                replace(settings, root=game.root).write(self.settings)
                if request.play:
                    launched = True
                    self.play_game(game, runtime, pack, credentials, monitor_count)
        except Exception as exc:
            error = exc
        finally:
            GLib.idle_add(self.finished, request, game, launched, error)

    def play_game(self, game, runtime, pack, credentials, monitor_count):
        prefix = self.data / "compatdata"
        command, env = launch_spec(runtime, game, prefix)
        bottom = bottom_display(env) if self.steam_launch else None
        GLib.idle_add(self.set_stage, Step.GAME)
        self.progress("Starting World of Warcraft with Armada’s Proton…")
        GLib.idle_add(self.launch_wait)
        companion_command = [sys.executable, str(HERE / "companion.py"), str(game.flavor), "--game-controls"]
        companion_env = os.environ.copy()
        if pack:
            companion_env["DSF_ART_DIR"] = str(pack)
        if bottom:
            companion_command.extend(["--display", "gaming-mode"])
            companion_env = bottom_environment(companion_env, bottom)
        companion = None
        show_companion = bool(bottom) or not self.steam_launch or monitor_count > 1
        gamepad = nullcontext() if self.steam_launch else desktop_gamepad()
        try:
            with (gamepad, stage_login(game.executable, credentials),
                  (self.state / "session.log").open("w", encoding="utf-8") as log):
                with subprocess.Popen(command, cwd=game.flavor, env=env, stdout=log, stderr=subprocess.STDOUT) as process:
                    if bottom or not show_companion or wait_for_game_window(process, game, prefix):
                        if show_companion and process.poll() is None:
                            companion = subprocess.Popen(
                                companion_command, env=companion_env, stdout=log, stderr=subprocess.STDOUT,
                            )
                        GLib.idle_add(self.hide_setup)
                    if result := process.wait():
                        raise RuntimeError(f"Proton exited with status {result}. See {self.state / 'session.log'}.")
        finally:
            if companion is not None and companion.poll() is None:
                companion.terminate()
                try:
                    companion.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    companion.kill()
                    companion.wait()

    def finished(self, request, game, launched, error):
        self.busy = False
        self.launching = False
        for row, _label in self.checks:
            row.show()
        if launched:
            self.credentials = None
        if self.cancelled.is_set() and not launched:
            self.quit()
        elif error is not None:
            message = str(error) or type(error).__name__
            print(message, file=sys.stderr, flush=True)
            self.set_stage(self.stage, failed=True)
            self.show("Setup needs attention")
            if isinstance(error, UpdateRequired):
                self.saved_root = game.root
                self.update_button.set_label("Update")
                self.prompt("The game needs an update", message, (self.update_button, self.choose))
            else:
                self.prompt("WoW Forever couldn’t start", message, (self.retry, self.choose))
            self.present_setup()
        elif game is None:
            self.ask_folder()
        elif launched and (self.steam_launch or self.options.game_root or self.options.download or self.options.update):
            self.quit()
        else:
            self.saved_root = game.root
            self.set_stage(Step.GAME if launched else Step.ADDONS, working=False)
            if launched:
                self.login_skipped = True
                self.present_setup()
            self.show_ready()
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
