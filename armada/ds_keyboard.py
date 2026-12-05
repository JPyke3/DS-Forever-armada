"""DS Forever's lower sign-in keyboard: key events only, never a text field."""

from collections.abc import Callable
from dataclasses import dataclass
from enum import Enum, auto
from math import pi
from typing import Literal, NamedTuple

import cairo
import gi

gi.require_versions({"Gtk": "4.0", "PangoCairo": "1.0"})
from gi.repository import GLib, Gtk, Pango, PangoCairo


Action = Literal["backspace", "tab", "enter"]


class _Mode(Enum):
    SHIFT = auto()
    PAGE = auto()


class _Shift(Enum):
    OFF = auto()
    ONCE = auto()
    LOCK = auto()


@dataclass(frozen=True)
class _Key:
    value: str | _Mode
    units: float = 1


def _chars(text):
    return tuple(_Key(char) for char in text)


_PAGE = _Key(_Mode.PAGE, 1.5)
_SHIFT = _Key(_Mode.SHIFT, 1.5)
_BACK = _Key("backspace", 1.5)
_TAB = _Key("tab", 2)
_ENTER = _Key("enter", 1.5)
_LETTERS = (
    (0, _chars("1234567890")),
    (0, _chars("qwertyuiop")),
    (0.5, _chars("asdfghjkl")),
    (0, (_SHIFT, *_chars("zxcvbnm"), _BACK)),
    (0, (_PAGE, _TAB, _Key(","), _Key(" ", 3), _Key("."), _ENTER)),
)
_SYMBOLS = (
    (0, _chars("1234567890")),
    (0, _chars("!@#$%^&*()")),
    (0, _chars("-_=+[]{}\\'")),
    (0, (_Key("`", 1.5), *_chars('~"/:;<|'), _BACK)),
    (0, (_PAGE, _TAB, *_chars("?>"), _Key(" ", 2), _Key("."), _ENTER)),
)
_ACTION_KEYS = {"backspace": "⌫", "tab": "Tab", "enter": "Enter"}
_GLYPHS = {"backspace": "LT", "tab": "X", "enter": "≡", " ": "Y", _Mode.SHIFT: "RT"}
_PAD_KEYS = {"PAD4": " ", "PADLTRIGGER": "backspace", "PADRTRIGGER": _Mode.SHIFT,
             "PADFORWARD": "enter", "PAD3": "tab"}
_INK = 0x0e0b08
_GOLD = 0xffd100


class _Rect(NamedTuple):
    x: float
    y: float
    w: float
    h: float

    def contains(self, x, y):
        return self.x <= x < self.x + self.w and self.y <= y < self.y + self.h

    def inset(self, pad):
        return _Rect(self.x + pad, self.y + pad, self.w - 2 * pad, self.h - 2 * pad)


def _geometry(width, height, rows):
    scale = min(1, width / 1240, height / 1080)
    if scale <= 0:
        return None
    w, h = width / scale, height / scale
    board = _Rect(6, h - 780, w - 12, 776)
    tab = _Rect(w / 2 - 360, 18, 350, 80)
    close = _Rect(w - 200, 18, 160, 80)
    inset, gap = 16, 8
    unit = (board.w - 2 * inset - 9 * gap) / 10
    key_h = (board.h - 2 * inset - 4 * gap) / 5
    places = []
    for row, (lead, keys) in enumerate(rows):
        x = board.x + inset + lead * (unit + gap)
        y = board.y + inset + row * (key_h + gap)
        places.append([])
        for key in keys:
            key_w = (unit + gap) * key.units - gap
            places[row].append(_Rect(x, y, key_w, key_h))
            x += key_w + gap
    return scale, board, tab, close, places


def _centres(row):
    lead, keys = row
    total = 2 * lead + sum(key.units for key in keys)
    x = lead
    for key in keys:
        yield (x + key.units / 2) / total
        x += key.units


def _rgb(color):
    return tuple(((color >> shift) & 255) / 255 for shift in (16, 8, 0))


