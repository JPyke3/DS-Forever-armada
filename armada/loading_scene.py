"""Shared loading reveal for Armada's onboarding windows."""

from bisect import bisect_right
from collections import OrderedDict
from dataclasses import dataclass
from functools import cache, lru_cache
from math import cos, sin, tau
from pathlib import Path
from random import getrandbits
from struct import unpack
from sys import byteorder
from time import monotonic
from zipfile import ZipFile

import cairo
import gi
from PIL import Image, ImageStat

gi.require_version("Gtk", "4.0")
gi.require_foreign("cairo")
from gi.repository import GLib, Gtk


# The two windows look onto one canvas. The hinge is part of that canvas.
_TOP = (0, 0, 1920, 1080)
_BOTTOM = (340, 1220, 1240, 1080)
_SOLO = (0, 0, 1240, 1080)
_CANVAS = (1920, 2300)
_FRAME_MS = 33
_TOP_GAP = 0.4
_PATTERN_SCALE = 4000 / 280
_SOLO_SCALE = 0.55
_TRAVEL = 6.2
_EVERY = 5.6
_LEAD = 1.5
_TAIL = 0.55
_MOTES_PER_SECOND = 36
_MOTE_LIFE = 0.9
_BLUE = (0.25, 0.55, 1.0)
_WHITE = (1.0, 1.0, 1.0)
_BLACK = (0.0, 0.0, 0.0)
_PICTURE_ORDER = (7963776, 7963779, 7950679, 7963775, 7963777, 7963781, 7963782, 8423398)
_DIM = [int(0.8 * channel) for channel in range(256)] * 3


def _arrivals():
    times = [0.0]
    for i in range(256):
        e = max(0.0, ((i + 0.5) / 256 - 0.2) / 0.8)
        speed = 1 + 1.6 * e * e * (3 - 2 * e)
        times.append(times[-1] + _TRAVEL / 256 / speed)
    return times


_ARRIVALS = _arrivals()
_JOURNEY = _ARRIVALS[-1]
_SETTLED = _JOURNEY + 2.2 + 3.0 * 0.5
_KEEP_SETTLED = 1.5


def _along(elapsed):
    step = bisect_right(_ARRIVALS, elapsed) - 1
    if step >= len(_ARRIVALS) - 1:
        return 1.0
    left, right = _ARRIVALS[step:step + 2]
    return (step + (elapsed - left) / (right - left)) / 256


class _JavaRandom:
    """The APK's 48-bit generator keeps seeded passes and motes identical."""

    def __init__(self, seed):
        self.state = (seed ^ 0x5DEECE66D) & ((1 << 48) - 1)

    def bits(self, n):
        self.state = (self.state * 0x5DEECE66D + 11) & ((1 << 48) - 1)
        return self.state >> (48 - n)

    def fraction(self):
        return self.bits(24) / (1 << 24)


@dataclass(frozen=True)
class _Pass:
    number: int
    start: float
    solo: bool
    to_virtual: cairo.Matrix

    @property
    def scale(self):
        return _SOLO_SCALE if self.solo else 1.0

    def region(self, screen):
        if self.solo:
            return None if screen == "top" else _SOLO
        return _TOP if screen == "top" else _BOTTOM


class _Schedule:
    def __init__(self, seed, map_size):
        self.seed = seed
        self.map_size = map_size
        self.live = []
        self.next_number = 0
        self.next_start = -_LEAD

    def restart(self, now):
        self.next_start = min(self.next_start, now - _LEAD)

    def at(self, now, solo):
        skip = max(0, int((now - self.next_start) / _EVERY) - 3)
        self.next_start += skip * _EVERY
        self.next_number += skip
        while self.next_start <= now:
            number = self.next_number
            rng = _JavaRandom(self.seed * 1_000_003 + number * 7919)
            w, h = _SOLO[2:] if solo else _CANVAS
            cx = w * (0.5 + (rng.fraction() * 2 - 1) * 0.08)
            cy = h * (0.5 + (rng.fraction() * 2 - 1) * 0.08)
            angle = rng.fraction() * tau
            mirror = -1 if rng.bits(1) else 1
            factor = _PATTERN_SCALE * (_SOLO_SCALE if solo else 1.0)
            a, b = cos(angle) * factor, sin(angle) * factor
            center = self.map_size / 2
            matrix = cairo.Matrix(a * mirror, b * mirror, -b, a,
                                  cx - (a * mirror - b) * center, cy - (b * mirror + a) * center)
            self.live.append(_Pass(number, self.next_start, solo, matrix))
            self.next_number += 1
            self.next_start += _EVERY
        self.live = [p for p in self.live if now < p.start + _SETTLED + _KEEP_SETTLED]
        return self.live


