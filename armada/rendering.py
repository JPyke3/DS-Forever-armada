"""GTK snapshot primitives shared by the companion's custom widgets."""

from functools import lru_cache

import gi

gi.require_versions({"Gdk": "4.0", "Graphene": "1.0", "Gsk": "4.0", "Gtk": "4.0"})
from gi.repository import Gdk, GLib, Graphene, Gsk, Gtk


def rect(x, y, width, height):
    return Graphene.Rect().init(x, y, width, height)


def point(x, y):
    return Graphene.Point().init(x, y)


@lru_cache(maxsize=128)
def color(ink, alpha=1.):
    rgba = Gdk.RGBA()
    if isinstance(ink, tuple):
        rgba.red, rgba.green, rgba.blue = (channel / 255 for channel in ink)
    else:
        rgba.parse(f"#{ink:06x}" if isinstance(ink, int) else ink)
    rgba.alpha = alpha
    return rgba


def fill(snapshot, x, y, width, height, ink):
    if width > 0 and height > 0:
        snapshot.append_color(color(ink), rect(x, y, width, height))


def gradient(snapshot, x, y, width, height, colors):
    stops = []
    for offset, rgba in colors:
        stop = Gsk.ColorStop()
        stop.offset = offset
        stop.color = rgba
        stops.append(stop)
    snapshot.append_linear_gradient(rect(x, y, width, height), point(x, y), point(x, y + height), stops)


def polygon(*points):
    path = Gsk.PathBuilder.new()
    path.move_to(*points[0])
    for vertex in points[1:]:
        path.line_to(*vertex)
    path.close()
    return path.to_path()


def circle(x, y, radius):
    path = Gsk.PathBuilder.new()
    path.add_circle(point(x, y), radius)
    return path.to_path()


def pixels(data, width, height, *, alpha=True):
    fmt = Gdk.MemoryFormat.R8G8B8A8 if alpha else Gdk.MemoryFormat.R8G8B8
    return Gdk.MemoryTexture.new(width, height, fmt, GLib.Bytes.new(data), width * (4 if alpha else 3))


class SnapshotArea(Gtk.DrawingArea):
    """Keep DrawingArea's sizing API and supply render nodes directly."""

    def __init__(self, draw, **properties):
        super().__init__(**properties)
        self.draw = draw

    def do_snapshot(self, snapshot):
        self.draw(self, snapshot, self.get_width(), self.get_height())
