"""The companion's permanent Classic room strip."""

from functools import lru_cache
from math import cos, exp, hypot, pi, sin
from time import monotonic

if __package__:
    from .hud_pages import module_ease
    from .rendering import circle, color, fill, point, polygon, rect
else:
    from hud_pages import module_ease
    from rendering import circle, color, fill, point, polygon, rect

from gi.repository import Gdk, GLib, Graphene, Gsk, Gtk, Pango


NATIVE_WIDTH = 1240
TRACKS = 34
BUTTONS = 111
HEIGHT = TRACKS + BUTTONS
HOME = 140
RADIUS = HOME / 2
GAP_HALF = 72
ICON = 88
FRAME = 1.18
BRONZE = (200, 170, 110)
EDGE = (74, 58, 28)
GOLD = (255, 209, 0)
PANEL = (23, 18, 12)
TRACK_COLORS = {
    "xp": (150, 70, 170), "rested": (60, 90, 220), "red": (200, 50, 40),
    "orange": (230, 110, 40), "yellow": (200, 160, 20), "blue": (30, 170, 230),
    "green": (50, 190, 60),
}

STYLE = b"""
button.hud-strip-button {
  min-width: 0; min-height: 0; padding: 0; margin: 0;
  border: none; border-radius: 8px; outline: none;
  background: transparent; background-image: none; box-shadow: none;
}
button.hud-strip-button:focus-visible {
  outline: 2px solid #ffd100; outline-offset: -3px;
}
button.hud-strip-home { border-radius: 100%; }
"""
SYMBOL_FONT = Pango.FontDescription.from_string("Sans Bold")
SYMBOL_FONT.set_absolute_size(24 * Pango.SCALE)


def _scale(width):
    return min(1., max(1, width) / NATIVE_WIDTH)


class _Canvas(Gtk.Widget):
    def __init__(self, draw):
        super().__init__(can_target=False)
        self.draw = draw

    def do_snapshot(self, snapshot):
        self.draw(snapshot, self.get_width(), self.get_height())

    def do_get_request_mode(self):
        return Gtk.SizeRequestMode.HEIGHT_FOR_WIDTH

    def do_measure(self, orientation, for_size):
        if orientation == Gtk.Orientation.HORIZONTAL:
            return 1, 1, -1, -1
        if for_size < 0:
            return 1, HEIGHT, -1, -1
        height = round(HEIGHT * _scale(for_size))
        return max(1, height), max(1, height), -1, -1


class _HomeButton(Gtk.Button):
    def do_contains(self, x, y):
        radius = min(self.get_width(), self.get_height()) / 2
        return hypot(x - self.get_width() / 2, y - self.get_height() / 2) <= radius


class _Layout:
    def __init__(self, width, height, home_index, count):
        self.scale = _scale(width)
        if height < round(self.scale * HEIGHT):
            self.scale = max(1, height) / HEIGHT
        self.width = width / self.scale
        self.top = height - round(self.scale * HEIGHT)
        self.center = self.width / 2
        self.home_index = home_index
        self.count = count
        self.side_width = max(0, self.center - 78 - 8)
        self.icon = min(ICON, (self.side_width / max(home_index, count - home_index - 1, 1) - 4) / FRAME)

    def cell(self, index):
        if index == self.home_index:
            return self.center - RADIUS, 0, HOME, HOME
        if index < self.home_index:
            x, col, count = 8, index, self.home_index
        else:
            x, col, count = self.center + 78, index - self.home_index - 1, self.count - self.home_index - 1
        cell = self.side_width / count
        return x + col * cell, TRACKS, cell, BUTTONS


@lru_cache(maxsize=8)
def _gain(amount):
    values = [amount, 0, 0, 0, 0, amount, 0, 0, 0, 0, amount, 0, 0, 0, 0, 1]
    return Graphene.Matrix().init_from_float(values)