class _Fields:
    def __init__(self):
        self.archive = ZipFile(Path(__file__).with_name("art") / "loading_fields.zip")
        self.size, self.last_light, self.last_tail, *head = unpack(">III402f", self.archive.read("head"))
        self.head = tuple(zip(head[::2], head[1::2]))

    @lru_cache(maxsize=8)
    def mask(self, kind, frame):
        pixels = bytearray(self.archive.read(f"{kind}/{frame}"))
        return cairo.ImageSurface.create_for_data(pixels, cairo.FORMAT_A8, self.size, self.size)

    def pattern(self, p, kind, frame):
        pattern = cairo.SurfacePattern(self.mask(kind, frame))
        matrix = cairo.Matrix(*p.to_virtual)
        if kind == "light":
            # The light math samples a grid point at its index. Cairo puts the sample at its pixel center.
            matrix.translate(-0.5, -0.5)
        matrix.invert()
        pattern.set_matrix(matrix)
        pattern.set_filter(cairo.FILTER_BILINEAR)
        return pattern

    def position(self, p, q):
        f = q * (len(self.head) - 1)
        i = min(int(f), len(self.head) - 2)
        x, y = self.head[i]
        nx, ny = self.head[i + 1]
        return p.to_virtual.transform_point(x + (nx - x) * (f - i), y + (ny - y) * (f - i))


@cache
def _fields():
    return _Fields()


@dataclass(frozen=True)
class _Picture:
    image: cairo.ImageSurface
    tint: tuple[float, float, float]


def _read_picture(path):
    try:
        with Image.open(path, formats=("PNG",)) as source:
            if max(source.size) > 4096:
                return None
            rgb = source.convert("RGB")
        rgb.thumbnail(_SOLO[2:], Image.Resampling.BILINEAR)
        w, h = rgb.size
        sample = rgb.transform((8, 8), Image.Transform.AFFINE, (w / 8, 0, 0, 0, h / 8, 0), Image.Resampling.BILINEAR)
        mean = ImageStat.Stat(sample).mean
        peak, base = max(max(mean), 0.255), min(mean)
        tint = [0.25 + 0.75 * (channel - base) / max(0.001 * peak, peak - base) for channel in mean]
        color = tuple(channel / max(tint) for channel in tint)
        raw = "BGRX" if byteorder == "little" else "XRGB"
        pixels = bytearray(rgb.point(_DIM).tobytes("raw", raw))
        return _Picture(cairo.ImageSurface.create_for_data(pixels, cairo.FORMAT_RGB24, w, h), color)
    except (OSError, ValueError, Image.DecompressionBombError):
        return None


@dataclass
class _Kept:
    image: cairo.ImageSurface
    through: int = -1


@dataclass(frozen=True)
class _Layer:
    pass_: _Pass
    elapsed: float
    picture: _Picture | None


def _view(cr, region, width, height):
    left, top, w, h = region
    cr.rectangle(0, 0, width, height)
    cr.clip()
    cr.scale(width / w, height / h)
    cr.translate(-left, -top)


