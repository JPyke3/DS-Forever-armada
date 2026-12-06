"""Shared visual resources for the Bags, Quests, and Calendar rooms."""

from functools import lru_cache
from pathlib import Path

from gi.repository import Gtk


@lru_cache(maxsize=1)
def install_room_style(display):
    provider = Gtk.CssProvider()
    provider.load_from_path(str(Path(__file__).with_suffix(".css")))
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 2)


def framed_surface(child, texture, css_class, *, opacity=1):
    if texture is None:
        child.add_css_class(css_class)
        return child

    surface = Gtk.Overlay(css_classes=[css_class], overflow=Gtk.Overflow.HIDDEN)
    art = Gtk.Picture(paintable=texture, content_fit=Gtk.ContentFit.FILL, can_target=False, opacity=opacity)
    surface.set_child(art)
    surface.add_overlay(child)
    surface.set_measure_overlay(child, True)
    return surface
