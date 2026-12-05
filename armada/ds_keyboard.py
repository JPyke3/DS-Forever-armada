"""DS Forever's lower sign-in keyboard: key events only, never a text field."""

from collections.abc import Callable
from dataclasses import dataclass
from enum import Enum, auto
from typing import Literal, NamedTuple

if __package__:
    from .rendering import color, fill, gradient, point, rect
else:
    from rendering import color, fill, gradient, point, rect
from gi.repository import GLib, Gsk, Gtk, Pango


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


def _rounded(box, radius):
    outline = Gsk.RoundedRect()
    outline.init_from_rect(rect(*box), radius)
    return outline


def _plate(snapshot, box, radius, top, bottom, edge, alpha=1, line=2):
    snapshot.push_rounded_clip(_rounded(box, radius))
    gradient(snapshot, *box, [(0., color(top)), (1., color(bottom))])
    snapshot.pop()
    _outline(snapshot, box, radius, edge, alpha, line)


def _outline(snapshot, box, radius, ink, alpha, line):
    outline = _rounded(box.inset(-line / 2), radius + line / 2)
    snapshot.append_border(outline, [line] * 4, [color(ink, alpha)] * 4)


def _label(widget, snapshot, text, rect, size, ink, glyph=None):
    layout = widget.create_pango_layout(text)
    font = Pango.FontDescription.from_string("Friz Quadrata TT, Sans")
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
        _plate(snapshot, cap.inset(2), badge * 0.23, 0x292725, 0x101010, 0xbdb4a5, 0.8)
        _label(widget, snapshot, glyph, cap, badge * 0.42, 0xe8dcc0)
    y = rect.y + (rect.h - h) / 2
    snapshot.save()
    snapshot.translate(point(x + badge + gap, y))
    snapshot.save()
    snapshot.translate(point(1, 2))
    snapshot.append_layout(layout, color(0, .75))
    snapshot.restore()
    snapshot.append_layout(layout, color(ink))
    snapshot.restore()


def _keycap(widget, snapshot, box, text, mod=False, on=False, down=False, glyph=None, locked=False):
    radius = box.h * 0.14
    shadow = box._replace(y=box.y + 4)
    snapshot.push_rounded_clip(_rounded(shadow, radius))
    fill(snapshot, *shadow, 0x080808)
    snapshot.pop()
    if down:
        box = box._replace(y=box.y + 3, h=box.h - 3)
    top, bottom = (0x282624, 0x1a1918) if mod else (0x3e3c3a, 0x2c2a28)
    _plate(snapshot, box, radius, top, bottom, 0xffffff, 70 / 255)
    snapshot.append_color(color(0xffffff, 70 / 255), rect(box.x + radius, box.y + .5, box.w - 2 * radius, 2))
    ink = _GOLD if on else 0xffffff
    if text == "Enter":
        _label(widget, snapshot, "↵", box._replace(h=box.h * 0.9), box.h * 0.39, ink, glyph)
        _label(widget, snapshot, text, _Rect(box.x, box.y + box.h * 0.72, box.w, box.h * 0.25), box.h * 0.20, ink)
    elif text:
        size = box.h * (0.44 if len(text) == 1 else 0.30)
        _label(widget, snapshot, text, box, size, ink, glyph)
    if locked:
        fill(snapshot, box.x + box.w * 0.45, box.y + box.h * 0.68, box.w * 0.34, 3, _GOLD)


def _focus(snapshot, box):
    snapshot.push_rounded_clip(_rounded(box, box.h * 0.14))
    gradient(snapshot, *box, [(stop, color(0xe2aa50, alpha)) for stop, alpha in ((0, .04), (.5, .32), (1, .04))])
    snapshot.pop()
    _outline(snapshot, box.inset(-5), 8, _GOLD, 70 / 255, 8)
    _outline(snapshot, box.inset(-5), 8, _GOLD, 1, 3.5)


class DSKeyboard(Gtk.Widget):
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
        hit = self._drag_hit(dx, dy)
        if hit != self._held:
            self._held = hit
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

    def do_snapshot(self, snapshot):
        width, height = self.get_width(), self.get_height()
        geometry = _geometry(width, height, self._rows)
        if geometry is None:
            return
        scale, board, tab, close, places = geometry
        fill(snapshot, 0, 0, width, height, _INK)
        snapshot.scale(scale, scale)
        _plate(snapshot, tab, 8, 0x382c1a, 0x211a11, 0xc8aa6e)
        _label(self, snapshot, "Keyboard", tab, 32, _GOLD)
        down = self._held == "close"
        _plate(snapshot, close, 8, 0x6b100a if down else 0x9c261b, 0x390c06, 0xc8aa6e)
        _label(self, snapshot, "Close", close, 32, _GOLD)
        if self._count:
            _label(self, snapshot, "•" * min(self._count, 32), _Rect(0, 116, width / scale, board.y - 116), 44, _GOLD)
        _plate(snapshot, board, 14, 0x060606, 0x060606, 0x3c3428)
        flash, text = self._flash or (None, "")
        if isinstance(self._held, tuple):
            value = self._at(self._held)
            if isinstance(value, str) and len(value) == 1 and value != " ":
                flash, text = self._held, self._typed(value)
        for row, rects in enumerate(places):
            for col, box in enumerate(rects):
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
                _keycap(self, snapshot, box, label, mod, on, pos == flash or pos == self._held, _GLYPHS.get(value), locked)
                if pos == self._cursor:
                    _focus(snapshot, box)
        if flash is not None:
            row, col = flash
            key = places[row][col]
            w, h = max(key.w * 1.45, key.h * 1.1), key.h * 1.35
            x = max(board.x + 4, min(key.x + (key.w - w) / 2, board.x + board.w - 4 - w))
            y = max(board.y + 2, key.y - h + key.h * 0.30)
            bubble = _Rect(x, y, w, h)
            shadow = bubble._replace(x=x + 3, y=y + 6)
            snapshot.push_rounded_clip(_rounded(shadow, h * 0.16))
            snapshot.append_color(color(0, 150 / 255), rect(*shadow))
            snapshot.pop()
            _keycap(self, snapshot, bubble, "")
            _outline(snapshot, bubble, h * 0.14, _GOLD, 1, 3)
            _label(self, snapshot, text, bubble, h * 0.52, 0xffffff)