def _paint(snapshot, image, x, y, w, h, alpha=1., source_x=0, source_width=None):
    if w <= 0 or h <= 0:
        return
    if source_width is None:
        source_width = image.get_width()
    scale = w / source_width
    snapshot.push_clip(rect(x, y, w, h))
    snapshot.push_opacity(alpha)
    snapshot.append_texture(image, rect(x - source_x * scale, y, image.get_width() * scale, h))
    snapshot.pop()
    snapshot.pop()


def _border(snapshot, x, y, w, h, ink, line, radius=0):
    outline = Gsk.RoundedRect()
    half = line / 2
    outline.init_from_rect(rect(x - half, y - half, w + line, h + line), radius + half if radius else 0)
    snapshot.append_border(outline, [line] * 4, [color(ink)] * 4)


def _disc(snapshot, x, y, radius, ink, edge, line, alpha=1.):
    path = circle(x, y, radius)
    snapshot.append_fill(path, Gsk.FillRule.WINDING, color(ink, alpha))
    snapshot.append_stroke(path, Gsk.Stroke.new(line), color(edge, alpha))


def _ends(snapshot, image, width, y, height):
    iw, ih = image.get_width(), image.get_height()
    cap = min(44, (iw - 1) // 2)
    cw = min(cap * height / ih, width / 2)
    if cw <= 0 or width <= 2 * cw:
        _paint(snapshot, image, 0, y, width, height)
        return
    _paint(snapshot, image, 0, y, cw, height, source_width=cap)
    _paint(snapshot, image, width - cw, y, cw, height, source_x=iw - cap, source_width=cap)
    _paint(snapshot, image, cw - .5, y, width - 2 * cw + 1, height, source_x=cap, source_width=iw - 2 * cap)


def _clamp(value):
    return max(0., min(1., value))


def _label(widget, snapshot, text, x, y, size, ink, alpha=1.):
    layout = widget.create_pango_layout(text)
    font = SYMBOL_FONT.copy()
    font.set_absolute_size(size * Pango.SCALE)
    layout.set_font_description(font)
    extent, _ = layout.get_pixel_extents()
    snapshot.save()
    snapshot.translate(point(x - extent.x - extent.width / 2, y - extent.y - extent.height / 2))
    snapshot.append_layout(layout, color(ink, alpha))
    snapshot.restore()


def _stroke_icon(widget, snapshot, key, symbol, x, y, size, ink):
    if size <= 0:
        return
    snapshot.save()
    snapshot.translate(point(x, y))
    snapshot.scale(size / 24, size / 24)
    stroke = Gsk.Stroke.new(3.2 if key == "home" else 1.8)
    stroke.set_line_cap(Gsk.LineCap.ROUND)
    stroke.set_line_join(Gsk.LineJoin.ROUND)
    shade = color(ink)
    path = Gsk.PathBuilder.new()
    if key == "map":
        path.add_circle(point(0, 0), 10.8)
        path.add_path(polygon((3.4, -3.4), (1.3, 1.4), (-3.5, 3.5), (-1.4, -1.3)))
    elif key == "quests":
        path.add_path(polygon((-2, -9), (2, -9), (1, 3), (-1, 3)))
        path.add_circle(point(0, 7.5), 1.9)
    elif key == "bags":
        path.add_path(polygon((-6.5, -4), (6.5, -4), (5.3, 8), (-5.3, 8)))
        path.move_to(-3, -4)
        path.cubic_to(-3, -8, 3, -8, 3, -4)
    elif key == "talents":
        path.move_to(0, 9)
        path.line_to(0, 1)
        path.line_to(-6, -5)
        path.move_to(0, 1)
        path.line_to(6, -5)
        for cx, cy in ((-6, -6), (6, -6), (0, 1)):
            path.add_circle(point(cx, cy), 2.2)
    elif key == "settings":
        for i in range(8):
            a = i * pi / 4
            path.add_path(polygon(*((r * cos(b), r * sin(b))
                                    for r, b in ((7.2, a - .2), (10, a - .2), (10, a + .2), (7.2, a + .2)))))
        path.add_circle(point(0, 0), 7.2)
        path.add_circle(point(0, 0), 3)
    elif key == "home":
        path.move_to(-9, -1)
        path.line_to(0, -9)
        path.line_to(9, -1)
        path.move_to(-7, -2)
        path.line_to(-7, 8)
        path.line_to(7, 8)
        path.line_to(7, -2)
    else:
        layout = widget.create_pango_layout(symbol)
        layout.set_font_description(SYMBOL_FONT)
        if symbol and not layout.get_unknown_glyphs_count():
            _label(widget, snapshot, symbol, 0, 0, 24, ink)
        else:
            path.add_rect(rect(-7, -8, 14, 16))
            path.move_to(-3.5, -8)
            path.line_to(-3.5, 8)
    shape = path.to_path()
    if not shape.is_empty():
        snapshot.append_stroke(shape, stroke, shade)
    snapshot.restore()


def _arrival_field(noise):
    download = Gdk.TextureDownloader.new(noise)
    download.set_format(Gdk.MemoryFormat.R8G8B8)
    data, stride = download.download_bytes()
    pixels = data.get_data()
    nw, nh = noise.get_width(), noise.get_height()
    field = bytearray()
    for y in range(HOME):
        row = int(y * nh / (HOME * 1.6)) * stride
        for x in range(HOME):
            i = row + int(x * nw / (HOME * 1.6)) * 3
            r, g, b = pixels[i:i + 3]
            light = (.3 * r + .59 * g + .11 * b) / 255
            radius = min(1., hypot(x - RADIUS, y - RADIUS) / RADIUS)
            field.append(int(255 * (.7 * light + .6 * radius) / 1.3))
    return bytes(field)


class _HomeMotion:
    def __init__(self):
        self.red = self.focused = False
        self.red_at = self.focus_at = self.press_at = -float("inf")
        self.red_from = self.b_from = self.gold_from = 0.

    def set_red(self, red, now):
        if red != self.red:
            self.red_from, self.b_from = self.back(now)
            self.red, self.red_at = red, now

    def back(self, now):
        elapsed = now - self.red_at
        if self.red:
            red = self.red_from + (1 - self.red_from) * module_ease(elapsed / .42)
            b = self.b_from + (1 - self.b_from) * _clamp((elapsed - .42) / .16)
        else:
            red = self.red_from * (1 - module_ease((elapsed - .10) / .30))
            b = self.b_from * (1 - _clamp(elapsed / .10))
        return red, b

    def set_focus(self, focused, now):
        if focused != self.focused:
            self.gold_from = self.gold(now)[0]
            self.focused, self.focus_at = focused, now

    def gold(self, now):
        elapsed = now - self.focus_at
        if self.focused:
            gold = self.gold_from + (1 - self.gold_from) * module_ease(elapsed / .12)
            gain = 1 + .30 * (.5 - .5 * cos(2 * pi * .6 * elapsed))
        else:
            gold, gain = self.gold_from * (1 - module_ease(elapsed / .16)), 1.
        pressed = now - self.press_at
        if pressed < .80:
            gold = max(gold, 1 - module_ease((pressed - .35) / .45))
            gain *= 1 + 1.3 * exp(-pressed / .18)
        return gold, gain

    def push(self, now):
        elapsed = now - self.press_at
        return elapsed / .07 if elapsed < .07 else 1 - module_ease((elapsed - .07) / .16)

    def moving(self, now):
        return (self.focused or now - self.focus_at < .16 or now - self.press_at < .80
                or now - self.red_at < (.58 if self.red else .40))


class HudStrip(Gtk.Overlay):
    """Paint the Classic HUD and expose its room buttons in order through `buttons`."""

    def __init__(self, rooms, on_pick, texture):
        super().__init__(hexpand=True)
        self.buttons = {}
        self._entries = tuple(rooms)
        self._home_index = next(i for i, (_, key, _) in enumerate(self._entries) if key == "home")
        self._texture = texture
        self._room_art = {}
        self._tracks = ()
        self._cast = None
        self._active = "home"
        self._motion = _HomeMotion()
        self._next_frame = 0.
        self._tick_id = None

        self._canvas = _Canvas(self._draw)
        self.set_child(self._canvas)
        self.connect("get-child-position", self._place_button)
        self.connect("map", self._start_animation)
        self.connect("unmap", self._stop_animation)

        style = Gtk.CssProvider()
        style.load_from_data(STYLE)
        for index, (title, key, _) in enumerate(self._entries):
            control = _HomeButton() if key == "home" else Gtk.Button()
            control.add_css_class("hud-strip-button")
            control.get_style_context().add_provider(style, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 10)
            control.set_tooltip_text(title)
            control.update_property([Gtk.AccessibleProperty.LABEL], [title])
            control.connect("state-flags-changed", self._button_state, key)
            control.connect("clicked", self._pick, key, on_pick)
            control.strip_index = index
            if key == "home":
                control.add_css_class("hud-strip-home")
            self.buttons[key] = control
            self.add_overlay(control)

        self._live_art = {
            color: tuple(self._home_art(f"home_live{suffix}_{layer}") for layer in ("base", "flare"))
            for color, suffix in (("blue", ""), ("red", "_red"), ("gold", "_gold"))
        }
        self._noise = self._home_art("home_live_noise")
        self._reveal = {}
        self._arrival = _arrival_field(self._noise) if self._noise else None

    def update(self, frame, active):
        """Render the current companion frame and room key."""
        if self._tracks != frame.tracks or self._active != active or self._cast != frame.cast:
            self._tracks = frame.tracks
            self._cast = frame.cast
            self._active = active
            self._motion.set_red(active != "home", monotonic())
            self._canvas.queue_draw()

    def do_focus(self, direction):
        if direction not in (Gtk.DirectionType.TAB_FORWARD, Gtk.DirectionType.TAB_BACKWARD):
            return Gtk.Overlay.do_focus(self, direction)
        buttons = tuple(self.buttons.values())
        if direction == Gtk.DirectionType.TAB_BACKWARD:
            buttons = buttons[::-1]
        current = self.get_focus_child()
        candidates = buttons[buttons.index(current) + 1:] if current in buttons else buttons
        return any(button.get_visible() and button.is_sensitive() and button.grab_focus()
                   for button in candidates)

    def _pick(self, _button, key, on_pick):
        if key == "home":
            self._motion.press_at = monotonic()
            self._canvas.queue_draw()
        on_pick(key)

    def _button_state(self, button, previous, key):
        changed = button.get_state_flags() ^ previous
        if key == "home" and changed & Gtk.StateFlags.FOCUS_VISIBLE:
            self._motion.set_focus(button.has_visible_focus(), monotonic())
        if changed & (Gtk.StateFlags.FOCUS_VISIBLE | Gtk.StateFlags.ACTIVE | Gtk.StateFlags.INSENSITIVE):
            self._canvas.queue_draw()

    def _layout(self, width, height):
        return _Layout(width, height, self._home_index, len(self._entries))

    def _place_button(self, _overlay, button, allocation):
        layout = self._layout(self.get_width(), self.get_height())
        x, y, width, height = layout.cell(button.strip_index)
        s = layout.scale
        allocation.x = round(x * s)
        allocation.y = round(layout.top + y * s)
        allocation.width = max(1, round((x + width) * s) - allocation.x)
        allocation.height = max(1, round(layout.top + (y + height) * s) - allocation.y)
        return True

    def _start_animation(self, _widget):
        self._tick_id = self._canvas.add_tick_callback(self._tick)

    def _stop_animation(self, _widget):
        if self._tick_id is not None:
            self._canvas.remove_tick_callback(self._tick_id)
            self._tick_id = None

    def _tick(self, _widget, clock):
        now = clock.get_frame_time() / 1_000_000
        if now >= self._next_frame:
            self._canvas.queue_draw()
            cast = self._room_cast(now)
            self._next_frame = now + (.033 if cast or self._motion.moving(now) else .066)
        return True

    def _room_cast(self, now):
        cast = self._cast
        return cast if self._active != "home" and cast and cast.ends_at + .1 > now else None

    def _kit(self, name):
        return self._texture(f"ui/kit/{name}.png")

    def _home_art(self, name):
        return self._kit(name) or self._texture(f"{name}.png")

    def _draw(self, snapshot, width, height):
        layout = self._layout(width, height)
        snapshot.translate(point(0, layout.top))
        snapshot.scale(layout.scale, layout.scale)
        fill(snapshot, 0, 0, layout.width, HEIGHT, PANEL)
        now = monotonic()
        cast = self._room_cast(now)
        if cast:
            self._draw_cast(snapshot, layout.width, cast, now)
        else:
            tracks = self._tracks or (None,)
            lane = TRACKS / len(tracks)
            for i, track in enumerate(tracks):
                self._draw_track(snapshot, layout.width, i * lane, lane, track)
        for index, (_, key, symbol) in enumerate(self._entries):
            if key != "home":
                x, _, cell, _ = layout.cell(index)
                self._draw_room(snapshot, key, symbol, x + cell / 2, cell, layout.icon)
        self._draw_home(snapshot, layout.center, now)

    def _draw_cast(self, snapshot, width, cast, now):
        height, x, y = 24, 8, 5
        span = width - x * 2
        remaining = _clamp((cast.ends_at - now) / cast.duration)
        progress = remaining if cast.channel else 1 - remaining
        bounds = Gsk.RoundedRect()
        bounds.init_from_rect(rect(x, y, span, height), height / 2)
        snapshot.push_rounded_clip(bounds)
        fill(snapshot, x, y, span, height, (8, 6, 4))
        fill(snapshot, x + 2, y + 2, (span - 4) * progress, height - 4,
             (102, 153, 202) if cast.channel else (193, 155, 83))
        snapshot.append_border(bounds, [1.5] * 4, [color(BRONZE)] * 4)
        snapshot.pop()
        name_left, name_right = 22, width / 2 - GAP_HALF - 14
        if name_right - name_left > height:
            snapshot.push_clip(rect(name_left, y, name_right - name_left, height))
            _label(self._canvas, snapshot, cast.name, (name_left + name_right) / 2, TRACKS / 2,
                   height * .76, (255, 255, 255))
            snapshot.pop()

    def _draw_track(self, snapshot, width, y, height, track):
        def at(fraction):
            fraction = _clamp(fraction)
            half = width / 2 - GAP_HALF
            return half * 2 * fraction + (2 * GAP_HALF if fraction > .5 else 0)

        ground = self._kit("track_ground")
        kind = "xp" if track is None else track.kind
        if track and kind == "xp" and track.rested > track.fill:
            kind = "rested"
        if ground is None:
            fill(snapshot, 0, y, width, height, (20, 18, 20))
            if track:
                fill(snapshot, 0, y + 2, at(track.fill), height - 4, TRACK_COLORS.get(kind, TRACK_COLORS["green"]))
            _border(snapshot, 0, y, width, height, EDGE, 1.5)
            return

        _ends(snapshot, ground, width, y, height)
        if track:
            if track.rested > track.fill and (prediction := self._kit("track_reach")):
                snapshot.push_clip(rect(0, y, at(track.rested), height))
                _ends(snapshot, prediction, width, y, height)
                snapshot.pop()
            if track.fill > 0:
                if ribbon := self._kit(f"track_{kind}") or self._kit("track_green"):
                    snapshot.push_clip(rect(0, y, at(track.fill), height))
                    _ends(snapshot, ribbon, width, y, height)
                    snapshot.pop()
                else:
                    fill(snapshot, 0, y + 2, at(track.fill), height - 4, TRACK_COLORS[kind])
        if self._kit("track_pip"):
            for segment in (1, 2, 3, 4, 6, 7, 8, 9):
                x = at(segment / 10) - 5
                fill(snapshot, x, y + 2, 10, height - 4, (10, 8, 6))
                for edge in (x, x + 8.5):
                    fill(snapshot, edge, y + 3, 1.5, height - 6, BRONZE)
        if frame := self._kit("track_frame"):
            _ends(snapshot, frame, width, y, height)
        else:
            _border(snapshot, 0, y, width, height, EDGE, 1.5)
        if track and track.rested > track.fill:
            x = at(track.rested)
            marker = polygon((x - 7, y - 2), (x + 7, y - 2), (x, y + 9))
            snapshot.append_fill(marker, Gsk.FillRule.WINDING, color((90, 150, 255)))
            snapshot.append_stroke(marker, Gsk.Stroke.new(1.5), color((10, 20, 60)))

    def _draw_room(self, snapshot, key, symbol, x, cell, size):
        if size <= 0:
            return
        control = self.buttons[key]
        pressed = self._active == key or bool(control.get_state_flags() & Gtk.StateFlags.ACTIVE)
        y = TRACKS + BUTTONS / 2
        if pressed:
            left, top = x - cell / 2 + 6, y - size / 2 - 6
            outline = Gsk.RoundedRect()
            outline.init_from_rect(rect(left, top, cell - 12, size + 14), 12)
            snapshot.push_rounded_clip(outline)
            fill(snapshot, left, top, cell - 12, size + 14, (8, 6, 4))
            snapshot.pop()
            _border(snapshot, left, top, cell - 12, size + 14, EDGE, 2, 12)
            fill(snapshot, left + 10, top, cell - 32, 2, (0, 0, 0))
            x, y = x + 2, y + 3

        if key not in self._room_art:
            radial = self._kit(f"ricon_{key}")
            self._room_art[key] = radial is not None, radial or self._kit(f"icon_{key}")
        radial, image = self._room_art[key]
        if image:
            w = h = size
            if radial:
                fit = size * .92 / max(image.get_width(), image.get_height())
                w, h = fit * image.get_width(), fit * image.get_height()
            snapshot.push_color_matrix(_gain(.82 if pressed else .7), Graphene.Vec4().init(0, 0, 0, 0))
            _paint(snapshot, image, x - w / 2, y - h / 2, w, h, 1. if control.is_sensitive() else .52)
            snapshot.pop()
            if not radial and not pressed and key != "quests":
                _border(snapshot, x - w / 2, y - h / 2, w, h, EDGE, 1.5)
        elif key == "macros":
            _disc(snapshot, x, y, size * .92 * .52, (14, 11, 8) if pressed else (27, 22, 16),
                  EDGE if pressed else (150, 122, 72), 2.5)
            _label(self._canvas, snapshot, "?", x, y, size * .55, GOLD)
        else:
            ink = GOLD if pressed else (179, 164, 138) if control.is_sensitive() else (143, 129, 104)
            _stroke_icon(self._canvas, snapshot, key, symbol, x, y, (size - 8) * 20 / 46, ink)

    def _light(self, snapshot, base, flare, weight, now):
        bounds = rect(0, 0, HOME, HOME)
        snapshot.push_mask(Gsk.MaskMode.ALPHA)
        snapshot.append_texture(base, bounds)
        snapshot.pop()
        snapshot.push_blend(Gsk.BlendMode.SCREEN)
        t = now % 64
        for scale, u, v in ((1., 18 * t, 8 * t), (.7, -10 * t, 14 * t)):
            pixels_per_unit = flare.get_width() * scale / HOME
            w, h = self._noise.get_width() / pixels_per_unit, self._noise.get_height() / pixels_per_unit
            cell = rect((-u / pixels_per_unit) % w - w, (-v / pixels_per_unit) % h - h, w, h)
            snapshot.push_opacity(min(1., weight))
            snapshot.push_mask(Gsk.MaskMode.LUMINANCE)
            snapshot.push_repeat(bounds, cell)
            snapshot.append_texture(self._noise, cell)
            snapshot.pop()
            snapshot.pop()
            if weight > 1.:
                snapshot.push_color_matrix(_gain(weight), Graphene.Vec4().init(0, 0, 0, 0))
            snapshot.append_texture(flare, bounds)
            if weight > 1.:
                snapshot.pop()
            snapshot.pop()
            snapshot.pop()
            snapshot.pop()
        snapshot.pop()

    def _face(self, snapshot, base, flare, weight, now, flow=None):
        bounds = rect(0, 0, HOME, HOME)
        if flow is not None:
            frame = round(64 * flow)
            if frame not in self._reveal:
                values = bytes(round(255 * _clamp(4 * (1.25 * frame / 64 - g / 255))) for g in range(256))
                self._reveal[frame] = Gdk.MemoryTexture.new(HOME, HOME, Gdk.MemoryFormat.A8,
                                                            GLib.Bytes.new(self._arrival.translate(values)), HOME)
            snapshot.push_mask(Gsk.MaskMode.ALPHA)
            snapshot.append_texture(self._reveal[frame], bounds)
            snapshot.pop()
        if weight > .004:
            snapshot.push_blend(Gsk.BlendMode.SCREEN)
            snapshot.append_texture(base, bounds)
            snapshot.pop()
            self._light(snapshot, base, flare, weight, now)
            snapshot.pop()
        else:
            snapshot.append_texture(base, bounds)
        if flow is not None:
            snapshot.pop()

    def _draw_home(self, snapshot, center, now):
        red, b = self._motion.back(now)
        gold, gain = self._motion.gold(now)
        push = self._motion.push(now)
        snapshot.save()
        snapshot.translate(point(center - RADIUS, 0))
        if push > 0:
            anchor = RADIUS + 2 * push
            snapshot.translate(point(RADIUS, anchor))
            snapshot.scale(1 - .08 * push, 1 - .08 * push)
            snapshot.translate(point(-RADIUS, -anchor))

        blue_base, blue_flare = self._live_art["blue"]
        red_base, red_flare = self._live_art["red"]
        gold_base, gold_flare = self._live_art["gold"]
        if blue_base and blue_flare and self._noise:
            if gold_base is None or gold_flare is None:
                gold = 0.
            self._face(snapshot, blue_base, blue_flare, (1 - gold) * gain, now)
            if red > .004 and red_base and red_flare:
                self._face(snapshot, red_base, red_flare, (1 - gold) * gain, now, flow=red if red < .996 else None)
            if gold > .004:
                snapshot.push_opacity(gold)
                self._face(snapshot, gold_base, gold_flare, gain, now)
                snapshot.pop()
        elif stone := self._home_art("home_stone_rough_b" if self._motion.red else "home_stone_rough"):
            _paint(snapshot, stone, 0, 0, HOME, HOME)
        else:
            _disc(snapshot, RADIUS, RADIUS, RADIUS - 1, PANEL, BRONZE, 2)
            _disc(snapshot, RADIUS, RADIUS, 62.5, (70, 54, 26), BRONZE, 3)
            if b == 0:
                _stroke_icon(self._canvas, snapshot, "home", "", RADIUS, RADIUS, 50.3, GOLD)

        if push > 0:
            stops = []
            for offset, alpha in ((0., 0.), (.62, 0.), (1., .59 * push)):
                stop = Gsk.ColorStop()
                stop.offset = offset
                stop.color = color(0, alpha)
                stops.append(stop)
            snapshot.push_fill(circle(RADIUS, RADIUS, RADIUS), Gsk.FillRule.WINDING)
            snapshot.append_radial_gradient(rect(0, 0, HOME, HOME), point(RADIUS, RADIUS * .65),
                                            RADIUS, RADIUS * 1.25, 0, 1, stops)
            snapshot.pop()
        if b > 0:
            self._draw_b(snapshot, b)
        snapshot.restore()

    def _draw_b(self, snapshot, alpha):
        x, y = RADIUS * .43, RADIUS * 1.49
        size = RADIUS * .69 * (.85 + .15 * alpha)
        if glyph := self._kit("pad_rev_b"):
            _paint(snapshot, glyph, x - size / 2, y - size / 2, size, size, alpha)
            return
        _disc(snapshot, x, y, size * .36, (35, 28, 23), BRONZE, 1.5, alpha)
        _label(self._canvas, snapshot, "B", x, y, size * .53, (232, 220, 192), alpha)
