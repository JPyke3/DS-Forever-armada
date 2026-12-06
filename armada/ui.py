import ctypes
import os
from pathlib import Path

import gi

gi.require_version("GdkPixbuf", "2.0")
gi.require_version("PangoCairo", "1.0")
gi.require_version("PangoFc", "1.0")
from gi.repository import GdkPixbuf, Gtk, PangoCairo, PangoFc


UI_ROOT = Path(__file__).resolve().parent
ART = UI_ROOT / "art"
GAME_FONTS = ("morpheus.ttf", "frizqt__.ttf", "arialn.ttf")
_registered_fonts = set()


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
        if font not in _registered_fonts and font.is_file() and add_font(None, os.fsencode(font)):
            _registered_fonts.add(font)
            added = True
    if added:
        PangoFc.FontMap.config_changed(PangoCairo.FontMap.get_default())
    return added


def _art_style(pack):
    kit = pack / "ui/kit"
    rules = []
    stone = kit / "ground_rock.png"
    if stone.is_file():
        rules.append(f"""
            .ds-setup-prompt, .companion-home .ds-panel.home-room {{
                background-image: radial-gradient(ellipse at top, rgba(14, 11, 8, 0.4), rgba(14, 11, 8, 0.77)),
                                  url("{stone.resolve().as_uri()}");
                background-repeat: no-repeat, repeat;
            }}""")

    for state, selector in (("up", ":not(:active):not(:disabled)"),
                            ("down", ":active:not(:disabled)"), ("disabled", ":disabled")):
        art = [kit / f"button_{state}_{piece}.png" for piece in ("left", "right", "center")]
        if all(path.is_file() for path in art):
            urls = ", ".join(f'url("{path.resolve().as_uri()}")' for path in art)
            rules.append(f"""
                .ds-screen button.ds-action{selector} {{
                    background-image: {urls};
                    background-size: auto 100%, auto 100%, calc(100% - 16px) 100%;
                    background-position: left, right, center;
                    background-repeat: no-repeat;
                    background-origin: border-box;
                    border-color: transparent;
                }}""")
    return "\n".join(rules)


def install_theme(display, pack=None):
    if pack is None and (override := os.environ.get("DSF_ART_DIR")):
        pack = Path(override).expanduser()
    if pack is not None:
        install_fonts(pack)

    priority = Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    art = getattr(display, "_ds_art_style", None)
    if art is None:
        base = Gtk.CssProvider()
        base.load_from_path(str(UI_ROOT / "theme.css"))
        Gtk.StyleContext.add_provider_for_display(display, base, priority)
        art = display._ds_art_style = Gtk.CssProvider()
        Gtk.StyleContext.add_provider_for_display(display, art, priority + 1)
    art.load_from_string(_art_style(pack) if pack is not None else "")


def setup_monitors(display):
    by_position = {(monitor.get_geometry().y, monitor.get_geometry().x): monitor
                   for monitor in display.get_monitors()}
    if len(by_position) < 2:
        return None
    return by_position[min(by_position)], by_position[max(by_position)]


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
