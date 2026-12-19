"""Private WebKitGTK sign-in window. Only navigation addresses leave WebKit."""

import sys
from threading import Thread
from time import monotonic

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
gi.require_version("WebKit", "6.0")
from gi.repository import Gdk, GLib, Gtk, WebKit

import urls
from wire import Rejected


CANCELLED = 2
NETWORK_ERROR = 4
REJECTED = 5
TIMEOUT = 6
FAILED = 7


class Dialog:
    def __init__(self):
        if Gdk.Display.get_default() is None:
            raise RuntimeError
        self.loop = GLib.MainLoop()
        self.result = None
        self.window = Gtk.Window(title="Battle.net sign-in", default_width=900, default_height=760)
        self.window.connect("close-request", self._cancel)
        layout = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.window.set_child(layout)
        bar = Gtk.Box(spacing=12, margin_top=8, margin_bottom=8, margin_start=12, margin_end=12)
        layout.append(bar)
        self.back = Gtk.Button(label="Back", sensitive=False, tooltip_text="Back (Alt+Left)")
        self.back.connect("clicked", self._back)
        bar.append(self.back)
        self.origin = Gtk.Label(label="Battle.net", hexpand=True)
        bar.append(self.origin)
        self.cancel = Gtk.Button(label="Cancel", tooltip_text="Cancel sign-in (Esc)")
        self.cancel.connect("clicked", self._cancel)
        bar.append(self.cancel)
        shortcuts = Gtk.ShortcutController()
        shortcuts.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
        for key, action in (("Escape", self._cancel), ("<Alt>Left", self._back)):
            shortcuts.add_shortcut(Gtk.Shortcut.new(Gtk.ShortcutTrigger.parse_string(key),
                                                   Gtk.CallbackAction.new(action)))
        self.window.add_controller(shortcuts)
        self.waiting = Gtk.Label(label="Connecting to Battle.net…", vexpand=True)
        layout.append(self.waiting)

        session = WebKit.NetworkSession.new_ephemeral()
        session.set_tls_errors_policy(WebKit.TLSErrorsPolicy.FAIL)
        session.set_persistent_credential_storage_enabled(False)
        session.get_cookie_manager().set_accept_policy(WebKit.CookieAcceptPolicy.ALWAYS)
        session.connect("download-started", lambda _, download: download.cancel())
        self.view = WebKit.WebView(network_session=session, vexpand=True, visible=False)
        layout.append(self.view)
        settings = self.view.get_settings()
        settings.set_enable_fullscreen(False)
        settings.set_javascript_can_open_windows_automatically(False)
        settings.set_enable_tabs_to_links(True)
        settings.set_enable_write_console_messages_to_stdout(False)
        self.view.connect("decide-policy", self._policy)
        self.view.connect("load-changed", self._changed)
        self.view.connect("load-failed", self._failed)
        self.view.connect("load-failed-with-tls-errors", lambda *_: self._finish(NETWORK_ERROR) or True)
        self.view.connect("web-process-terminated", lambda *_: self._finish(FAILED))
        self.view.connect("permission-request", lambda _, request: request.deny() or True)
        self.view.connect("authenticate", lambda _, request: request.cancel() or True)
        self.view.connect("run-file-chooser", lambda _, request: request.cancel() or True)
        self.view.connect("context-menu", lambda *_: True)
        self.view.connect("close", self._cancel)

    def run(self, game, bridge, deadline):
        self.game = game
        self.bridge = bridge

        def start():
            device = bridge.device()
            return device, game.challenge(device)

        # PyGObject forwards callback exceptions to excepthook instead of
        # unwinding the main loop. Close the attempt without printing its data.
        previous = sys.excepthook
        sys.excepthook = lambda *_: self._finish(FAILED)
        timer = GLib.timeout_source_new(max(1, int((deadline - monotonic()) * 1000)))
        timer.set_callback(self._finish, TIMEOUT)
        timer.attach(None)
        try:
            self.window.present()
            self._work(start, self._show)
            self.loop.run()
            return self.result if self.result is not None else FAILED
        finally:
            timer.destroy()
            self.window.destroy()
            sys.excepthook = previous

    def _work(self, operation, done):
        def run():
            try:
                result = operation()
            except TimeoutError:
                GLib.idle_add(self._finish, TIMEOUT)
            except Rejected:
                GLib.idle_add(self._finish, REJECTED)
            except OSError:
                GLib.idle_add(self._finish, NETWORK_ERROR)
            except Exception:
                GLib.idle_add(self._finish, FAILED)
            else:
                GLib.idle_add(done, result)

        # A cancelled helper must exit even during a blocking DNS lookup.
        Thread(target=run, daemon=True).start()

    def _finish(self, code):
        if self.result is None:
            self.result = code
            self.loop.quit()

    def _cancel(self, *_):
        if self.cancel.get_sensitive():
            self._finish(CANCELLED)
        return True

    def _back(self, *_):
        if self.back.get_sensitive():
            self.view.go_back()
        return True

    def _show(self, challenge):
        if self.result is not None:
            return
        self.device, url = challenge
        origin = urls.origin(url, initial=True)
        if not origin:
            return self._finish(REJECTED)
        self.origin.set_text(origin)
        self.waiting.hide()
        self.view.show()
        self.view.grab_focus()
        self.view.load_uri(url)

    def _policy(self, view, decision, kind):
        allowed = False
        if view.get_visible() and kind == WebKit.PolicyDecisionType.NAVIGATION_ACTION:
            action = decision.get_navigation_action()
            url = action.get_request().get_uri()
            # Navigation actions can belong to unnamed iframes. WebKit blocks
            # port zero before connecting. Only its main-frame failure below
            # can supply the ticket, never this policy decision.
            allowed = urls.navigation_allowed(url)
            if not allowed and (action.is_redirect() or action.is_user_gesture() or url.startswith("http:")):
                self._finish(REJECTED)
        elif view.get_visible() and kind == WebKit.PolicyDecisionType.RESPONSE:
            response = decision.get_response()
            allowed = decision.is_mime_type_supported()
            if decision.is_main_frame_main_resource():
                if not allowed or not urls.origin(response.get_uri()):
                    self._finish(REJECTED)
                elif response.get_status_code() >= 400:
                    self._finish(NETWORK_ERROR)
        if allowed and self.result is None:
            decision.use()
        else:
            decision.ignore()
        return True

    def _changed(self, view, event):
        if view.get_visible() and event in (WebKit.LoadEvent.COMMITTED, WebKit.LoadEvent.FINISHED):
            origin = urls.origin(view.get_uri() or "")
            if not origin:
                return self._finish(REJECTED)
            self.origin.set_text(origin)
            self.back.set_sensitive(view.can_go_back())

    def _failed(self, view, event, url, error):
        if not view.get_visible() or self.result is not None:
            return True
        if error.matches(WebKit.policy_error_quark(), WebKit.PolicyError.CANNOT_USE_RESTRICTED_PORT):
            ticket = urls.ticket(url)
            if ticket is None:
                self._finish(REJECTED)
            else:
                self.view.hide()
                self.view.stop_loading()
                self.back.set_sensitive(False)
                self.origin.set_text("Battle.net")
                self.waiting.set_text("Finishing sign-in…")
                self.waiting.show()
                self._work(lambda: self.game.verify(self.device, ticket), self._launch)
        elif not error.matches(WebKit.network_error_quark(), WebKit.NetworkError.CANCELLED):
            self._finish(NETWORK_ERROR)
        return True

    def _launch(self, token):
        # Once Wine has the token, closing the socket cannot stop the launch.
        if self.result is None:
            self.cancel.set_sensitive(False)
            self.window.set_deletable(False)
            self.waiting.set_text("Starting WoW Forever…")
            self._work(lambda: self.bridge.launch(token), self._finish)
