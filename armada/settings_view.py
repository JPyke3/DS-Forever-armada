"""Tabbed Settings view for controls supplied by the companion."""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GObject, Gtk


_TABS = {
    "general": "General",
    "bottom": "Bottom screen",
    "top": "Top screen",
    "controller": "Controller",
}


class SettingsView(Gtk.Box):
    def __init__(self, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, vexpand=True)
        self.add_css_class("settings-view")

        header = Gtk.Box(spacing=12, margin_top=12, margin_bottom=12, margin_start=16, margin_end=16)
        title = Gtk.Label(label="Settings", xalign=0, hexpand=True)
        title.add_css_class("ds-title")
        header.append(title)
        back = Gtk.Button(label="Back to Home", valign=Gtk.Align.CENTER)
        back.add_css_class("home-rail")
        back.connect("clicked", lambda _: on_back())
        header.append(back)
        self.append(header)

        self._tabs = Gtk.Notebook(vexpand=True, scrollable=True)
        self._tabs.add_css_class("ds-room-tabs")
        self.append(self._tabs)
        self._tiles = {}

    def add(self, section, widget, *, title=None, icon_name=None):
        """Place an existing control in a tile on the named, populated tab."""
        if section not in self._tiles:
            tiles = Gtk.FlowBox(selection_mode=Gtk.SelectionMode.NONE, homogeneous=True, valign=Gtk.Align.START,
                                min_children_per_line=1, max_children_per_line=3, column_spacing=12, row_spacing=12,
                                margin_top=16, margin_bottom=16, margin_start=16, margin_end=16)
            tiles.add_css_class("settings-tiles")
            scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, overlay_scrolling=False)
            scroll.set_child(tiles)
            tabs = tuple(_TABS)
            position = sum(key in self._tiles for key in tabs[:tabs.index(section)])
            self._tabs.insert_page(scroll, Gtk.Label(label=_TABS[section]), position)
            self._tiles[section] = tiles

        tile = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        tile.add_css_class("settings-tile")
        if icon_name:
            icon = Gtk.Image.new_from_icon_name(icon_name)
            icon.set_pixel_size(36)
            icon.add_css_class("settings-tile-icon")
            tile.append(icon)
        if title:
            heading = Gtk.Label(label=title, xalign=0, wrap=True)
            heading.add_css_class("ds-heading")
            tile.append(heading)
        tile.append(widget)

        child = Gtk.FlowBoxChild(focusable=False)
        child.set_child(tile)
        widget.bind_property("visible", child, "visible", GObject.BindingFlags.SYNC_CREATE)
        self._tiles[section].append(child)
