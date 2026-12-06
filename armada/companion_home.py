"""The Classic Home rooms and lower-screen controller band."""

from bisect import bisect_left
from collections import OrderedDict
from datetime import datetime
from functools import lru_cache
from math import degrees
import os
from pathlib import Path
from struct import error as StructError, unpack
from threading import Thread
from time import monotonic, time

from gi.repository import Gdk, GdkPixbuf, Gio, GLib, Gsk, Gtk, Pango

if __package__:
    from .bags_view import BagsView
    from .calendar_view import CalendarView
    from .chat_view import CHAT_COLORS, ChatView
    from .home_pause import HomePause
    from .hud_pages import HudPages, MODULE_CLOSE_MS, MODULE_OPEN_MS, module_ease
    from .hud_strip import HudStrip
    from .loading_scene import LoadingScene
    from .map_view import MapView
    from .pad import steam_face_swap
    from .quests_view import QuestsView
    from .rendering import SnapshotArea, circle, color, fill, gradient, pixels, point, polygon, rect
    from .rooms import ROOM_KEYS, open_room
    from .settings_view import SettingsView
    from .touch.controls import Action as TapAction, Refused
    from .touch.session import GameKeys, POST_HELPER
else:
    from bags_view import BagsView
    from calendar_view import CalendarView
    from chat_view import CHAT_COLORS, ChatView
    from home_pause import HomePause
    from hud_pages import HudPages, MODULE_CLOSE_MS, MODULE_OPEN_MS, module_ease
    from hud_strip import HudStrip
    from loading_scene import LoadingScene
    from map_view import MapView
    from pad import steam_face_swap
    from quests_view import QuestsView
    from rendering import SnapshotArea, circle, color, fill, gradient, pixels, point, polygon, rect
    from rooms import ROOM_KEYS, open_room
    from settings_view import SettingsView
    from touch.controls import Action as TapAction, Refused
    from touch.session import GameKeys, POST_HELPER


ART = Path(__file__).resolve().with_name("art")
KIT = "ui/kit/"
ROOMS = (
    ("Map", "map", "⌖"), ("Quests", "quests", "!"), ("Spellbook", "spellbook", "✦"),
    ("Talents", "talents", "♧"), ("Professions", "professions", "⚒"), ("Group Finder", "groupfinder", "♟"),
    ("Home", "home", "◈"), ("Character", "character", "♙"), ("Bags", "bags", "▣"),
    ("Controller", "controller", "✥"), ("Chat", "chat", "☰"), ("Social", "social", "☷"),
    ("Calendar", "calendar", "▦"), ("Macros", "macros", "?"),
    ("Settings", "settings", "⚙"),
)
STRIP_ROOMS = tuple(room for room in ROOMS if room[1] not in ("chat", "calendar"))
KEYBOARD_PAD = {"accept": "PAD1", "back": "PAD2", "up": "PADDUP", "down": "PADDDOWN",
                "left": "PADDLEFT", "right": "PADDRIGHT"}
SLOTS = ((84, 106, 162), (252, 18, 162), (420, 106, 162), (252, 194, 162),
         (664, 110, 156), (810, 22, 156), (956, 110, 156), (810, 198, 156))
ROW = ((160, 14, 100), (266, 14, 100), (478, 14, 100), (372, 14, 100),
       (662, 14, 100), (768, 14, 100), (980, 14, 100), (874, 14, 100))
DIRECTIONS = ("left", "up", "right", "down")
XBOX_BUTTONS = tuple(enumerate(("◀", "▲", "▶", "▼", "X", "Y", "B", "A"), 1))
NINTENDO_BUTTONS = tuple(XBOX_BUTTONS[i] for i in (0, 1, 2, 3, 5, 4, 7, 6))
TOOLS = {"chat": "chat", "radial": "controller", "map": "map", "home": "home"}
FIXED = {"interact": "Interact", "inspect": "Inspect", "back": "Back", "jump": "Jump"}
ROOM_ORDER = tuple(key for _, key, _ in ROOMS if key != "home")

HOME_STYLE = """
.companion-home .home-dashboard .home-party,
.companion-home .home-dashboard .home-chat,
.companion-home .home-dashboard .home-map {
    background: #17120c;
    border: 3px solid #75634b;
    border-radius: 11px;
    box-shadow: inset 0 0 0 2px #372e22;
    padding: 0;
}
.companion-home .home-dashboard .home-map.home-no-terrain { background: #253b79; }
.companion-home .home-dashboard .home-party { padding: 8px; }
.companion-home .home-dashboard .home-party .home-row {
    background: #100d09;
    border-left: 5px solid #3db6d1;
    padding: 6px 12px;
}
.companion-home .home-dashboard .home-party label:first-child {
    color: #48c5e2;
    font-family: "Friz Quadrata TT", Georgia, serif;
    font-size: 1.24em;
}
.companion-home .home-dashboard .home-map-header { margin: 7px; }
.companion-home .home-dashboard button.home-zone {
    color: #ffd100;
    font-family: "Friz Quadrata TT", Georgia, serif;
    font-size: 1.6em;
    text-shadow: 0 2px 2px black;
    background-color: #0e1427;
    background-image: none;
    border: 3px solid #81735f;
    border-radius: 10px;
    box-shadow: inset 0 0 0 2px #242833, inset 0 -3px 2px #090806;
    padding: 3px 10px;
}
.companion-home .home-dashboard button.home-zone.hostile { color: #ff7860; }
.companion-home .home-dashboard button.home-zone.contested { color: #ffcd2e; }
.companion-home .home-dashboard button.home-calendar {
    background: #130e09;
    color: #ffd100;
    border: 3px solid #81735f;
    border-radius: 10px;
    min-width: 42px;
    padding: 0;
}
.companion-home .home-dashboard .home-quest {
    background: rgba(24, 19, 18, .78);
    border: 3px solid #594b3e;
    border-left: 6px solid #ffd100;
    border-radius: 12px;
    padding: 12px;
    box-shadow: inset 0 0 0 2px #3b332f;
}
.companion-home .home-dashboard .home-quest-title,
.companion-home .home-dashboard .home-quest-detail {
    font-family: "Friz Quadrata TT", Georgia, serif;
    text-shadow: 0 2px 2px #000;
}
.companion-home .home-dashboard .home-quest-title { color: #85cfff; font-size: 1.5em; }
.companion-home .home-dashboard .home-quest-detail { color: #ddd7d2; font-size: 1.25em; }
.companion-home .home-dashboard .home-no-terrain .home-location { color: #b6c3e7; }
.companion-home .home-dashboard button.home-chat-link {
    border-color: transparent;
    box-shadow: none;
    background: transparent;
    color: #b9a584;
}
.companion-home .home-dashboard button.home-chat-link:hover { background: #2e2416; }
"""


def label(value="", *classes, **properties):
    widget = Gtk.Label(label=value, **properties)
    for css_class in classes:
        widget.add_css_class(css_class)
    return widget


def panel(css_class):
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, overflow=Gtk.Overflow.HIDDEN)
    box.add_css_class("ds-panel")
    box.add_css_class(css_class)
    return box


