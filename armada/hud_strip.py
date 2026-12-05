"""The companion's permanent Classic room strip."""

from math import ceil, cos, exp, hypot, pi, sin
from time import monotonic

import cairo
import gi

gi.require_version("PangoCairo", "1.0")
from gi.repository import Gdk, Gtk, Pango, PangoCairo

if __package__:
    from .hud_pages import module_ease
else:
    from hud_pages import module_ease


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


class _Canvas(Gtk.DrawingArea):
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


def _ink(cr, color, alpha=1.):
    cr.set_source_rgba(*(channel / 255 for channel in color), alpha)


def _rect(cr, x, y, w, h, color):
    cr.rectangle(x, y, w, h)
    _ink(cr, color)
    cr.fill()


def _surface(pixbuf):
    if pixbuf is None:
        return None
    image = cairo.ImageSurface(cairo.FORMAT_ARGB32, pixbuf.get_width(), pixbuf.get_height())
    cr = cairo.Context(image)
    Gdk.cairo_set_source_pixbuf(cr, pixbuf, 0, 0)
    cr.paint()
    return image


def _dim(image, gain):
    result = cairo.ImageSurface(cairo.FORMAT_ARGB32, image.get_width(), image.get_height())
    cr = cairo.Context(result)
    cr.set_source_surface(image)
    cr.paint()
    cr.set_operator(cairo.OPERATOR_ATOP)
    cr.set_source_rgba(0, 0, 0, 1 - gain)
    cr.paint()
    return result


def _paint(cr, image, x, y, w, h, alpha=1., source_x=0, source_width=None):
    source_width = image.get_width() if source_width is None else source_width
    cr.save()
    cr.translate(x, y)
    cr.rectangle(0, 0, w, h)
    cr.clip()
    cr.scale(w / source_width, h / image.get_height())
    cr.set_source_surface(image, -source_x, 0)
    cr.get_source().set_extend(cairo.EXTEND_PAD)
    cr.paint_with_alpha(alpha)
    cr.restore()


