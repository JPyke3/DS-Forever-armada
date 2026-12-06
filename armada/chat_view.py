"""Expanded read-only chat with local channel filters."""

from typing import TYPE_CHECKING

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk, Pango

if TYPE_CHECKING:
    if __package__:
        from .companion import HomeFrame
    else:
        from companion import HomeFrame


CHAT_COLORS = {
    "say": "#fff5e1", "yell": "#ff5555", "party": "#aaaaff", "raid": "#ff803f",
    "guild": "#40ff40", "officer": "#40c040", "whisper": "#ff80ff",
    "channel": "#ffc0a3", "general": "#ffc0a3", "trade": "#ffc0a3",
    "loot": "#5cff69", "system": "#ffff38",
}
_CHANNELS = (
    ("All", ()),
    ("Say", ("say",)),
    ("Yell", ("yell",)),
    ("Party", ("party",)),
    ("Raid", ("raid",)),
    ("Guild", ("guild", "officer")),
    ("Whisper", ("whisper",)),
    ("Channels", ("channel", "general", "trade")),
)


class _ChatLog(Gtk.ScrolledWindow):
    def __init__(self, channels):
        super().__init__(hscrollbar_policy=Gtk.PolicyType.NEVER, overlay_scrolling=False, vexpand=True)
        self.add_css_class("chat-log")
        self._rows = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, valign=Gtk.Align.END,
                             margin_top=14, margin_bottom=14, margin_start=16, margin_end=16)
        self.set_child(self._rows)
        self._channels = channels
        self._lines = None
        self._follow = True
        self.get_vadjustment().connect("changed", self._scroll_to_latest)
        self.update(())

    def _scroll_to_latest(self, adjustment):
        if self._follow:
            adjustment.set_value(adjustment.get_upper() - adjustment.get_page_size())

    def update(self, lines):
        if self._channels:
            lines = tuple(line for line in lines if line[0] in self._channels)
        if lines == self._lines:
            return
        self._lines = lines
        adjustment = self.get_vadjustment()
        self._follow = adjustment.get_value() + adjustment.get_page_size() >= adjustment.get_upper() - 4
        while child := self._rows.get_first_child():
            self._rows.remove(child)
        if not lines:
            message = "No messages in this channel." if self._channels else "Waiting for chat"
            empty = Gtk.Label(label=message, xalign=0, wrap=True)
            empty.add_css_class("ds-muted")
            self._rows.append(empty)
            return
        for channel, message in lines:
            line = Gtk.Label(xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
            color = CHAT_COLORS.get(channel, "#e8dcc0")
            tag = f"[{channel.capitalize()}] " if channel else ""
            line.set_markup(f'<span foreground="{color}">{GLib.markup_escape_text(tag + message)}</span>')
            self._rows.append(line)


class ChatView(Gtk.Box):
    def __init__(self, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, vexpand=True)
        self.add_css_class("chat-view")
        self._lines = ()
        self._tabs = Gtk.Notebook(vexpand=True, scrollable=True)
        self._tabs.add_css_class("ds-room-tabs")
        for name, channels in _CHANNELS:
            log = _ChatLog(channels)
            tab = Gtk.Label(label=name)
            if channels:
                color = CHAT_COLORS[channels[0]]
                tab.set_markup(f'<span foreground="{color}">{name}</span>')
            self._tabs.append_page(log, tab)
            self._tabs.get_page(log).set_property("tab-expand", True)
        self._tabs.connect("switch-page", lambda _, log, _index: log.update(self._lines))
        self.append(self._tabs)
        self.connect("map", lambda _: self._render_current_channel())

        back = Gtk.Button(label="Back to Home", halign=Gtk.Align.END,
                          margin_top=10, margin_bottom=10, margin_end=14)
        back.add_css_class("home-rail")
        back.connect("clicked", lambda _: on_back())
        self.append(back)

    def update(self, frame: "HomeFrame"):
        if frame.chat == self._lines:
            return
        self._lines = frame.chat
        if self.get_mapped():
            self._render_current_channel()

    def _render_current_channel(self):
        self._tabs.get_nth_page(self._tabs.get_current_page()).update(self._lines)