def button(value, css_class, action, tip=None):
    widget = Gtk.Button(label=value, tooltip_text=tip or value)
    widget.add_css_class(css_class)
    widget.connect("clicked", action)
    return widget


def accessible_name(widget, name):
    widget.update_property([Gtk.AccessibleProperty.LABEL], [name])


def scroller(child):
    scroll = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
    scroll.set_child(child)
    return scroll


def clear(box):
    while child := box.get_first_child():
        box.remove(child)


def glyph(widget, snapshot, value, x, baseline, px, ink="#e8dcc0", max_width=None):
    layout = widget.create_pango_layout(value)
    font = Pango.FontDescription.from_string("Sans Bold")
    font.set_absolute_size(px * Pango.SCALE)
    layout.set_font_description(font)
    extent, _ = layout.get_pixel_extents()
    if max_width is not None and extent.width > max_width:
        font.set_absolute_size(px * Pango.SCALE * max_width / extent.width)
        layout.set_font_description(font)
        extent, _ = layout.get_pixel_extents()
    snapshot.save()
    snapshot.translate(point(x - extent.x - extent.width / 2, baseline - layout.get_baseline() / Pango.SCALE))
    snapshot.append_layout(layout, color(ink))
    snapshot.restore()


def art_path(relative):
    if root := os.environ.get("DSF_ART_DIR"):
        candidate = Path(root) / relative
        if candidate.is_file():
            return candidate
    return ART / relative


def install_home_style(display):
    style = HOME_STYLE
    if (zone := art_path(KIT + "zone_band.png")).is_file():
        style += f"""
        .companion-home .home-dashboard button.home-zone {{
            background-image: url("{zone.resolve().as_uri()}");
            background-size: 100% 100%;
            border-color: transparent;
            box-shadow: none;
        }}
        """
    provider = Gtk.CssProvider()
    provider.load_from_data(style.encode())
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 2)


@lru_cache(maxsize=128)
def texture(relative):
    try:
        path = art_path(relative)
        return Gdk.Texture.new_from_filename(str(path)) if path.is_file() else None
    except GLib.Error:
        return None


@lru_cache(maxsize=1)
def icon_index():
    try:
        with art_path("icons.pak").open("rb") as stream:
            magic, size, base = unpack("<4sII", stream.read(12))
            index_size = 4 * size
            if magic == b"WCI1" and 0 < size <= 200_000 and base >= 16 + 2 * index_size:
                return base, unpack(f"<{size}I", stream.read(index_size)), unpack(f"<{size + 1}I", stream.read(index_size + 4))
    except (OSError, ValueError, StructError):
        pass
    return 0, (), ()


@lru_cache(maxsize=256)
def action_icon(icon):
    base, ids, offsets = icon_index()
    index = bisect_left(ids, icon)
    if index == len(ids) or ids[index] != icon:
        return None
    size = offsets[index + 1] - offsets[index]
    if not 0 < size <= 65536:
        return None
    try:
        with art_path("icons.pak").open("rb") as stream:
            stream.seek(base + offsets[index])
            data = Gio.MemoryInputStream.new_from_bytes(GLib.Bytes.new(stream.read(size)))
        return Gdk.Texture.new_for_pixbuf(GdkPixbuf.Pixbuf.new_from_stream_at_scale(data, 96, 96, True, None))
    except (OSError, GLib.Error):
        return None


def fitted(source_width, source_height, x, y, width, height):
    scale = min(width / source_width, height / source_height)
    return x + (width - source_width * scale) / 2, y + (height - source_height * scale) / 2, scale


def paint(snapshot, texture, x, y, width, height):
    tw, th = texture.get_width(), texture.get_height()
    left, top, scale = fitted(tw, th, x, y, width, height)
    snapshot.append_texture(texture, rect(left, top, tw * scale, th * scale))


def painted_icon(texture, size):
    icon = Gtk.Image.new_from_paintable(texture)
    icon.set_pixel_size(size)
    return icon


def direction_glyph(snapshot, direction, x, y, size, ink):
    snapshot.save()
    snapshot.translate(point(x, y))
    snapshot.rotate((direction - 1) * 90)
    path = polygon((0, -size * .55), (size * .58, size * .42), (-size * .58, size * .42))
    snapshot.append_fill(path, Gsk.FillRule.WINDING, color(ink))
    snapshot.restore()


def bevel(x, y, width, height, cut):
    right, bottom = x + width, y + height
    return polygon((x + cut, y), (right - cut, y), (right, y + cut), (right, bottom - cut),
                   (right - cut, bottom), (x + cut, bottom), (x, bottom - cut), (x, y + cut))


def frame_ring(snapshot, x, y, w, h, background, edge, opacity=1.):
    if min(w, h) <= 0:
        return
    cut = min(9, w / 8, h / 8)
    path = bevel(x, y, w, h, cut)
    snapshot.append_fill(path, Gsk.FillRule.WINDING, color(background))
    ring = texture(KIT + "ring_square.png")
    if ring is None or ring.get_width() <= 28 or ring.get_height() <= 28:
        snapshot.append_stroke(path, Gsk.Stroke.new(min(3, cut / 2)), color(edge))
        return
    corner = min(22, w / 3, h / 3)
    sw, sh = ring.get_width(), ring.get_height()
    xs, ys = (0, 14, sw - 14, sw), (0, 14, sh - 14, sh)
    dx, dy = (x, x + corner, x + w - corner, x + w), (y, y + corner, y + h - corner, y + h)
    snapshot.push_opacity(opacity)
    for row in range(3):
        for col in range(3):
            if row == col == 1:
                continue
            width, height = dx[col + 1] - dx[col], dy[row + 1] - dy[row]
            sx, sy = width / (xs[col + 1] - xs[col]), height / (ys[row + 1] - ys[row])
            snapshot.push_clip(rect(dx[col], dy[row], width, height))
            snapshot.append_texture(ring, rect(dx[col] - sx * xs[col], dy[row] - sy * ys[row], sx * sw, sy * sh))
            snapshot.pop()
    snapshot.pop()


def metal(snapshot, x, y, width, height, shape, selected=False, live=True):
    if shape == "round":
        path = circle(x + width / 2, y + height / 2, height / 2)
    else:
        path = bevel(x, y, width, height, min(width, height) * .14)
    colors = ("#3c2e19", "#272015", "#16120d") if live else ("#2b241b", "#1b1711", "#100d09")
    snapshot.push_fill(path, Gsk.FillRule.WINDING)
    gradient(snapshot, x, y, width, height, [(stop, color(ink)) for stop, ink in zip((0., .3, 1.), colors)])
    snapshot.pop()
    edge = "#ffd100" if selected else "#837053" if live else "#554b3c"
    snapshot.append_stroke(path, Gsk.Stroke.new(2.6), color(edge))


def battery():
    for supply in Path("/sys/class/power_supply").glob("BAT*/capacity"):
        try:
            charge = int(supply.read_text())
            if 0 <= charge <= 100:
                return f"▰ {charge}%"
        except (OSError, ValueError):
            continue
    return ""


def band_height(band, thin):
    return 416 if band.fight else 138 if thin else 226