def _rounded(cr, rect, radius):
    x, y, w, h = rect
    cr.new_path()
    cr.arc(x + w - radius, y + radius, radius, -pi / 2, 0)
    cr.arc(x + w - radius, y + h - radius, radius, 0, pi / 2)
    cr.arc(x + radius, y + h - radius, radius, pi / 2, pi)
    cr.arc(x + radius, y + radius, radius, pi, 3 * pi / 2)
    cr.close_path()


def _plate(cr, rect, radius, top, bottom, edge, alpha=1, line=2):
    _rounded(cr, rect, radius)
    gradient = cairo.LinearGradient(0, rect.y, 0, rect.y + rect.h)
    gradient.add_color_stop_rgb(0, *_rgb(top))
    gradient.add_color_stop_rgb(1, *_rgb(bottom))
    cr.set_source(gradient)
    cr.fill_preserve()
    cr.set_source_rgba(*_rgb(edge), alpha)
    cr.set_line_width(line)
    cr.stroke()


def _outline(cr, rect, radius, color, alpha, line):
    _rounded(cr, rect, radius)
    cr.set_source_rgba(*_rgb(color), alpha)
    cr.set_line_width(line)
    cr.stroke()


def _label(cr, text, rect, size, color, glyph=None):
    layout = PangoCairo.create_layout(cr)
    font = Pango.FontDescription.from_string("Friz Quadrata TT, Sans")
    layout.set_text(text, -1)
    badge = rect.h * 0.40 if glyph else 0
    gap = 8 if glyph else 0
    while True:
        font.set_absolute_size(size * Pango.SCALE)
        layout.set_font_description(font)
        w, h = layout.get_pixel_size()
        if w <= rect.w - 24 - badge - gap or size <= 14:
            break
        size -= 1
    x = rect.x + (rect.w - w - badge - gap) / 2
    if glyph:
        cap = _Rect(x, rect.y + (rect.h - badge) / 2, badge, badge)
        _plate(cr, cap.inset(2), badge * 0.23, 0x292725, 0x101010, 0xbdb4a5, 0.8)
        _label(cr, glyph, cap, badge * 0.42, 0xe8dcc0)
    y = rect.y + (rect.h - h) / 2
    cr.move_to(x + badge + gap + 1, y + 2)
    cr.set_source_rgba(0, 0, 0, 0.75)
    PangoCairo.show_layout(cr, layout)
    cr.move_to(x + badge + gap, y)
    cr.set_source_rgb(*_rgb(color))
    PangoCairo.show_layout(cr, layout)


def _keycap(cr, rect, text, mod=False, on=False, down=False, glyph=None, locked=False):
    radius = rect.h * 0.14
    _rounded(cr, rect._replace(y=rect.y + 4), radius)
    cr.set_source_rgb(*_rgb(0x080808))
    cr.fill()
    if down:
        rect = rect._replace(y=rect.y + 3, h=rect.h - 3)
    top, bottom = (0x282624, 0x1a1918) if mod else (0x3e3c3a, 0x2c2a28)
    _plate(cr, rect, radius, top, bottom, 0xffffff, 70 / 255)
    cr.move_to(rect.x + radius, rect.y + 1.5)
    cr.line_to(rect.x + rect.w - radius, rect.y + 1.5)
    cr.stroke()
    ink = _GOLD if on else 0xffffff
    if text == "Enter":
        _label(cr, "↵", rect._replace(h=rect.h * 0.9), rect.h * 0.39, ink, glyph)
        _label(cr, text, _Rect(rect.x, rect.y + rect.h * 0.72, rect.w, rect.h * 0.25), rect.h * 0.20, ink)
    elif text:
        size = rect.h * (0.44 if len(text) == 1 else 0.30)
        _label(cr, text, rect, size, ink, glyph)
    if locked:
        cr.set_source_rgb(*_rgb(_GOLD))
        cr.rectangle(rect.x + rect.w * 0.45, rect.y + rect.h * 0.68, rect.w * 0.34, 3)
        cr.fill()