def _paint(cr, layer, region, width, height):
    cr.save()
    _view(cr, region, width, height)
    p = layer.pass_
    canvas_w, canvas_h = _SOLO[2:] if p.solo else _CANVAS
    image = layer.picture.image
    iw, ih = image.get_width(), image.get_height()
    fit = max(canvas_w / iw, canvas_h / ih)
    source = cairo.SurfacePattern(image)
    source.set_matrix(cairo.Matrix(xx=1 / fit, yy=1 / fit, x0=(iw - canvas_w / fit) / 2, y0=(ih - canvas_h / fit) / 2))
    source.set_extend(cairo.EXTEND_PAD)
    source.set_filter(cairo.FILTER_BILINEAR)
    cr.set_source(source)
    fields = _fields()
    frame = fields.last_light if layer.elapsed >= _SETTLED else round(layer.elapsed * 1000 / _FRAME_MS)
    cr.mask(fields.pattern(p, "light", frame))
    cr.restore()


def _radial(cr, region, y_scale, x, y, radius, stops):
    left, top, w, h = region
    if not (left - radius < x < left + w + radius and top - radius * y_scale < y < top + h + radius * y_scale):
        return
    cr.save()
    cr.translate(x, y)
    cr.scale(1, y_scale)
    gradient = cairo.RadialGradient(0, 0, 0, 0, 0, radius)
    for at, tint, alpha in stops:
        gradient.add_color_stop_rgba(at, *tint, alpha)
    gradient.add_color_stop_rgba(1, *stops[-1][1], 0)
    cr.set_source(gradient)
    cr.arc(0, 0, radius, 0, tau)
    cr.fill()
    cr.restore()


def _spark(cr, layer, region, width, height):
    p, t = layer.pass_, layer.elapsed
    if t > _JOURNEY + _MOTE_LIFE:
        return
    cr.save()
    _view(cr, region, width, height)
    y_scale = (width / region[2]) / (height / region[3])
    tint = layer.picture.tint if layer.picture else _BLUE
    fields = _fields()
    has_head = t <= _JOURNEY
    if has_head:
        q = _along(t)
        x, y = fields.position(p, q)
        halo = (150 + 170 * q) * p.scale
        _radial(cr, region, y_scale, x, y, halo, ((0, _BLACK, 150 / 255), (0.45, _BLACK, 100 / 255)))

    cr.set_operator(cairo.OPERATOR_ADD)
    if t <= _JOURNEY + _TAIL:
        frame = min(fields.last_tail, round(t * 1000 / _FRAME_MS))
        cr.set_source_rgba(*tint, 128 / 255)
        cr.mask(fields.pattern(p, "tail", frame))
    if has_head:
        radius = (210 + 280 * q) * p.scale
        glow = tuple(0.35 * channel + 0.3 for channel in tint)
        _radial(cr, region, y_scale, x, y, radius, ((0, glow, 1), (0.25, glow, 120 / 255)))
        _radial(cr, region, y_scale, x, y, radius * 0.16, ((0, _WHITE, 235 / 255), (0.4, _WHITE, 110 / 255)))

    first = max(0, int((t - _MOTE_LIFE) * _MOTES_PER_SECOND))
    last = int(min(t, _JOURNEY) * _MOTES_PER_SECOND)
    for i in range(first, last + 1):
        born = i / _MOTES_PER_SECOND
        age = t - born
        if age >= _MOTE_LIFE:
            continue
        x, y = fields.position(p, _along(born))
        rng = _JavaRandom(p.number * 92821 + i * 31 + 17)
        angle = rng.fraction() * tau
        travel = (100 + 225 * rng.fraction()) * age * p.scale
        x += cos(angle) * travel
        y += sin(angle) * travel
        strength = 1 - age / _MOTE_LIFE
        radius = (25 * strength + 3) * 2.5 * p.scale
        alpha = 0.6 * strength
        _radial(cr, region, y_scale, x, y, radius, ((0, _WHITE, alpha), (0.35, tint, alpha / 2)))
    cr.restore()