def band_back(area, snapshot, height, band, thin):
    if band.combat:
        gradient(snapshot, 0, 0, 1240, height, [(0., color("#5c0e04", .45)), (1., color("#5c0e04", 0.))])
    for x, key, ink in ((14, "L", "#5bd453"), (1102, "R", "#ef493e")):
        top, bottom = 7, 106
        cut = 33
        points = ((x, top + cut), (x + cut, top), (x + 122, top),
                  (x + 122, bottom), (x, bottom))
        if key == "R":
            points = tuple((2 * x + 122 - px, py) for px, py in points)
        path = polygon(*points)
        snapshot.append_fill(path, Gsk.FillRule.WINDING, color("#201911"))
        snapshot.append_stroke(path, Gsk.Stroke.new(3), color("#746049"))
        if band.live:
            snapshot.append_stroke(circle(x + 61, 53, 20), Gsk.Stroke.new(4), color(ink))
            for dx, dy in ((0, -22), (0, 22), (-22, 0), (22, 0)):
                snapshot.append_fill(circle(x + 61 + dx, 53 + dy, 3.8), Gsk.FillRule.WINDING, color(ink))
        badge = x + (91 if key == "L" else -12)
        frame_ring(snapshot, badge, 89, 42, 17, "#191611", "#a2927c")
        glyph(area, snapshot, key, badge + 21, 103, 16, "#e8dcc0")
    if not thin or band.fight:
        for x, key in ((73, "ZL"), (1167, "ZR")):
            y = min(122, height - 38)
            snapshot.append_stroke(circle(x, y + 23, 24), Gsk.Stroke.new(2), color("#625749"))
            fill(snapshot, x - 26, y + 24, 52, 27, "#100d09")
            fill(snapshot, x - 24, y + 23, 48, 1, "#625749")
            glyph(area, snapshot, key, x, y + 20, 16, "#a29887")

def cast_draw(area, snapshot, height, band):
    cast = band.cast
    if cast is None or (remaining := cast.ends_at - monotonic()) <= 0:
        return
    groove_y = 10 if band.fight else height - 19
    fill(snapshot, 8, groove_y, 1224, 12 if not band.fight else 23, "#080604")
    fill(snapshot, 8, groove_y, 1224, 1, "#4a3a1c")
    elapsed = max(0., min(1., remaining / cast.duration))
    progress = elapsed if cast.channel else 1 - elapsed
    fill(snapshot, 8, groove_y + 2, 1224 * progress, 8 if not band.fight else 19,
         "#6699ca" if cast.channel else "#c19b53")
    glyph(area, snapshot, cast.name, 620, groove_y - 4 if not band.fight else groove_y + 39, 21, max_width=268)


def band_controls(area, snapshot, height, band, thin, clock, charge, live_icons, buttons):
    actions = {action.slot: action for action in band.actions}
    scale = 380 / 354 if band.fight else 1. if thin else 200 / 354
    down = 26 if band.fight else 0
    for i, (x, y, size) in enumerate(ROW if thin and not band.fight else SLOTS):
        center = 333 if i < 4 else 888
        x = center + (x - center) * scale
        y = 8 + down + (y - 10) * scale
        size *= scale
        slot, key = buttons[i]
        action = actions.get(slot)
        live = band.live
        sprite = (f"slot_dpad_{DIRECTIONS[i]}" if i < 4 else
                  f"slot_face_xbox_{('x', 'y', 'b', 'a')[i - 4]}")
        if plate := (texture(f"ui/cast/{sprite}.png") if live else None):
            paint(snapshot, plate, x, y, size, size)
            if action and action.selected:
                ring = circle(x + size / 2, y + size / 2, size / 2)
                snapshot.append_stroke(ring, Gsk.Stroke.new(3), color("#ffd100"))
        else:
            metal(snapshot, x, y, size, size, "bevel" if i < 4 else "round", action and action.selected, live)
            inset = size * .105
            metal(snapshot, x + inset, y + inset, size - 2 * inset, size - 2 * inset,
                  "bevel" if i < 4 else "round", live=False)
        ink = "#c8aa6e" if live else "#7a6b58"
        binding = band.toolbar[i] if i < len(band.toolbar) and live and not band.combat else ""
        if tool := TOOLS.get(binding):
            icon = texture(KIT + f"ricon_{tool}.png") or (texture("home_swirl.png") if tool == "home" else None)
            if icon:
                paint(snapshot, icon, x + size * .14, y + size * .14, size * .72, size * .72)
            else:
                glyph(area, snapshot, binding.title(), x + size / 2, y + size * .49, 16, ink, max_width=size * .76)
        elif action and action.appearance != "empty":
            cap = action.name or FIXED.get(action.kind) or action.kind.title()
            ink = {"range": "#fa785f", "power": "#8bbcf8", "dim": "#aa9b88"}.get(action.appearance, ink)
            icon = (live_icons.get(action.icon) or action_icon(action.icon)) if action.icon else None
            if not icon and action.kind in FIXED:
                icon = texture(KIT + f"fixed_{action.kind}.png")
            if icon:
                paint(snapshot, icon, x + size * .21, y + size * .18, size * .58, size * .58)
            else:
                glyph(area, snapshot, cap, x + size / 2, y + size * .49, 17, ink, max_width=size * .76)
        if i < 4:
            direction_glyph(snapshot, i, x + size * .8, y + size * .22, size * .14, ink)
        else:
            px, py = x + size * .82, y + size * .24
            if badge := texture(KIT + f"pad_rev_{key.lower()}.png"):
                paint(snapshot, badge, px - size * .23, py - size * .23, size * .46, size * .46)
            else:
                snapshot.append_fill(circle(px, py, size * .17), Gsk.FillRule.WINDING, color("#22201b"))
                snapshot.append_stroke(circle(px, py, size * .17), Gsk.Stroke.new(1.6), color("#87775c"))
                glyph(area, snapshot, key, px, py + size * .075, size * .235, "#e8dcc0")
    if not band.fight and not thin:
        if band.live:
            glyph(area, snapshot, clock, 620, 59, 31)
            if charge:
                glyph(area, snapshot, charge, 620, 90, 18, "#b3a48a")
            if band.copper is not None:
                gold, change = divmod(band.copper, 10000)
                silver, copper = divmod(change, 100)
                denominations = [("gold", gold), ("silver", silver), ("copper", copper)]
                visible = [(coin, value) for coin, value in denominations if value] or [("copper", 0)]
                for i, (coin, value) in enumerate(visible):
                    x = 620 + 49 * (i - (len(visible) - 1) / 2)
                    glyph(area, snapshot, f"{value:,}", x - 7, 119, 19, "#b3a48a", 35)
                    if coin_art := texture(KIT + f"coin_{coin}.png"):
                        paint(snapshot, coin_art, x + 10, 106, 13, 13)
                    else:
                        shade = {"gold": "#cea950", "silver": "#afaa9f", "copper": "#ae7154"}[coin]
                        snapshot.append_fill(circle(x + 16, 113, 5.5), Gsk.FillRule.WINDING, color(shade))
            if band.bag_space:
                used, maximum = band.bag_space
                if bag := texture(KIT + "ricon_bags.png") or texture(KIT + "icon_bags.png"):
                    paint(snapshot, bag, 602, 140, 36, 33)
                else:
                    frame_ring(snapshot, 604, 141, 32, 30, "#2b2111", "#76664e")
                    glyph(area, snapshot, "▣", 620, 164, 24, "#b79a63")
                glyph(area, snapshot, f"{used}/{maximum}", 620, 194, 18)
        else:
            glyph(area, snapshot, "Waiting for controller", 620, 80, 18,
                  "#9e8a6c", max_width=145)


