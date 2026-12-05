import ctypes
import os
from pathlib import Path

import gi

gi.require_version("GdkPixbuf", "2.0")
gi.require_version("PangoCairo", "1.0")
from gi.repository import GdkPixbuf, Gtk, PangoCairo


UI_ROOT = Path(__file__).resolve().parent
ART = UI_ROOT / "art"
GAME_FONTS = ("morpheus.ttf", "frizqt__.ttf", "arialn.ttf")


def install_fonts(pack):
    try:
        fontconfig = ctypes.CDLL("libfontconfig.so.1")
    except OSError:
        return False
    add_font = fontconfig.FcConfigAppFontAddFile
    add_font.argtypes = [ctypes.c_void_p, ctypes.c_char_p]
    add_font.restype = ctypes.c_int
    added = False
    for name in GAME_FONTS:
        font = pack / "fonts" / name
        if font.is_file() and add_font(None, os.fsencode(font)):
            added = True
    if added:
        PangoCairo.FontMap.get_default().changed()
    return added


def install_theme(display, pack=None):
    if pack is None and (override := os.environ.get("DSF_ART_DIR")):
        pack = Path(override)
    if pack:
        install_fonts(pack)
    provider = Gtk.CssProvider()
    provider.load_from_path(str(UI_ROOT / "theme.css"))
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    if pack:
        kit = pack / "ui/kit"
        rules = []
        for state, selector in (("up", ""), ("down", ":active"), ("disabled", ":disabled")):
            art = [kit / f"button_{state}_{piece}.png" for piece in ("left", "right", "center")]
            if all(path.is_file() for path in art):
                urls = ", ".join(f'url("{path.resolve().as_uri()}")' for path in art)
                rules.append(f".ds-screen button.ds-action{selector} {{ background-image: {urls}; "
                             "background-size: 18px 100%, 18px 100%, 100% 100%; "
                             "background-position: left, right, center; background-repeat: no-repeat; }")
        if rules:
            skins = Gtk.CssProvider()
            skins.load_from_string("\n".join(rules))
            Gtk.StyleContext.add_provider_for_display(display, skins, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)


def scene_layer(pack):
    scenes = sorted((pack / "ui" / "kit").glob("scene_*.png")) if pack else []
    if not scenes:
        return Gtk.Box()
    picture = Gtk.Picture.new_for_filename(str(scenes[0]))
    picture.set_content_fit(Gtk.ContentFit.COVER)
    picture.set_can_shrink(True)
    picture.set_opacity(0.76)
    return picture


def stacked_monitors(display):
    monitors = display.get_monitors()
    items = [monitors.get_item(i) for i in range(monitors.get_n_items())]
    if len(items) < 2:
        return None
    ordered = sorted(items, key=lambda monitor: (monitor.get_geometry().y, monitor.get_geometry().x))
    if ordered[0].get_geometry().y == ordered[-1].get_geometry().y:
        return None
    return ordered[0], ordered[-1]


def decorate(window, pack=None):
    window.add_css_class("ds-screen")
    install_theme(window.get_display(), pack)


def text(label, *styles, **kwargs):
    widget = Gtk.Label(label=label, **kwargs)
    for style in styles:
        widget.add_css_class(style)
    return widget


def emblem(size):
    texture = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(ART / "home_logo_base.png"), size, size, True)
    image = Gtk.Image.new_from_pixbuf(texture)
    image.set_tooltip_text("DS Forever hearthstone")
    return image
