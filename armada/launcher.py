import argparse
from dataclasses import dataclass, replace
from enum import Enum, IntEnum
import fcntl
import math
import os
import re
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
from pathlib import Path
from zipfile import BadZipFile

import cairo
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


CHECKS = {
    Step.FOLDER: "Game folder",
    Step.ART: "Game art",
    Step.ADDONS: "Add-ons",
    Step.BUILD: "Client build",
    Step.RUNTIME: "ARM64 Proton",
    Step.GAME: "Start World of Warcraft",
}


class MenuPage(Enum):
    OPTIONS = "Menu"
    GRAPHICS = "Graphics"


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
        self.focus_indicator = None
        self.checks = {}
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
        self.menu_page = None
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
        shell = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=24)
        shell.add_css_class("launcher-shell")
        page.add_overlay(shell)

        # The footer stays visible while the checks or controls scroll on small displays.
        scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, vexpand=True)
        shell.append(scroll)
        if self.displays:
            self.top = Gtk.ApplicationWindow(application=self, title="DS Forever startup checks", decorated=False)
            self.top.add_css_class("ds-screen")
            self.top.add_css_class("ds-startup")
            self.top.connect("close-request", self.close_requested)
            splash = Gtk.Overlay()
            splash.set_child(self.scene.widget("top"))
            self.top.set_child(splash)
            upper = self.displays[0].get_geometry()
            if upper.height < 800:
                self.top.add_css_class("launcher-compact")
            upper_scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
            upper_scroll.set_child(self.build_checks(round(min(upper.width * .72, upper.height * .93))))
            splash.add_overlay(upper_scroll)
        else:
            self.window.add_css_class("launcher-single")
        lower = self.displays[1] if self.displays else self.window.get_display().get_monitors().get_item(0)
        width = lower.get_geometry().width if lower else 800
        wide_single = not self.displays and width >= 820
        if width < 1000:
            self.window.add_css_class("launcher-compact")
        main = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL if wide_single else Gtk.Orientation.VERTICAL,
                       homogeneous=wide_single, spacing=24)
        scroll.set_child(main)
        if not self.displays:
            main.append(self.build_checks())

        self.content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=24, vexpand=True)
        main.append(self.content)
        self.heading = text("", "ds-title", "launcher-title", wrap=True, justify=Gtk.Justification.CENTER)
        self.content.append(self.heading)
        body = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, vexpand=True)
        self.content.append(body)
        self.card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18, valign=Gtk.Align.CENTER,
                            vexpand=True)
        self.card.add_css_class("ds-panel")
        self.card.add_css_class("ds-setup-prompt")
        self.card.add_css_class("launcher-panel")
        body.append(self.card)
        self.detail = text("", "ds-body", "launcher-detail", wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR,
                           max_width_chars=52, justify=Gtk.Justification.CENTER)
        self.card.append(self.detail)

        self.preferences = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=9)
        self.card.append(self.preferences)
        self.region_row = Gtk.Box(spacing=14, halign=Gtk.Align.CENTER)
        region_label = text("Game _region", "ds-body", use_underline=True)
        self.region_row.append(region_label)
        self.region = Gtk.DropDown.new_from_strings(["US", "EU", "Korea", "Taiwan"])
        if self.options.region:
            self.region.set_selected(REGIONS.index(self.options.region))
        region_label.set_mnemonic_widget(self.region)
        self.region_row.append(self.region)
        self.preferences.append(self.region_row)
        self.polestar = Gtk.CheckButton(label="Install the Polestar quest guide", halign=Gtk.Align.CENTER)
        self.preferences.append(self.polestar)
        self.smart_graphics = Gtk.CheckButton(label="Install Forever Smart Graphics", halign=Gtk.Align.CENTER)
        self.preferences.append(self.smart_graphics)

        self.graphics = self.setup_choice("Graphics")
        self.graphics.connect("clicked", lambda _: self.show_menu_page(MenuPage.GRAPHICS))
        self.preferences.append(self.graphics)

        self.actions = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL if self.displays else Gtk.Orientation.VERTICAL,
                               spacing=14, homogeneous=True)
        self.card.append(self.actions)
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
            self.actions.append(button)

        self.play_button = self.build_play_card()
        if self.displays:
            self.play_button.set_halign(Gtk.Align.CENTER)
            self.play_button.set_size_request(min(round(width * .53), 700), -1)
        body.append(self.play_button)

        footer = Gtk.Box(spacing=18)
        shell.append(footer)
        self.menu = self.setup_choice("Menu")
        self.menu.add_css_class("launcher-menu-button")
        self.menu.connect("clicked", self.show_menu)
        footer.append(self.menu)
        self.status = text("", "ds-body", "launcher-status", hexpand=True, wrap=True,
                           wrap_mode=Pango.WrapMode.WORD_CHAR, max_width_chars=60,
                           justify=Gtk.Justification.CENTER)
        footer.append(self.status)
        self.apply_setup_theme()
        provider = Gtk.CssProvider()
        provider.load_from_path(str(HERE / "launcher.css"))
        for display in {window.get_display() for window in (self.window, self.top) if window}:
            Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
        self.window.connect("notify::focus-widget", self.sync_focus_indicator)
        self.window.connect("notify::focus-visible", self.sync_focus_indicator)
        keys = Gtk.EventControllerKey()
        keys.connect("key-pressed", self.key_pressed)
        self.window.add_controller(keys)
        self.render_status()
        timer = GLib.timeout_add(90, self.tick)
        self.connect("shutdown", lambda _app: GLib.source_remove(timer))

    def build_play_card(self):
        button = Gtk.Button(vexpand=True)
        button.add_css_class("launcher-play")
        button.update_property([Gtk.AccessibleProperty.LABEL, Gtk.AccessibleProperty.DESCRIPTION],
                               ["Play", "WoW Forever runs on this device."])
        button.connect("clicked", lambda _: self.start(self.saved_root, play=True))

        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        card.append(text("Local", "ds-title", "launcher-local-title"))
        illustration = Gtk.DrawingArea(content_height=110, vexpand=True)
        illustration.set_draw_func(self.draw_local_device)
        card.append(illustration)
        card.append(text("WoW Forever runs on this device.", "ds-body", "launcher-detail",
                         wrap=True, justify=Gtk.Justification.CENTER))
        card.append(text("Play", "ds-heading"))

        overlay = Gtk.Overlay(child=card)
        self.play_glyph = text("A", "launcher-accept", visible=False, can_target=False,
                               halign=Gtk.Align.START, valign=Gtk.Align.START)
        overlay.add_overlay(self.play_glyph)
        button.set_child(overlay)
        return button

    @staticmethod
    def draw_local_device(_area, cr, width, height):
        scale = min(width / 116, height / 164, 1.8)
        cr.translate(width / 2 - 52 * scale, height / 2 - 78 * scale)
        cr.scale(scale, scale)
        cr.set_line_width(4)
        cr.set_line_cap(cairo.LINE_CAP_ROUND)
        gold = (1, .82, 0)
        for y in (2, 83):
            for x, corner_y, quadrant in ((94, y + 8, -1), (94, y + 64, 0),
                                           (10, y + 64, 1), (10, y + 8, 2)):
                angle = quadrant * math.pi / 2
                cr.arc(x, corner_y, 8, angle, angle + math.pi / 2)
            cr.close_path()
            cr.set_source_rgba(*gold, .26)
            cr.fill_preserve()
            cr.set_source_rgb(*gold)
            cr.stroke()
        cr.move_to(12, 119)
        cr.line_to(38, 119)
        cr.move_to(25, 106)
        cr.line_to(25, 132)
        cr.stroke()
        for x, y in ((72, 125), (85, 112)):
            cr.arc(x, y, 4.3, 0, math.tau)
            cr.fill()

    def build_checks(self, width=-1):
        panel = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, valign=Gtk.Align.CENTER)
        panel.add_css_class("ds-panel")
        panel.add_css_class("ds-setup-checks")
        panel.add_css_class("launcher-checks")
        if self.displays:
            panel.set_halign(Gtk.Align.CENTER)
            panel.set_size_request(width, -1)
        panel.append(text("World of Warcraft: Forever", "ds-title", wrap=True, justify=Gtk.Justification.CENTER))
        divider = Gtk.Separator()
        divider.add_css_class("ds-divider")
        panel.append(divider)
        self.check_rows = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6)
        panel.append(self.check_rows)
        for step, title in CHECKS.items():
            self.checks[step] = self.append_check(title)
            if step is Step.FOLDER:
                _, self.login_mark, self.login_check = self.append_check("Battle.net login")
        self.progress_bar = Gtk.ProgressBar(visible=False, margin_start=35, margin_end=12)
        if self.displays:
            self.check_line = text("", "ds-setup-status", "ds-body", wrap=True,
                                   max_width_chars=53, justify=Gtk.Justification.CENTER)
            panel.append(self.check_line)
        return panel

    def append_check(self, title):
        row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        entry = Gtk.Box(spacing=14)
        mark = text("◆", "launcher-mark", width_chars=2)
        label = text(title, "ds-check", "ds-body", xalign=0, wrap=True)
        entry.append(mark)
        entry.append(label)
        row.append(entry)
        self.check_rows.append(row)
        return row, mark, label

    def prompt(self, title, detail, buttons=(), *, preferences=False, play=False, menu=False, focus=None):
        self.heading.set_visible(bool(title))
        self.heading.set_text(title)
        self.card.set_visible(bool(title) and not play)
        self.detail.set_text(detail)
        self.detail.set_visible(bool(detail))
        separate_menu = self.displays and self.menu_page
        self.content.set_valign(Gtk.Align.FILL if play or separate_menu else Gtk.Align.CENTER)
        self.card.set_valign(Gtk.Align.START if separate_menu else Gtk.Align.CENTER)
        self.preferences.set_visible(preferences)
        graphics = self.menu_page is MenuPage.GRAPHICS
        self.region_row.set_visible(not graphics)
        self.polestar.set_visible(not graphics)
        self.smart_graphics.set_visible(self.menu_page is not MenuPage.OPTIONS)
        self.graphics.set_visible(self.menu_page is MenuPage.OPTIONS)
        self.card.reorder_child_after(self.preferences, self.actions if self.menu_page else self.detail)
        previous = None
        for button in buttons:
            self.actions.reorder_child_after(button, previous)
            previous = button
        for button in self.actions:
            button.set_visible(button in buttons)
        self.actions.set_visible(bool(buttons))
        self.play_button.set_visible(play)
        self.menu.set_visible(menu)
        self.menu.set_label("Back" if self.menu_page else "Menu")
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
        self.menu_page = None
        self.show("Ready")
        self.render_login_check()
        self.login_button.set_label("Enter login")
        if self.credentials is None and not self.login_skipped:
            self.prompt("Your Battle.net login", "Use your login once, or sign in directly in the game.",
                        (self.login_button, self.skip_login), menu=True)
        else:
            self.prompt("Play WoW Forever", "", play=True, menu=True)

    def use_game_login(self, _button):
        self.credentials = None
        self.login_skipped = True
        self.show_ready()

    def show_menu(self, _button):
        if not self.back_from_menu():
            self.show_menu_page(MenuPage.OPTIONS)

    def show_menu_page(self, page, *, focus=None):
        self.menu_page = page
        if page is MenuPage.GRAPHICS:
            self.prompt(page.value, "Armada applies this add-on option the next time you play.",
                        preferences=True, menu=True, focus=self.smart_graphics)
        else:
            self.login_button.set_label("Change login")
            buttons = [self.choose, self.login_button]
            if (self.saved_root / ".ds-streamed").is_file():
                buttons.append(self.update_button)
            self.prompt(page.value, "", buttons, preferences=True, menu=True, focus=focus)

    def back_from_menu(self):
        if self.menu_page is MenuPage.GRAPHICS:
            self.show_menu_page(MenuPage.OPTIONS, focus=self.graphics)
        elif self.menu_page is MenuPage.OPTIONS:
            self.show_ready()
        else:
            return False
        return True

    def update_game(self, _button):
        self.start(self.saved_root, update=True)

    @staticmethod
    def setup_choice(title):
        button = Gtk.Button(label=title)
        button.add_css_class("ds-action")
        button.add_css_class("launcher-action")
        return button

    def key_pressed(self, _controller, key, _code, _modifiers):
        return key == Gdk.KEY_Escape and self.back_from_menu()

    def sync_focus_indicator(self, window, _property):
        focus = window.get_focus() if window.get_focus_visible() else None
        if focus is self.focus_indicator:
            return
        if self.focus_indicator is not None:
            self.focus_indicator.remove_css_class("launcher-focused")
        self.focus_indicator = focus
        if focus is not None:
            focus.add_css_class("launcher-focused")
        self.play_glyph.set_visible(focus is self.play_button)

    def pad_pressed(self, action):
        if action in ("up", "left", "down", "right"):
            direction = getattr(Gtk.DirectionType, action.upper())
            self.window.child_focus(direction)
            self.window.set_focus_visible(True)
        elif action == "accept" and (focused := self.window.get_focus()):
            focused.activate()
        elif action == "back":
            if self.busy and self.cancel.get_visible():
                self.close_requested(self.window)
            else:
                self.back_from_menu()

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
            self.apply_setup_theme()
        return GLib.SOURCE_REMOVE

    def set_stage(self, step, *, failed=False, working=True):
        self.stage = step
        if parent := self.progress_bar.get_parent():
            parent.remove(self.progress_bar)
        self.render_login_check()
        for check, (row, mark, label) in self.checks.items():
            state, glyph = "waiting", "◆"
            title = CHECKS[check]
            if check < step and (check != Step.ART or self.art_ready):
                state, glyph = "done", "✓"
            elif check == Step.ART and check < step:
                title = "Game art (waiting for local files)"
            elif check == step:
                if failed:
                    state, glyph = "failed", "●"
                elif working:
                    state = "current"
                    row.append(self.progress_bar)
                elif check == Step.ADDONS:
                    title = "Add-ons (installed when you play)"
            label.set_css_classes(["ds-check", "ds-body", state])
            label.set_label(title)
            mark.set_css_classes(["launcher-mark", state])
            mark.set_label(glyph)
        self.progress_bar.set_visible(working and not failed)
        self.progress_bar.set_fraction(0)
        self.progress_amount = None
        self.render_status()
        return GLib.SOURCE_REMOVE

    def render_login_check(self):
        if self.credentials is not None:
            detail = "Battle.net login (use once)"
        elif self.login_skipped:
            detail = "Battle.net login (in game)"
        else:
            detail = "Battle.net login"
        chosen = self.credentials is not None or self.login_skipped
        state = "done" if chosen else "waiting"
        self.login_check.set_css_classes(["ds-check", "ds-body", state])
        self.login_check.set_label(detail)
        self.login_mark.set_css_classes(["launcher-mark", state])
        self.login_mark.set_label("✓" if chosen else "◆")

    def launch_wait(self):
        self.launching = True
        self.prompt("", "")
        self.check_rows.set_visible(False)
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
        if self.status.get_text() != line:
            self.status.set_text(line)
            if self.top:
                self.check_line.set_text(line)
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
        self.menu_page = None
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
        self.check_rows.set_visible(True)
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