def map_draw(area, snapshot, width, height, place, terrain=None, dashboard=False):
    center_x, center_y = width / 2, height / 2
    if terrain:
        viewport, tiles, markers = terrain
        vw, vh = viewport.size
        left, top, scale = fitted(vw, vh, 0, 0, width, height)
        x0, y0, x1, _ = viewport.crop
        # Clip the tile quads to the same viewport used to project markers.
        snapshot.push_clip(rect(left, top, vw * scale, vh * scale))
        tile_scale = vw * scale / (x1 - x0)
        native = area.get_native()
        _, origin = area.compute_point(native, point(0, 0))
        offset_x, offset_y = native.get_surface_transform()
        density = native.get_surface().get_scale()
        origin_x, origin_y = origin.x - offset_x, origin.y - offset_y

        # Adjacent tile edges must meet on a device pixel to avoid transparent seams.
        def edge(value, origin):
            return round((value + origin) * density) / density - origin

        for tile, texture in zip(viewport.tiles, tiles):
            x, y = left + (tile.x - x0) * tile_scale, top + (tile.y - y0) * tile_scale
            x2 = edge(x + texture.get_width() * tile_scale, origin_x)
            y2 = edge(y + texture.get_height() * tile_scale, origin_y)
            x, y = edge(x, origin_x), edge(y, origin_y)
            snapshot.append_texture(texture, rect(x, y, x2 - x, y2 - y))
        snapshot.pop()
        for kind, x, y in markers:
            px, py = left + x * scale, top + y * scale
            if 0 <= px < width and 0 <= py < height:
                glyph(area, snapshot, "!" if kind == "quests" else "•", px, py + 4, 15, "#ffd100")
    else:
        radius = min(width, height) * .35
        if radius <= 0:
            return
        if dashboard:
            for section in range(1, 4):
                fill(snapshot, width * section / 4, 0, 1, height, "#304681")
                fill(snapshot, 0, height * section / 4, width, 1, "#304681")
        else:
            for factor in (.35, .67, 1.):
                ring = circle(center_x, center_y, radius * factor)
                snapshot.append_stroke(ring, Gsk.Stroke.new(1), color("#2b291b"))
            glyph(area, snapshot, "N", center_x, center_y - radius - 6, 11, "#9e8a6c")
        if place.position is None:
            glyph(area, snapshot, "Waiting for position", center_x, center_y + 4, 13)
            return
        x, y = place.position
        for kind, px, py in place.markers:
            dx, dy = (px - x) * radius * 8, (py - y) * radius * 8
            if dx * dx + dy * dy <= radius * radius:
                glyph(area, snapshot, "!" if kind == "quests" else "•", center_x + dx, center_y + dy + 4, 14,
                      "#ffd100" if kind == "quests" else "#8baeca")
    snapshot.save()
    snapshot.translate(point(center_x, center_y))
    snapshot.rotate(degrees(-place.facing))
    arrow = polygon((0, -12), (7, 8), (0, 4), (-7, 8))
    snapshot.append_stroke(arrow, Gsk.Stroke.new(2.5), color("#0e1016"))
    snapshot.append_fill(arrow, Gsk.FillRule.WINDING, color("#d7dde4" if dashboard else "#f7d356"))
    snapshot.restore()