def _ends(cr, image, width, y, height):
    iw, ih = image.get_width(), image.get_height()
    cap = min(44, (iw - 1) // 2)
    cw = min(cap * height / ih, width / 2)
    if cw <= 0 or width <= 2 * cw:
        _paint(cr, image, 0, y, width, height)
        return
    _paint(cr, image, 0, y, cw, height, source_width=cap)
    _paint(cr, image, width - cw, y, cw, height, source_x=iw - cap, source_width=cap)
    _paint(cr, image, cw - .5, y, width - 2 * cw + 1, height, source_x=cap, source_width=iw - 2 * cap)


def _clamp(value):
    return max(0., min(1., value))


def _label(cr, text, x, y, size, color, alpha=1.):
    cr.select_font_face("Sans", cairo.FONT_SLANT_NORMAL, cairo.FONT_WEIGHT_BOLD)
    cr.set_font_size(size)
    ext = cr.text_extents(text)
    cr.move_to(x - ext.x_bearing - ext.width / 2, y - ext.y_bearing - ext.height / 2)
    _ink(cr, color, alpha)
    cr.show_text(text)
    cr.new_path()


def _round_rect(cr, x, y, width, height, radius):
    radius = min(radius, width / 2, height / 2)
    cr.new_sub_path()
    cr.arc(x + width - radius, y + radius, radius, -pi / 2, 0)
    cr.arc(x + width - radius, y + height - radius, radius, 0, pi / 2)
    cr.arc(x + radius, y + height - radius, radius, pi / 2, pi)
    cr.arc(x + radius, y + radius, radius, pi, 3 * pi / 2)
    cr.close_path()


def _stroke_icon(cr, key, symbol, x, y, size, color):
    cr.save()
    cr.new_path()
    cr.translate(x, y)
    cr.scale(size / 24, size / 24)
    cr.set_line_width(1.8)
    cr.set_line_cap(cairo.LINE_CAP_ROUND)
    cr.set_line_join(cairo.LINE_JOIN_ROUND)
    _ink(cr, color)
    if key == "map":
        cr.arc(0, 0, 10.8, 0, 2 * pi)
        cr.stroke()
        cr.move_to(3.4, -3.4)
        cr.line_to(1.3, 1.4)
        cr.line_to(-3.5, 3.5)
        cr.line_to(-1.4, -1.3)
        cr.close_path()
    elif key == "quests":
        cr.move_to(-2, -9)
        cr.line_to(2, -9)
        cr.line_to(1, 3)
        cr.line_to(-1, 3)
        cr.close_path()
        cr.new_sub_path()
        cr.arc(0, 7.5, 1.9, 0, 2 * pi)
    elif key == "bags":
        cr.move_to(-6.5, -4)
        cr.line_to(6.5, -4)
        cr.line_to(5.3, 8)
        cr.line_to(-5.3, 8)
        cr.close_path()
        cr.move_to(-3, -4)
        cr.curve_to(-3, -8, 3, -8, 3, -4)
    elif key == "talents":
        cr.move_to(0, 9)
        cr.line_to(0, 1)
        cr.line_to(-6, -5)
        cr.move_to(0, 1)
        cr.line_to(6, -5)
        for cx, cy in ((-6, -6), (6, -6), (0, 1)):
            cr.new_sub_path()
            cr.arc(cx, cy, 2.2, 0, 2 * pi)
    elif key == "settings":
        for i in range(8):
            cr.new_sub_path()
            a = i * pi / 4
            for radius, angle in ((7.2, a - .2), (10, a - .2), (10, a + .2), (7.2, a + .2)):
                cr.line_to(radius * cos(angle), radius * sin(angle))
        cr.new_sub_path()
        cr.arc(0, 0, 7.2, 0, 2 * pi)
        cr.new_sub_path()
        cr.arc(0, 0, 3, 0, 2 * pi)
    elif key == "home":
        cr.set_line_width(3.2)
        cr.move_to(-9, -1)
        cr.line_to(0, -9)
        cr.line_to(9, -1)
        cr.move_to(-7, -2)
        cr.line_to(-7, 8)
        cr.line_to(7, 8)
        cr.line_to(7, -2)
    else:
        layout = PangoCairo.create_layout(cr)
        layout.set_font_description(SYMBOL_FONT)
        layout.set_text(symbol, -1)
        if symbol and not layout.get_unknown_glyphs_count():
            ink, _ = layout.get_extents()
            cr.move_to(-(ink.x + ink.width / 2) / Pango.SCALE, -(ink.y + ink.height / 2) / Pango.SCALE)
            PangoCairo.show_layout(cr, layout)
            cr.new_path()
        else:
            cr.rectangle(-7, -8, 14, 16)
            cr.move_to(-3.5, -8)
            cr.line_to(-3.5, 8)
    cr.stroke()
    cr.restore()


def _arrival_field(noise):
    pixels = noise.get_pixels()
    stride = noise.get_rowstride()
    channels = noise.get_n_channels()
    nw, nh = noise.get_width(), noise.get_height()
    field = bytearray()
    for y in range(HOME):
        row = int(y * nh / (HOME * 1.6)) * stride
        for x in range(HOME):
            i = row + int(x * nw / (HOME * 1.6)) * channels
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
        self._images = {}
        self._room_art = {}
        self._tracks = ()
        self._cast = None
        self._active = "home"
        self._motion = _HomeMotion()
        self._next_frame = 0.
        self._tick_id = None

        self._canvas = _Canvas(can_target=False)
        self._canvas.set_draw_func(self._draw)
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
            color: tuple(self._home_image(f"home_live{suffix}_{layer}") for layer in ("base", "flare"))
            for color, suffix in (("blue", ""), ("red", "_red"), ("gold", "_gold"))
        }
        noise = self._home_pixbuf("home_live_noise")
        self._noise = _surface(noise)
        self._arrival = _arrival_field(noise) if noise else None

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
        if name not in self._images:
            self._images[name] = _surface(self._texture(f"ui/kit/{name}.png"))
        return self._images[name]

    def _home_pixbuf(self, name):
        return self._texture(f"ui/kit/{name}.png") or self._texture(f"{name}.png")

    def _home_image(self, name):
        if name not in self._images:
            self._images[name] = _surface(self._home_pixbuf(name))
        return self._images[name]

    def _draw(self, _area, cr, width, height):
        layout = self._layout(width, height)
        cr.translate(0, layout.top)
        cr.scale(layout.scale, layout.scale)
        _rect(cr, 0, 0, layout.width, HEIGHT, PANEL)
        now = monotonic()
        cast = self._room_cast(now)
        if cast:
            self._draw_cast(cr, layout.width, cast, now)
        else:
            tracks = self._tracks or (None,)
            lane = TRACKS / len(tracks)
            for i, track in enumerate(tracks):
                self._draw_track(cr, layout.width, i * lane, lane, track)
        for index, (_, key, symbol) in enumerate(self._entries):
            if key != "home":
                x, _, cell, _ = layout.cell(index)
                self._draw_room(cr, key, symbol, x + cell / 2, cell, layout.icon)
        self._draw_home(cr, layout.center)

    def _draw_cast(self, cr, width, cast, now):
        height, x, y = 24, 8, 5
        span = width - x * 2
        remaining = _clamp((cast.ends_at - now) / cast.duration)
        progress = remaining if cast.channel else 1 - remaining
        _rect(cr, x, y, span, height, (8, 6, 4))
        _rect(cr, x + 2, y + 2, (span - 4) * progress, height - 4,
              (102, 153, 202) if cast.channel else (193, 155, 83))
        cr.rectangle(x, y, span, height)
        cr.set_line_width(1.5)
        _ink(cr, BRONZE)
        cr.stroke()
        name_left, name_right = 22, width / 2 - GAP_HALF - 14
        if name_right - name_left > height:
            cr.save()
            cr.rectangle(name_left, y, name_right - name_left, height)
            cr.clip()
            _label(cr, cast.name, (name_left + name_right) / 2, TRACKS / 2, height * .76, (255, 255, 255))
            cr.restore()

    def _draw_track(self, cr, width, y, height, track):
        def at(fraction):
            fraction = _clamp(fraction)
            half = width / 2 - GAP_HALF
            return half * 2 * fraction + (2 * GAP_HALF if fraction > .5 else 0)

        ground = self._kit("track_ground")
        kind = "xp" if track is None else track.kind
        if track and kind == "xp" and track.rested > track.fill:
            kind = "rested"
        if ground is None:
            _rect(cr, 0, y, width, height, (20, 18, 20))
            if track:
                _rect(cr, 0, y + 2, at(track.fill), height - 4, TRACK_COLORS.get(kind, TRACK_COLORS["green"]))
            cr.rectangle(0, y, width, height)
            cr.set_line_width(1.5)
            _ink(cr, EDGE)
            cr.stroke()
            return

        _ends(cr, ground, width, y, height)
        if track:
            reach = track.rested if track.rested > track.fill else 0.
            for fraction, image in (
                (reach, self._kit("track_reach") if reach else None),
                (track.fill, self._kit(f"track_{kind}") or self._kit("track_green")),
            ):
                if image and fraction > 0:
                    cr.save()
                    cr.rectangle(0, y, at(fraction), height)
                    cr.clip()
                    _ends(cr, image, width, y, height)
                    cr.restore()
        if self._kit("track_pip"):
            for segment in (1, 2, 3, 4, 6, 7, 8, 9):
                x = at(segment / 10) - 5
                _rect(cr, x, y + 2, 10, height - 4, (10, 8, 6))
                for edge in (x, x + 8.5):
                    _rect(cr, edge, y + 3, 1.5, height - 6, BRONZE)
        if frame := self._kit("track_frame"):
            _ends(cr, frame, width, y, height)
        if track and track.rested > track.fill:
            x = at(track.rested)
            cr.move_to(x - 7, y - 2)
            cr.line_to(x + 7, y - 2)
            cr.line_to(x, y + 9)
            cr.close_path()
            _ink(cr, (90, 150, 255))
            cr.fill_preserve()
            _ink(cr, (10, 20, 60))
            cr.set_line_width(1.5)
            cr.stroke()

    def _draw_room(self, cr, key, symbol, x, cell, size):
        control = self.buttons[key]
        pressed = self._active == key or bool(control.get_state_flags() & Gtk.StateFlags.ACTIVE)
        y = TRACKS + BUTTONS / 2
        if pressed:
            _round_rect(cr, x - cell / 2 + 6, y - size / 2 - 6, cell - 12, size + 14, 12)
            _ink(cr, (8, 6, 4))
            cr.fill_preserve()
            cr.set_line_width(2)
            _ink(cr, EDGE)
            cr.stroke()
            cr.move_to(x - cell / 2 + 16, y - size / 2 - 5)
            cr.line_to(x + cell / 2 - 16, y - size / 2 - 5)
            _ink(cr, (0, 0, 0))
            cr.stroke()
            x, y = x + 2, y + 3

        if key not in self._room_art:
            radial = self._kit(f"ricon_{key}")
            image = radial or self._kit(f"icon_{key}")
            self._room_art[key] = (bool(radial), _dim(image, .7), _dim(image, .82)) if image else (False, None, None)
        radial, up, down = self._room_art[key]
        image = down if pressed else up
        if image:
            w = h = size
            if radial:
                fit = size * .92 / max(image.get_width(), image.get_height())
                w, h = fit * image.get_width(), fit * image.get_height()
            _paint(cr, image, x - w / 2, y - h / 2, w, h, 1. if control.is_sensitive() else .52)
            if not radial and not pressed and key != "quests":
                cr.rectangle(x - w / 2, y - h / 2, w, h)
                cr.set_line_width(1.5)
                _ink(cr, EDGE)
                cr.stroke()
        elif key == "macros":
            radius = size * .92 * .52
            cr.arc(x, y, radius, 0, 2 * pi)
            _ink(cr, (14, 11, 8) if pressed else (27, 22, 16))
            cr.fill_preserve()
            cr.set_line_width(2.5)
            _ink(cr, EDGE if pressed else (150, 122, 72))
            cr.stroke()
            _label(cr, "?", x, y, size * .55, GOLD)
        else:
            color = GOLD if pressed else (179, 164, 138) if control.is_sensitive() else (143, 129, 104)
            _stroke_icon(cr, key, symbol, x, y, (size - 8) * 20 / 46, color)

    def _light(self, cr, flare, weight, now):
        if weight <= .004:
            return
        t = now % 64
        pixel_scale = flare.get_width() / HOME
        for scale, u, v in ((1., 18 * t, 8 * t), (.7, -10 * t, 14 * t)):
            noise = cairo.SurfacePattern(self._noise)
            noise.set_matrix(cairo.Matrix(xx=pixel_scale * scale, yy=pixel_scale * scale, x0=u, y0=v))
            noise.set_extend(cairo.EXTEND_REPEAT)
            cr.push_group()
            _paint(cr, flare, 0, 0, HOME, HOME)
            cr.set_operator(cairo.OPERATOR_MULTIPLY)
            cr.set_source(noise)
            cr.paint()
            cr.pop_group_to_source()
            cr.set_operator(cairo.OPERATOR_ADD)
            for i in range(ceil(weight)):
                cr.paint_with_alpha(min(1., weight - i))
            cr.set_operator(cairo.OPERATOR_OVER)

    def _face(self, cr, base, flare, weight, now, flow=None):
        cr.save()
        cr.rectangle(0, 0, HOME, HOME)
        cr.clip()
        cr.push_group()
        _paint(cr, base, 0, 0, HOME, HOME)
        self._light(cr, flare, weight, now)
        if weight > .004:
            cr.set_operator(cairo.OPERATOR_DEST_IN)
            _paint(cr, base, 0, 0, HOME, HOME)
        cr.pop_group_to_source()
        if flow is None:
            cr.paint()
        else:
            values = bytes(round(255 * _clamp(4 * (1.25 * flow - g / 255))) for g in range(256))
            row = self._arrival.translate(values)
            mask = cairo.ImageSurface.create_for_data(bytearray(row), cairo.FORMAT_A8, HOME, HOME, HOME)
            cr.mask_surface(mask)
        cr.restore()

    def _draw_home(self, cr, center):
        now = monotonic()
        red, b = self._motion.back(now)
        gold, gain = self._motion.gold(now)
        push = self._motion.push(now)
        cr.save()
        cr.translate(center - RADIUS, 0)
        if push > 0:
            cr.translate(RADIUS, RADIUS + 2 * push)
            cr.scale(1 - .08 * push, 1 - .08 * push)
            cr.translate(-RADIUS, -(RADIUS + 2 * push))

        blue_base, blue_flare = self._live_art["blue"]
        red_base, red_flare = self._live_art["red"]
        gold_base, gold_flare = self._live_art["gold"]
        if blue_base and blue_flare and self._noise:
            if gold_base is None or gold_flare is None:
                gold = 0.
            self._face(cr, blue_base, blue_flare, (1 - gold) * gain, now)
            if red > .004 and red_base and red_flare:
                self._face(cr, red_base, red_flare, (1 - gold) * gain, now, flow=red if red < .996 else None)
            if gold > .004:
                _paint(cr, gold_base, 0, 0, HOME, HOME, alpha=gold)
                cr.save()
                cr.arc(RADIUS, RADIUS, RADIUS, 0, 2 * pi)
                cr.clip()
                self._light(cr, gold_flare, gold * gain, now)
                cr.restore()
        elif stone := self._home_image("home_stone_rough_b" if self._motion.red else "home_stone_rough"):
            _paint(cr, stone, 0, 0, HOME, HOME)
        else:
            cr.arc(RADIUS, RADIUS, RADIUS - 1, 0, 2 * pi)
            _ink(cr, PANEL)
            cr.fill_preserve()
            cr.set_line_width(2)
            _ink(cr, BRONZE)
            cr.stroke()
            cr.arc(RADIUS, RADIUS, 62.5, 0, 2 * pi)
            _ink(cr, (70, 54, 26))
            cr.fill_preserve()
            _ink(cr, BRONZE)
            cr.set_line_width(3)
            cr.stroke()
            if b == 0:
                _stroke_icon(cr, "home", "", RADIUS, RADIUS, 50.3, GOLD)

        if push > 0:
            shade = cairo.RadialGradient(RADIUS, RADIUS * .65, 0, RADIUS, RADIUS * .65, RADIUS * 1.25)
            shade.add_color_stop_rgba(.62, 0, 0, 0, 0)
            shade.add_color_stop_rgba(1, 0, 0, 0, .59 * push)
            cr.set_source(shade)
            cr.arc(RADIUS, RADIUS, RADIUS, 0, 2 * pi)
            cr.fill()
        if b > 0:
            self._draw_b(cr, b)
        cr.restore()

    def _draw_b(self, cr, alpha):
        x, y = RADIUS * .43, RADIUS * 1.49
        size = RADIUS * .69 * (.85 + .15 * alpha)
        if glyph := self._kit("pad_rev_b"):
            _paint(cr, glyph, x - size / 2, y - size / 2, size, size, alpha)
            return
        cr.arc(x, y, size * .36, 0, 2 * pi)
        _ink(cr, (35, 28, 23), alpha)
        cr.fill_preserve()
        _ink(cr, BRONZE, alpha)
        cr.set_line_width(1.5)
        cr.stroke()
        _label(cr, "B", x, y, size * .53, (232, 220, 192), alpha)
