"""The expanded companion map, driven by the same terrain and markers as Home."""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, Pango

if __package__:
    from .rendering import SnapshotArea, point, rect
else:
    from rendering import SnapshotArea, point, rect


class MapView(Gtk.Box):
    ZOOM_LEVELS = (1, 2, 4)

    def __init__(self, draw_map, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.draw_map = draw_map
        self.place = None
        self.terrain = None
        self.level = 0
        self.offset = (0., 0.)
        self.drag_origin = self.offset
        self.add_css_class("ds-panel")

        heading = Gtk.Box(spacing=12, margin_start=12, margin_end=12, margin_top=8, margin_bottom=8)
        back = Gtk.Button(label="Back to Home")
        back.add_css_class("ds-action")
        back.connect("clicked", lambda _: on_back())
        heading.append(back)
        self.zone = Gtk.Label(label="Map", hexpand=True, xalign=0, ellipsize=Pango.EllipsizeMode.END)
        self.zone.add_css_class("ds-title")
        heading.append(self.zone)
        self.append(heading)

        viewport = Gtk.Overlay(vexpand=True, overflow=Gtk.Overflow.HIDDEN)
        self.canvas = SnapshotArea(self._draw, hexpand=True, vexpand=True)
        viewport.set_child(self.canvas)
        self.pending = Gtk.Label(label="Waiting for map data", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.pending.add_css_class("ds-body")
        viewport.add_overlay(self.pending)

        tools = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, halign=Gtk.Align.END, valign=Gtk.Align.CENTER,
                        margin_end=16, spacing=8)
        self.zoom_in = self._button("+", "Zoom in", lambda: self._zoom(1))
        self.zoom_out = self._button("−", "Zoom out", lambda: self._zoom(-1))
        self.center = self._button("Center", "Center on player", self._center)
        for button in (self.zoom_in, self.zoom_out, self.center):
            tools.append(button)
        viewport.add_overlay(tools)
        self.append(viewport)

        self.location = Gtk.Label(xalign=0, ellipsize=Pango.EllipsizeMode.END,
                                  margin_start=12, margin_end=12, margin_top=8, margin_bottom=8)
        self.location.add_css_class("ds-muted")
        self.append(self.location)
        drag = Gtk.GestureDrag()
        drag.connect("drag-begin", self._begin_drag)
        drag.connect("drag-update", self._drag)
        self.canvas.add_controller(drag)
        self._sync_controls()

    @staticmethod
    def _button(label, description, action):
        button = Gtk.Button(label=label, tooltip_text=description, width_request=68, height_request=52)
        button.add_css_class("ds-action")
        button.update_property([Gtk.AccessibleProperty.LABEL], [description])
        button.connect("clicked", lambda _: action())
        return button

    def update(self, place, terrain):
        if self.place == place and self.terrain is terrain:
            return
        if place is None or self.place is None or self.place.map_id != place.map_id:
            self.level = 0
            self.offset = (0., 0.)
        self.place = place
        self.terrain = terrain
        self.zone.set_text((place.zone or "Map") if place else "Map")
        self.pending.set_visible(not self._has_position())
        location = place.location if place else ""
        if self._has_position() and not terrain:
            location = " · ".join(filter(None, (location, "Terrain unavailable")))
        self.location.set_text(location)
        self.location.set_visible(bool(location))
        self._sync_controls()
        self.canvas.queue_draw()

    def _has_position(self):
        return self.place is not None and (self.place.position is not None or self.terrain is not None)

    def _sync_controls(self):
        available = self._has_position()
        self.zoom_in.set_sensitive(available and self.level < len(self.ZOOM_LEVELS) - 1)
        self.zoom_out.set_sensitive(available and self.level > 0)
        self.center.set_sensitive(available and self.offset != (0., 0.))

    def _zoom(self, step):
        if not self._has_position():
            return
        level = max(0, min(self.level + step, len(self.ZOOM_LEVELS) - 1))
        scale = self.ZOOM_LEVELS[level] / self.ZOOM_LEVELS[self.level]
        self.level = level
        self._pan(*(value * scale for value in self.offset))

    def _begin_drag(self, _gesture, _x, _y):
        self.drag_origin = self.offset

    def _drag(self, _gesture, dx, dy):
        if self._has_position() and self.level:
            self._pan(self.drag_origin[0] + dx, self.drag_origin[1] + dy)

    def _limited_offset(self, x, y, width, height):
        margin = (self.ZOOM_LEVELS[self.level] - 1) / 2
        return (max(-width * margin, min(x, width * margin)),
                max(-height * margin, min(y, height * margin)))

    def _pan(self, x, y):
        self.offset = self._limited_offset(x, y, self.canvas.get_width(), self.canvas.get_height())
        self._sync_controls()
        self.canvas.queue_draw()

    def _center(self):
        self._pan(0., 0.)

    def _draw(self, area, snapshot, width, height):
        if not self._has_position():
            return
        scale = self.ZOOM_LEVELS[self.level]
        x, y = self._limited_offset(*self.offset, width, height)
        snapshot.push_clip(rect(0, 0, width, height))
        snapshot.save()
        snapshot.translate(point((1 - scale) * width / 2 + x, (1 - scale) * height / 2 + y))
        snapshot.scale(scale, scale)
        self.draw_map(area, snapshot, width, height, self.place, self.terrain)
        snapshot.restore()
        snapshot.pop()