def _focus(cr, rect):
    _rounded(cr, rect, rect.h * 0.14)
    glow = cairo.LinearGradient(0, rect.y, 0, rect.y + rect.h)
    for stop, alpha in ((0, 0.04), (0.5, 0.32), (1, 0.04)):
        glow.add_color_stop_rgba(stop, *_rgb(0xe2aa50), alpha)
    cr.set_source(glow)
    cr.fill()
    _outline(cr, rect.inset(-5), 8, _GOLD, 70 / 255, 8)
    _outline(cr, rect.inset(-5), 8, _GOLD, 1, 3.5)


class DSKeyboard(Gtk.DrawingArea):
    """Place on the lower display. The host handles transport and removes it on close.

    on_text receives one Unicode str per printable key, including Space. The
    upstream sign-in layout offers printable US ASCII. on_action receives a
    backspace, tab or enter intent, regardless of the game field's contents.
    """

    def __init__(self, on_text: Callable[[str], None], on_action: Callable[[Action], None],
                 on_close: Callable[[], None]):
        super().__init__(hexpand=True, vexpand=True)
        self._on_text, self._on_action, self._on_close = on_text, on_action, on_close
        self._symbols = False
        self._shift = _Shift.OFF
        self._cursor = (2, 0)
        self._count = 0
        self._origin = None
        self._held = None
        self._flash = None
        self._flash_serial = 0
        self.set_draw_func(self._draw)
        drag = Gtk.GestureDrag(button=1)
        drag.connect("drag-begin", self._drag_begin)
        drag.connect("drag-update", self._drag_update)
        drag.connect("drag-end", self._drag_end)
        drag.connect("cancel", self._drag_cancel)
        self.add_controller(drag)

    @property
    def _rows(self):
        return _SYMBOLS if self._symbols else _LETTERS

    def press(self, button: str) -> bool:
        """Handle an upstream PAD button name. Return false for unmapped buttons."""
        row, col = self._cursor
        if button in ("PADDLEFT", "PADDRIGHT"):
            step = -1 if button == "PADDLEFT" else 1
            self._cursor = row, (col + step) % len(self._rows[row][1])
        elif button in ("PADDUP", "PADDDOWN"):
            step = -1 if button == "PADDUP" else 1
            target = min(max(0, row + step), len(self._rows) - 1)
            self._cursor = target, self._nearest(target, tuple(_centres(self._rows[row]))[col])
        elif button == "PAD1":
            self._activate_at(self._cursor, flash=True)
        elif button == "PAD2":
            self._on_close()
        elif button in _PAD_KEYS:
            self._activate(_PAD_KEYS[button])
        else:
            return False
        self.queue_draw()
        return True

    def _nearest(self, row, x):
        return min(enumerate(_centres(self._rows[row])), key=lambda item: (round(abs(item[1] - x), 6), item[0]))[0]

    def _typed(self, value):
        return value.upper() if self._shift != _Shift.OFF else value

    def _activate(self, value):
        if value == _Mode.SHIFT:
            self._shift = {_Shift.OFF: _Shift.ONCE, _Shift.ONCE: _Shift.LOCK, _Shift.LOCK: _Shift.OFF}[self._shift]
        elif value == _Mode.PAGE:
            row, col = self._cursor
            x = tuple(_centres(self._rows[row]))[col]
            self._symbols = not self._symbols
            self._cursor = row, self._nearest(row, x)
            self._flash = None
        elif value in _ACTION_KEYS:
            self._count = max(0, self._count - 1) if value == "backspace" else 0
            self._on_action(value)
        else:
            text = self._typed(value)
            self._count += 1
            if self._shift == _Shift.ONCE and value != " ":
                self._shift = _Shift.OFF
            self._on_text(text)

    def _at(self, position):
        row, col = position
        return self._rows[row][1][col].value

    def _activate_at(self, position, flash=False):
        self._cursor = position
        value = self._at(position)
        if flash and isinstance(value, str) and len(value) == 1 and value != " ":
            self._flash = position, self._typed(value)
            self._flash_serial += 1
            GLib.timeout_add(160, self._clear_flash, self._flash_serial)
        else:
            self._flash = None
        self._activate(value)

    def _clear_flash(self, serial):
        if serial == self._flash_serial:
            self._flash = None
            self.queue_draw()
        return GLib.SOURCE_REMOVE

    def _hit(self, x, y):
        geometry = _geometry(self.get_width(), self.get_height(), self._rows)
        if geometry is None:
            return None
        scale, _, _, close, places = geometry
        x, y = x / scale, y / scale
        if close.contains(x, y):
            return "close"
        return next(((row, col) for row, rects in enumerate(places) for col, rect in enumerate(rects)
                     if rect.contains(x, y)), None)

    def _drag_begin(self, _, x, y):
        self._flash = None
        self._origin = x, y
        self._held = self._hit(x, y)
        self.queue_draw()

    def _drag_hit(self, dx, dy):
        if self._origin is not None:
            x, y = self._origin
            return self._hit(x + dx, y + dy)
        return None

    def _drag_update(self, _, dx, dy):
        self._held = self._drag_hit(dx, dy)
        self.queue_draw()

    def _drag_end(self, _, dx, dy):
        hit = self._drag_hit(dx, dy)
        self._drag_cancel()
        if hit == "close":
            self._on_close()
        elif hit is not None:
            self._activate_at(hit)

    def _drag_cancel(self, *_):
        self._origin = None
        self._held = None
        self.queue_draw()

    def _draw(self, _, cr, width, height):
        geometry = _geometry(width, height, self._rows)
        if geometry is None:
            return
        scale, board, tab, close, places = geometry
        cr.set_source_rgb(*_rgb(_INK))
        cr.paint()
        cr.scale(scale, scale)
        _plate(cr, tab, 8, 0x382c1a, 0x211a11, 0xc8aa6e)
        _label(cr, "Keyboard", tab, 32, _GOLD)
        down = self._held == "close"
        _plate(cr, close, 8, 0x6b100a if down else 0x9c261b, 0x390c06, 0xc8aa6e)
        _label(cr, "Close", close, 32, _GOLD)
        if self._count:
            _label(cr, "•" * min(self._count, 32), _Rect(0, 116, width / scale, board.y - 116), 44, _GOLD)
        _plate(cr, board, 14, 0x060606, 0x060606, 0x3c3428)
        flash, text = self._flash or (None, "")
        if isinstance(self._held, tuple):
            value = self._at(self._held)
            if isinstance(value, str) and len(value) == 1 and value != " ":
                flash, text = self._held, self._typed(value)
        for row, rects in enumerate(places):
            for col, rect in enumerate(rects):
                pos = row, col
                value = self._at(pos)
                locked = value == _Mode.SHIFT and self._shift == _Shift.LOCK
                on = (value == _Mode.SHIFT and self._shift != _Shift.OFF) or (value == _Mode.PAGE and self._symbols)
                if value == _Mode.SHIFT:
                    label = "Shift"
                elif value == _Mode.PAGE:
                    label = "abc" if self._symbols else "?123"
                elif value == " ":
                    label = "Space"
                else:
                    label = _ACTION_KEYS.get(value, self._typed(value))
                mod = isinstance(value, _Mode) or value in _ACTION_KEYS
                _keycap(cr, rect, label, mod, on, pos == flash or pos == self._held, _GLYPHS.get(value), locked)
                if pos == self._cursor:
                    _focus(cr, rect)
        if flash is not None:
            row, col = flash
            key = places[row][col]
            w, h = max(key.w * 1.45, key.h * 1.1), key.h * 1.35
            x = max(board.x + 4, min(key.x + (key.w - w) / 2, board.x + board.w - 4 - w))
            y = max(board.y + 2, key.y - h + key.h * 0.30)
            bubble = _Rect(x, y, w, h)
            _rounded(cr, bubble._replace(x=x + 3, y=y + 6), h * 0.16)
            cr.set_source_rgba(0, 0, 0, 150 / 255)
            cr.fill()
            _keycap(cr, bubble, "")
            _outline(cr, bubble, h * 0.14, _GOLD, 1, 3)
            _label(cr, text, bubble, h * 0.52, 0xffffff)