class LoadingScene:
    def __init__(self, pack=None):
        self._seed, self._first = getrandbits(64), getrandbits(16)
        self._schedule = None
        self._start = None
        self._top_at = None
        self._frame = None
        self._mapped = {}
        self._timer = None
        self._kept = {}
        self._paths = ()
        self._pictures = OrderedDict()
        self.set_art(pack)

    def widget(self, screen):
        """Create a background for the top, bottom, or single-window launcher."""
        if screen not in ("top", "bottom", "single"):
            raise ValueError(f"unknown loading screen {screen!r}")
        area = Gtk.DrawingArea(hexpand=True, vexpand=True, can_target=False)
        area.set_draw_func(self._draw, screen)
        area.connect("map", self._map, screen)
        area.connect("unmap", self._unmap)
        return area

    def set_art(self, pack):
        """Read the available paintings again after local art harvesting."""
        rank = {f"scene_{fid}.png": i for i, fid in enumerate(_PICTURE_ORDER)}
        paths = (Path(pack) / "ui" / "kit").glob("scene_*.png") if pack else ()
        ordered = tuple(sorted(paths, key=lambda path: (rank.get(path.name, len(rank)), path.name)))
        if ordered != self._paths:
            self._kept.clear()
        self._paths = ordered
        self._pictures.clear()
        self._frame = None
        for area in self._mapped:
            area.queue_draw()

    def _map(self, area, screen):
        self._mapped[area] = screen
        if self._timer is None:
            self._timer = GLib.timeout_add(_FRAME_MS, self._tick, priority=GLib.PRIORITY_DEFAULT_IDLE)

    def _unmap(self, area):
        screen = self._mapped.pop(area)
        if screen not in self._mapped.values():
            self._kept.pop(screen, None)
        if not self._mapped:
            GLib.source_remove(self._timer)
            self._timer = None
            self._frame = None
            self._pictures.clear()

    def _tick(self):
        self._sample()
        for area in self._mapped:
            area.queue_draw()
        return GLib.SOURCE_CONTINUE

    def _picture(self, p):
        if not self._paths:
            return None
        path = self._paths[(self._first + p.number) % len(self._paths)]
        if path not in self._pictures:
            self._pictures[path] = _read_picture(path)
        self._pictures.move_to_end(path)
        if len(self._pictures) > 3:
            self._pictures.popitem(last=False)
        return self._pictures[path]

    def _sample(self):
        now = monotonic()
        if self._start is None:
            self._start = now
            self._schedule = _Schedule(self._seed, _fields().size)
        elapsed = now - self._start
        screens = self._mapped.values()
        top_gap = self._top_at is not None and now - self._top_at > _TOP_GAP
        if "top" in screens:
            if top_gap:
                self._schedule.restart(elapsed)
            self._top_at = now
        solo = "top" not in screens and ("single" in screens or top_gap)
        passes = self._schedule.at(elapsed, solo)[-3:]
        self._frame = tuple(_Layer(p, elapsed - p.start, self._picture(p)) for p in passes)

    def _draw(self, _area, cr, width, height, screen):
        if width <= 0 or height <= 0:
            return
        if self._frame is None:
            self._sample()
        cr.set_source_rgb(*_BLACK)
        cr.paint()
        kept = self._kept.get(screen)
        shown = [(layer, layer.pass_.region(screen)) for layer in self._frame]
        active = []
        for layer, region in shown:
            if region is None or layer.picture is None or (kept and layer.pass_.number <= kept.through):
                continue
            if layer.elapsed < _SETTLED:
                active.append((layer, region))
                continue
            if kept is None:
                _, _, w, h = _TOP if screen == "top" else _BOTTOM
                kept = _Kept(cairo.ImageSurface(cairo.FORMAT_RGB16_565, 1240, round(h * 1240 / w)))
                self._kept[screen] = kept
            image = kept.image
            _paint(cairo.Context(image), layer, region, image.get_width(), image.get_height())
            kept.through = layer.pass_.number

        if kept is not None:
            cr.save()
            cr.scale(width / kept.image.get_width(), height / kept.image.get_height())
            cr.set_source_surface(kept.image)
            cr.paint()
            cr.restore()
        for layer, region in active:
            if kept is None or layer.pass_.number > kept.through:
                _paint(cr, layer, region, width, height)
        for layer, region in shown:
            if region is not None:
                _spark(cr, layer, region, width, height)