class HomeView:
    def __init__(self, frame, selector, path, controls=None):
        self.frame = frame
        self.band_frame = frame.controller_band(monotonic())
        self.controller_buttons = XBOX_BUTTONS if steam_face_swap() is False else NINTENDO_BUTTONS
        self.terrain = None
        self.terrain_textures = OrderedDict()
        self.live_icons = {}
        self.controls = controls
        self.control_buttons = []
        self.flavor = path.parent.parent
        self.download_dir = self.flavor.parent / "Data/data"
        self.last_download_check = 0.
        self.keyboard_error_until = 0.
        self.keyboard = None
        self.keyboard_route = None
        self.active = "home"
        self.menu_open = False
        self.layer = "n"
        self.clock = ""
        self.charge = ""
        self.chat_follow = True
        self.thin = False
        self.band_resize = None
        self.band_target = None
        self.root = Gtk.Overlay()
        self.root.add_css_class("companion-home")
        self.content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        self.root.set_child(self.content)

        self.body = HudPages()
        self.content.append(self.body)
        self.waiting = Gtk.Overlay()
        self.waiting.add_css_class("home-waiting")
        self.body.add_named(self.waiting, "waiting")
        self.waiting.set_child(LoadingScene(os.environ.get("DSF_ART_DIR")).widget("single"))
        self.menu_slot = Gtk.Box(halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.menu_slot.add_css_class("start-menu")
        self.waiting.add_overlay(self.menu_slot)
        self.menu_slot.set_visible(False)
        self.waiting_strip = Gtk.Box(halign=Gtk.Align.FILL, valign=Gtk.Align.END)
        self.waiting_strip.add_css_class("home-waiting-strip")
        menu = button("Menu", "ds-action", lambda _: self.show_menu(not self.menu_open))
        self.waiting_strip.append(menu)
        self.waiting_message = label("Waiting for the world.", "home-waiting-status", hexpand=True,
                                     ellipsize=Pango.EllipsizeMode.END)
        self.waiting_strip.append(self.waiting_message)
        keyboard = button("Keyboard", "ds-action", self.open_keyboard, "Open the DS Forever keyboard")
        self.waiting_strip.append(keyboard)
        self.waiting.add_overlay(self.waiting_strip)
        self.waiting_buttons = menu, keyboard
        self.waiting_size = None
        self.waiting_text = None
        self.waiting.add_tick_callback(self.resize_waiting)

        self.page = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        self.page.add_css_class("home-dashboard")
        self.body.add_named(self.page, "world")
        self.band = SnapshotArea(self.draw_band, content_height=120, hexpand=True)
        self.cast = SnapshotArea(self.draw_cast, can_target=False)
        self.cast_tick = None
        self.band_controls = SnapshotArea(self.draw_controls, can_target=False)
        self.hud = Gtk.Overlay(child=self.band, tooltip_text="Live controller HUD (read-only)")
        self.hud.add_overlay(self.cast)
        self.hud.add_overlay(self.band_controls)
        self.page.append(self.hud)
        self.root.add_tick_callback(self.resize_band)

        self.party = panel("home-party")
        self.party.add_css_class("ds-bronze")
        self.left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        self.right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        self.columns = Gtk.Box(spacing=8, homogeneous=True, vexpand=True, margin_start=8, margin_end=8, margin_bottom=8)
        self.columns.append(self.left)
        self.columns.append(self.right)
        self.page.append(self.columns)
        self.left.append(self.party)
        self.belt = SnapshotArea(self.draw_belt, margin_start=8, margin_end=8,
                                 margin_bottom=8, visible=False)
        accessible_name(self.belt, "Cast belt")
        self.page.append(self.belt)

        chat = panel("home-chat")
        self.left.append(chat)
        self.chat = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, valign=Gtk.Align.END, margin_top=8,
                            margin_bottom=8, margin_start=9, margin_end=9)
        self.chat_scroll = scroller(self.chat)
        self.chat_scroll.get_vadjustment().connect("changed", self.scroll_chat)
        chat.append(self.chat_scroll)
        chat_link = button("Chat", "home-rail", lambda _: self.navigate("chat"), "Open full chat log")
        chat_link.add_css_class("home-chat-link")
        chat.append(chat_link)

        self.map_panel = panel("home-map")
        self.map_panel.add_css_class("home-no-terrain")
        self.map_module = Gtk.Overlay()
        self.map_module.set_child(self.map_panel)
        self.right.append(self.map_module)
        map_head = Gtk.Box(spacing=8)
        map_head.add_css_class("home-map-header")
        self.zone = button("Map", "home-zone", lambda _: self.navigate("map"), "Open full map")
        self.zone.set_hexpand(True)
        self.zone.get_child().set_ellipsize(Pango.EllipsizeMode.END)
        map_head.append(self.zone)
        calendar = button("▦", "home-calendar", lambda _: self.navigate("calendar"), "Calendar")
        if icon := texture(KIT + "ricon_calendar.png"):
            calendar.set_child(painted_icon(icon, 30))
        accessible_name(calendar, "Calendar")
        map_head.append(calendar)
        self.map_panel.append(map_head)
        self.quest_card = Gtk.Expander(expanded=True)
        self.quest_card.add_css_class("home-quest")
        self.quest_title = label("", "ds-gold", "home-quest-title", xalign=0, ellipsize=Pango.EllipsizeMode.END)
        self.quest_card.set_label_widget(self.quest_title)
        self.quest_detail = label("", "home-quest-detail", xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR, lines=3,
                                  ellipsize=Pango.EllipsizeMode.END)
        self.quest_card.set_child(self.quest_detail)
        self.quest_card.set_valign(Gtk.Align.START)
        self.quest_card.set_margin_start(8)
        self.quest_card.set_margin_end(8)
        self.quest_card.set_margin_top(76)
        self.map_module.add_overlay(self.quest_card)
        self.radar = SnapshotArea(lambda area, snap, w, h: map_draw(
            area, snap, w, h, self.frame.place, self.terrain, dashboard=True),
                                  hexpand=True, vexpand=True, content_height=48)
        self.map_panel.append(self.radar)
        self.location = label("", "ds-muted", "home-location", ellipsize=Pango.EllipsizeMode.END)
        self.map_panel.append(self.location)
        self.map_note = label("Map pictures build while the game is closed", "ds-muted", "home-location",
                              ellipsize=Pango.EllipsizeMode.END)
        self.map_panel.append(self.map_note)

        self.lists = {}
        self.aux_rooms = {}
        self.map_view = MapView(map_draw, lambda: self.navigate("home"))
        self.body.add_named(self.map_view, "map")
        self.chat_view = ChatView(lambda: self.navigate("home"))
        self.body.add_named(self.chat_view, "chat")
        self.bags_view = BagsView(texture, lambda fid: self.live_icons.get(fid) or action_icon(fid),
                                  lambda: self.navigate("home"))
        self.body.add_named(self.bags_view, "bags")
        self.quests_view = QuestsView(texture, lambda: self.navigate("home"))
        self.body.add_named(self.quests_view, "quests")
        for title, key, _ in ROOMS:
            if key == "calendar":
                room = CalendarView(texture, lambda: self.navigate("home"))
            elif key in ROOM_KEYS:
                room = open_room(title, key, icon_lookup=lambda fid: self.live_icons.get(fid) or action_icon(fid))
                room.prepend(button("Back to Home", "home-rail", lambda _: self.navigate("home")))
            else:
                continue
            self.body.add_named(room, key)
            self.aux_rooms[key] = room
        for name in ("Character", "Controller"):
            key = name.lower()
            room = panel("home-room")
            room.append(label(name, "ds-title", "home-room-title"))
            room.append(button("Back to Home", "home-rail", lambda _: self.navigate("home")))
            if key == "controller":
                layer_bar = Gtk.Box(halign=Gtk.Align.CENTER, spacing=6)
                for title, layer in (("Base", "n"), ("ZL", "lt"), ("ZR", "rt"), ("ZL + ZR", "lr")):
                    layer_bar.append(button(title, "home-rail", lambda _, k=layer: self.preview(k)))
                room.append(layer_bar)
                room.append(label("Read-only layer preview. Buttons do not cast in WoW.", "ds-muted"))
            content = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=7, margin_top=9, margin_bottom=9,
                              margin_start=12, margin_end=12)
            room.append(scroller(content))
            self.lists[key] = content
            self.body.add_named(room, key)
        settings = self.settings_page = SettingsView(lambda: self.navigate("home"))
        self.body.add_named(settings, "settings")
        settings.add("general", selector, title="Companion display", icon_name="video-display-symbolic")
        thin_row = Gtk.CheckButton(label="Thin controller row", active=self.thin)
        thin_row.connect("toggled", self.choose_band)
        settings.add("controller", thin_row, icon_name="input-gaming-symbolic")
        card_above_chat = Gtk.CheckButton(label="Focused quest above chat")
        card_above_chat.connect("toggled", self.choose_quest_dock)
        settings.add("bottom", card_above_chat, icon_name="view-list-symbolic")
        self.status = label("", "ds-muted", xalign=0, wrap=True, tooltip_text=str(path))
        settings.add("general", self.status, title="Game connection")
        if self.controls:
            for title, action in (("Show player frame", TapAction.SHOW_PLAYER),
                                  ("Hide player frame", TapAction.HIDE_PLAYER),
                                  ("Show target frame", TapAction.SHOW_TARGET),
                                  ("Hide target frame", TapAction.HIDE_TARGET)):
                control = button(title, "home-rail", lambda _, picked=action: self.activate_tap(picked))
                control.set_sensitive(False)
                self.control_buttons.append(control)
                settings.add("top", control)
            self.tap_status = label("", "ds-muted", xalign=0, wrap=True)
            settings.add("top", self.tap_status)
        settings.add("general", button("Close companion", "home-rail", lambda control: control.get_root().close()))

        self.strip = HudStrip(STRIP_ROOMS, self.pick_strip, texture)
        self.content.append(self.strip)
        self.pause = HomePause(texture, self.navigate, self.close_pause)
        self.root.add_overlay(self.pause)
        self.pause_focus = None
        pause_keys = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        pause_keys.connect("key-pressed", self.pause_key)
        self.pause.add_controller(pause_keys)
        self.key_controller = Gtk.EventControllerKey()
        self.key_controller.connect("key-pressed", self.key)
        self.root.add_controller(self.key_controller)
        self.previous = {}
        self.navigate("home")

    def navigate(self, target):
        self.close_pause()
        self.close_keyboard()
        self.show_menu(False)
        if target == self.active and target != "home":
            target = "home"
        previous = self.active
        if previous == "bags" and target != "bags":
            self.bags_view.dismiss_inspection()
        self.active = target
        world = target == "home"
        self.strip.set_visible(self.frame.in_world)
        page = "world" if world else target
        if not self.frame.in_world and target in ("home", "map", "chat"):
            page = "waiting"
        direction = (0, 0)
        if self.frame.in_world and self.body.current_name == "world" and not world:
            direction = (0, 1)
        elif self.frame.in_world and self.body.current_name not in (None, "waiting", "world") and target != previous:
            if previous not in ROOM_ORDER:
                direction = (0, 1)
            elif target not in ROOM_ORDER:
                direction = (0, -1)
            elif ROOM_ORDER.index(target) > ROOM_ORDER.index(previous):
                direction = (1, 0)
            else:
                direction = (-1, 0)
        duration = (MODULE_CLOSE_MS if target == "home" else MODULE_OPEN_MS) if direction != (0, 0) else 0
        self.body.show_page(page, direction, duration)
        self.strip.update(self.frame, target)
        self.update_belt()

    def pick_strip(self, target):
        if target == "home" and self.active == "home" and self.frame.in_world:
            window = self.root.get_root()
            self.pause_focus = window.get_focus() if window else None
            self.content.set_sensitive(False)
            self.pause.open()
        else:
            self.navigate(target)

    def close_pause(self):
        if not self.pause.get_visible():
            return
        self.pause.set_visible(False)
        self.content.set_sensitive(True)
        previous, self.pause_focus = self.pause_focus, None
        if previous is not None and previous.get_mapped():
            previous.grab_focus()

    def show_menu(self, open_):
        if self.menu_open == open_:
            return
        self.menu_open = open_
        menu = self.waiting_buttons[0]
        if open_:
            self.body.remove(self.settings_page)
            self.menu_slot.append(self.settings_page)
        else:
            self.menu_slot.remove(self.settings_page)
            self.settings_page.set_size_request(-1, -1)
            self.body.add_named(self.settings_page, "settings")
        self.menu_slot.set_visible(open_)
        menu.set_label("X" if open_ else "Menu")
        menu.set_tooltip_text("Close Menu" if open_ else "Menu")
        self.waiting_size = None
        self.resize_waiting(self.waiting, None)

    def pause_key(self, _controller, key, _code, state):
        if key in (Gdk.KEY_Escape, Gdk.KEY_BackSpace):
            self.close_pause()
            return True
        if key in (Gdk.KEY_Page_Up, Gdk.KEY_Page_Down):
            self.pause.turn(-1 if key == Gdk.KEY_Page_Up else 1)
            return True
        if key in (Gdk.KEY_Tab, Gdk.KEY_ISO_Left_Tab, Gdk.KEY_Left, Gdk.KEY_Right, Gdk.KEY_Up, Gdk.KEY_Down):
            self.pause.move(bool(state & Gdk.ModifierType.SHIFT_MASK)
                            or key in (Gdk.KEY_ISO_Left_Tab, Gdk.KEY_Left, Gdk.KEY_Up))
            return True
        return False

    def key(self, _controller, key, _code, state):
        if self.keyboard is not None:
            pad = {Gdk.KEY_Escape: "PAD2", Gdk.KEY_Left: "PADDLEFT", Gdk.KEY_Right: "PADDRIGHT",
                   Gdk.KEY_Up: "PADDUP", Gdk.KEY_Down: "PADDDOWN", Gdk.KEY_Return: "PAD1"}.get(key)
            if pad:
                return self.keyboard.press(pad)
        if key == Gdk.KEY_Escape:
            return self.back()
        if key == Gdk.KEY_BackSpace and not isinstance(self.root.get_root().get_focus(), Gtk.Editable):
            return self.back()
        if self.frame.in_world and state & Gdk.ModifierType.ALT_MASK:
            target = {Gdk.KEY_Left: "chat", Gdk.KEY_Right: "map", Gdk.KEY_Down: "home"}.get(key)
            if target:
                self.navigate(target)
                return True
        return False

    def back(self):
        if self.pause.get_visible():
            self.close_pause()
            return True
        if self.active == "home" and not self.menu_open:
            return False
        if self.active == "bags" and self.bags_view.dismiss_inspection():
            return True
        if self.active == "calendar" and self.aux_rooms["calendar"].dismiss_event():
            return True
        self.navigate("home")
        return True

    def choose_band(self, checkbox):
        self.thin = checkbox.get_active()
        self.band.queue_draw()
        self.cast.queue_draw()
        self.band_controls.queue_draw()

    def choose_quest_dock(self, checkbox):
        if checkbox.get_active():
            self.map_module.remove_overlay(self.quest_card)
            self.quest_card.set_margin_start(0)
            self.quest_card.set_margin_end(0)
            self.quest_card.set_margin_top(0)
            self.left.prepend(self.quest_card)
        else:
            self.left.remove(self.quest_card)
            self.quest_card.set_margin_start(8)
            self.quest_card.set_margin_end(8)
            self.quest_card.set_margin_top(76)
            self.map_module.add_overlay(self.quest_card)

    def resize_band(self, _widget, clock):
        if self.active != "home" or not self.frame.in_world:
            self.band_resize = self.band_target = None
            return GLib.SOURCE_CONTINUE

        scale = min(1., self.root.get_width() / 1240, self.root.get_height() / 960)
        band = band_height(self.band_frame, self.thin)
        pad = 10 if self.band_frame.fight else 8
        inset = round(pad * scale)
        target = max(1, round(band * scale) - inset)
        now = clock.get_frame_time() / 1000
        if self.band_target != (scale, band):
            previous = self.band_target
            self.band_target = scale, band
            self.band_resize = None
            if (previous and previous[0] == scale and self.root.get_settings().get_property("gtk-enable-animations")):
                duration = MODULE_OPEN_MS if band > previous[1] else MODULE_CLOSE_MS
                self.band_resize = now, self.band.get_content_height(), self.hud.get_margin_top(), duration
        height = target
        if self.band_resize:
            start, from_height, from_inset, duration = self.band_resize
            progress = (now - start) / duration
            if progress < 1:
                eased = module_ease(progress)
                height = round(from_height + (target - from_height) * eased)
                inset = round(from_inset + (inset - from_inset) * eased)
            else:
                self.band_resize = None
        if inset != self.hud.get_margin_top():
            self.hud.set_margin_top(inset)
        if height != self.band.get_content_height():
            self.band.set_content_height(height)
        belt_height = max(1, round(132 * scale))
        if belt_height != self.belt.get_content_height():
            self.belt.set_content_height(belt_height)
        party_height = max(1, round(88 * scale))
        if party_height != self.party.get_size_request()[1]:
            self.party.set_size_request(-1, party_height)
        return GLib.SOURCE_CONTINUE

    def update_belt(self):
        shown = self.active == "home" and self.frame.in_world and bool(self.frame.cast_slots)
        if self.belt.get_visible() != shown:
            self.belt.set_visible(shown)
            self.columns.set_margin_bottom(0 if shown else 8)
        if self.frame.cast_slots != self.previous.get("cast_slots"):
            self.previous["cast_slots"] = self.frame.cast_slots
            occupied = ", ".join(f"{index + 1}. {slot.name}" for index, slot in enumerate(self.frame.cast_slots) if slot)
            self.belt.set_tooltip_text(f"Read-only cast belt · {occupied}" if occupied else "Cast belt · Empty")
            self.belt.queue_draw()

    def draw_belt(self, area, snapshot, width, height):
        slots = self.frame.cast_slots
        if not slots or min(width, height) < 4:
            return
        inset = height * .075
        pitch = (width - 2 * inset) / len(slots)
        side = min(height - 2 * inset, pitch * .9)
        frame_ring(snapshot, 2, 2, width - 4, height - 4, "#17120c", "#76664e")
        for index, slot in enumerate(slots):
            x = inset + (index + .5) * pitch - side / 2
            y = (height - side) / 2
            frame_ring(snapshot, x, y, side, side, "#100d09", "#65553e" if slot else "#44392c", 1. if slot else .55)
            if not slot:
                continue
            icon = (self.live_icons.get(slot.icon) or action_icon(slot.icon)) if slot.icon else None
            snapshot.push_opacity(.5 if slot.dimmed else 1.)
            if icon:
                pad = side * .075
                paint(snapshot, icon, x + pad, y + pad, side - 2 * pad, side - 2 * pad)
            else:
                glyph(area, snapshot, slot.name, x + side / 2, y + .56 * side,
                      min(23, .23 * side), max_width=side * .85)
            if slot.count is not None:
                glyph(area, snapshot, str(slot.count), x + side * .8, y + side * .88, min(22, side * .22))
            snapshot.pop()

    def draw_band(self, area, snapshot, width, height):
        reference = band_height(self.band_frame, self.thin)
        snapshot.scale(width / 1240, height / reference)
        band_back(area, snapshot, reference, self.band_frame, self.thin)

    def draw_cast(self, area, snapshot, width, height):
        reference = band_height(self.band_frame, self.thin)
        snapshot.scale(width / 1240, height / reference)
        cast_draw(area, snapshot, reference, self.band_frame)

    def draw_controls(self, area, snapshot, width, height):
        reference = band_height(self.band_frame, self.thin)
        snapshot.scale(width / 1240, height / reference)
        band_controls(area, snapshot, reference, self.band_frame, self.thin, self.clock, self.charge, self.live_icons,
                      self.controller_buttons)

    def tick_cast(self, area, clock):
        area.queue_draw()
        if self.band_frame.cast and self.band_frame.cast.ends_at > clock.get_frame_time() / 1_000_000:
            return GLib.SOURCE_CONTINUE
        self.cast_tick = None
        return GLib.SOURCE_REMOVE

    def scroll_chat(self, adjustment):
        if self.chat_follow:
            adjustment.set_value(adjustment.get_upper() - adjustment.get_page_size())

    def set_rows(self, key, box, records, selection=None):
        if self.previous.get(key) == (records, selection):
            return
        self.previous[key] = (records, selection)
        clear(box)
        for i, (title, detail) in enumerate(records, 1):
            row = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
            row.add_css_class("home-row")
            if i == selection:
                row.add_css_class("home-picked")
            row.append(label(title, "ds-gold", xalign=0, ellipsize=Pango.EllipsizeMode.END))
            if detail:
                row.append(label(detail, "ds-muted", xalign=0, wrap=key != "party", ellipsize=Pango.EllipsizeMode.END,
                                 wrap_mode=Pango.WrapMode.WORD_CHAR))
            box.append(row)

    def preview(self, layer):
        self.layer = layer
        self.update_preview()

    def update_preview(self):
        actions = dict(self.frame.layers).get(self.layer, ())
        values = {action.slot: action for action in actions if action.appearance != "empty"}
        records = tuple((key, action.name or FIXED.get(action.kind, action.kind.title())) if (action := values.get(i))
                        else (key, "Unassigned" if self.frame.hud_live else "Waiting for controller data")
                        for i, key in self.controller_buttons)
        self.set_rows("controller", self.lists["controller"], records)

    def resize_waiting(self, area, _clock):
        size = area.get_width(), area.get_height()
        if size != self.waiting_size and min(size) > 0:
            self.waiting_size = size
            scale = min(size[0] / 1240, size[1] / 1080)
            inset, gap, width, height = (round(n * scale) for n in (40, 24, 220, 111))
            self.waiting_strip.set_margin_start(inset)
            self.waiting_strip.set_margin_end(inset)
            self.waiting_strip.set_margin_bottom(inset)
            self.waiting_strip.set_spacing(gap)
            self.waiting_strip.set_size_request(-1, height)
            self.menu_slot.set_size_request(round(1000 * scale), -1)
            self.menu_slot.set_margin_bottom(height + inset + gap)
            if self.menu_open:
                self.settings_page.set_size_request(-1, round(460 * scale))
            for control in self.waiting_buttons:
                control.set_size_request(width, height)
                child = control.get_child()
                if isinstance(child, Gtk.Label):
                    font = Pango.AttrList()
                    font.insert(Pango.attr_size_new_absolute(round(34 * scale * Pango.SCALE)))
                    child.set_attributes(font)
        message = self.waiting_message.get_text()
        if min(size) > 0 and (size, message) != self.waiting_text:
            self.waiting_text = size, message
            self.fit_waiting_message(size, message)
        return GLib.SOURCE_CONTINUE

    def fit_waiting_message(self, size, message):
        scale = min(size[0] / 1240, size[1] / 1080)
        available = size[0] - round(608 * scale)
        layout = self.waiting_message.create_pango_layout(message)
        for px in range(34, 21, -1):
            attrs = Pango.AttrList()
            attrs.insert(Pango.attr_size_new_absolute(round(px * scale * Pango.SCALE)))
            layout.set_attributes(attrs)
            if layout.get_pixel_size()[0] <= available:
                break
        self.waiting_message.set_attributes(attrs)

    def open_keyboard(self, _control):
        if self.keyboard is not None or self.frame.in_world:
            return
        self.show_menu(False)
        if not POST_HELPER.is_file():
            self.keyboard_error_until = monotonic() + 6
            self.waiting_message.set_label("This build does not include the WoW keyboard transport.")
            return
        if __package__:
            from .ds_keyboard import DSKeyboard
        else:
            from ds_keyboard import DSKeyboard

        def report(message):
            if self.keyboard_route is route:
                self.close_keyboard()
                self.keyboard_error_until = monotonic() + 6
                self.waiting_message.set_label(message)
            return GLib.SOURCE_REMOVE

        route = GameKeys(self.flavor, lambda message: GLib.idle_add(report, message))
        self.keyboard_route = route
        self.keyboard = DSKeyboard(lambda text: route.send(text=text), lambda action: route.send(action=action),
                                   self.close_keyboard)
        self.body.add_named(self.keyboard, "keyboard")
        self.body.show_page("keyboard")

    def close_keyboard(self):
        if self.keyboard_route is not None:
            self.keyboard_route.close()
            self.keyboard_route = None
        if self.keyboard is not None:
            board, self.keyboard = self.keyboard, None
            self.body.show_page("waiting")
            self.body.remove(board)

    def pad_pressed(self, action):
        window = self.root.get_root()
        if self.keyboard is not None:
            if action in KEYBOARD_PAD:
                self.keyboard.press(KEYBOARD_PAD[action])
            return
        if self.pause.get_visible():
            if action == "back":
                self.close_pause()
            elif action in ("left", "right"):
                self.pause.turn(-1 if action == "left" else 1)
            elif action in ("up", "down"):
                window.set_focus_visible(True)
                self.pause.move(action == "up")
            elif action == "accept" and (focused := window.get_focus()):
                focused.activate()
            return
        if action == "back":
            self.back()
        elif action in ("up", "left", "down", "right"):
            direction = Gtk.DirectionType.TAB_BACKWARD if action in ("up", "left") else Gtk.DirectionType.TAB_FORWARD
            window.child_focus(direction)
            window.set_focus_visible(True)
        elif action == "accept" and (focused := window.get_focus()):
            focused.activate()

    def set_icon(self, fid, rgba):
        self.live_icons[fid] = pixels(rgba, 48, 48)
        self.band_controls.queue_draw()
        self.belt.queue_draw()
        return GLib.SOURCE_REMOVE

    def set_terrain(self, map_id, frame):
        place = self.frame.place
        if not self.frame.in_world or place.indoors or map_id != place.map_id:
            return GLib.SOURCE_REMOVE
        if frame:
            textures = []
            for tile in frame.viewport.tiles:
                texture = self.terrain_textures.get(tile.fid)
                if texture is None:
                    texture = pixels(tile.image.tobytes(), tile.image.width, tile.image.height, alpha=False)
                    self.terrain_textures[tile.fid] = texture
                    if len(self.terrain_textures) > 24:
                        self.terrain_textures.popitem(last=False)
                self.terrain_textures.move_to_end(tile.fid)
                textures.append(texture)
            self.terrain = frame.viewport, textures, frame.markers
        else:
            self.terrain = None
        self.update_terrain_style()
        self.radar.queue_draw()
        self.map_view.update(place, self.terrain)
        return GLib.SOURCE_REMOVE

    def update_terrain_style(self):
        if self.terrain:
            self.map_panel.remove_css_class("home-no-terrain")
            note = "Local game terrain"
        else:
            self.map_panel.add_css_class("home-no-terrain")
            note = "Terrain unavailable"
        self.map_note.set_label(note)

    def activate_tap(self, action):
        if not self.controls or not self.frame.in_world:
            return

        def post():
            try:
                self.controls.press(action)
                message = "Request sent. Check the game’s player or target frame."
            except Refused as exc:
                message = str(exc)
            GLib.idle_add(self.tap_status.set_text, message)

        Thread(target=post, daemon=True).start()

    def refresh(self, status, frame):
        previous = self.frame
        self.frame = frame
        previous_band = self.band_frame
        band = self.band_frame = frame.controller_band(monotonic())
        if frame.rooms != previous.rooms:
            rooms = dict(frame.rooms)
            for room in self.aux_rooms.values():
                room.update(rooms)
        if previous.place.map_id != frame.place.map_id or frame.place.indoors or not frame.in_world:
            if self.terrain:
                self.terrain = None
                self.radar.queue_draw()
                self.update_terrain_style()
        self.map_view.update(frame.place if frame.in_world else None, self.terrain)
        if previous.in_world != frame.in_world or previous.combat != frame.combat:
            for control in self.control_buttons:
                control.set_sensitive(frame.in_world and not frame.combat)
        if previous.in_world != frame.in_world and self.active != "settings":
            self.navigate("home")
        elif previous.in_world != frame.in_world:
            self.strip.set_visible(frame.in_world)
        self.waiting_message.set_tooltip_text(status)
        if not frame.in_world and monotonic() >= self.keyboard_error_until and monotonic() - self.last_download_check > 2:
            self.last_download_check = monotonic()
            now = time()
            downloading = False
            for blob in self.download_dir.glob("data.[0-9][0-9][0-9]"):
                try:
                    if now - blob.stat().st_mtime < 12:
                        downloading = True
                        break
                except OSError:
                    continue
            self.waiting_message.set_label("WoW is downloading game data." if downloading else "Waiting for the world.")
        if self.status.get_text() != status:
            self.status.set_text(status)
        if status != self.previous.get("status"):
            self.previous["status"] = status
            self.hud.set_tooltip_text(status + "\nController HUD is read-only")
        clock = datetime.now().strftime("%I:%M %p").lstrip("0")
        changed = self.clock != clock
        if changed:
            self.clock, self.charge = clock, battery()
        style = band.live, band.combat, band.fight
        if style != self.previous.get("band_style"):
            self.previous["band_style"] = style
            self.band.queue_draw()
        controls = style, band.actions, band.toolbar, band.copper, band.bag_space
        if changed or controls != self.previous.get("band_controls"):
            self.previous["band_controls"] = controls
            self.band_controls.queue_draw()
        if previous_band.cast != band.cast or previous_band.fight != band.fight:
            self.cast.queue_draw()
            if self.cast_tick is None and band.cast:
                self.cast_tick = self.cast.add_tick_callback(self.tick_cast)
        self.strip.update(frame, self.active)
        self.update_belt()
        if previous.place != frame.place or "map" not in self.previous:
            self.previous["map"] = frame.place
            self.zone.set_label(frame.place.zone or "Waiting for map data")
            self.zone.remove_css_class("contested")
            self.zone.remove_css_class("hostile")
            if frame.place.pvp in ("contested", "hostile"):
                self.zone.add_css_class(frame.place.pvp)
            self.location.set_text(frame.place.location)
            self.radar.queue_draw()
        self.quest_card.set_visible(frame.focused_quest is not None)
        if frame.focused_quest and frame.focused_quest != self.previous.get("focused"):
            title, detail = frame.focused_quest
            quest = next((quest for quest in frame.quest_log.entries if quest.focused), None) if frame.quest_log else None
            if quest and quest.objectives:
                detail = "\n".join(
                    f"•  {obj.have}/{obj.need} {obj.title}" if obj.have is not None and obj.need else f"•  {obj.title}"
                    for obj in quest.objectives[:3])
            self.quest_title.set_markup(f'<span foreground="#ffd100">!   </span>{GLib.markup_escape_text(title)}')
            self.quest_detail.set_text(detail)
            if not self.previous.get("focused") or self.previous["focused"][0] != title:
                self.quest_card.set_expanded(True)
        self.previous["focused"] = frame.focused_quest
        self.party.set_visible(frame.party_visible)
        self.set_rows("party", self.party, frame.party, frame.party_selection)
        self.chat_view.update(frame)
        if self.previous.get("chat") != frame.chat:
            adjust = self.chat_scroll.get_vadjustment()
            self.chat_follow = adjust.get_value() + adjust.get_page_size() >= adjust.get_upper() - 4
            self.previous["chat"] = frame.chat
            clear(self.chat)
            for channel, message in frame.chat:
                line = label("", xalign=0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
                color = CHAT_COLORS.get(channel, "#e8dcc0")
                line.set_markup(f'<span foreground="{color}">{GLib.markup_escape_text(message)}</span>')
                self.chat.append(line)
            if not frame.chat:
                self.chat.append(label("Waiting for chat", "ds-muted", xalign=0))
        self.bags_view.update(frame)
        self.quests_view.update(frame)
        self.set_rows("character", self.lists["character"], frame.character)
        self.update_preview()
