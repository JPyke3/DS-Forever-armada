"""The Home pause wheel and its local companion destinations."""

from dataclasses import dataclass
from math import atan2, cos, hypot, pi, sin

from gi.repository import Gsk, Gtk, Pango

if __package__:
    from .hud_strip import STYLE, _disc, _paint, _stroke_icon
    from .rendering import SnapshotArea, circle, color, fill, gradient, point, polygon
else:
    from hud_strip import STYLE, _disc, _paint, _stroke_icon
    from rendering import SnapshotArea, circle, color, fill, gradient, point, polygon


@dataclass(frozen=True)
class Slice:
    label: str
    picture: str
    symbol: str
    room: str | None = None


PAGES = (
    (Slice("Shop", "shop", "$"), Slice("Legacy", "legacy", "✧"),
     Slice("Group Finder", "groupfinder", "♟", "groupfinder"), Slice("Collections", "collections", "▣"),
     Slice("Minimap Settings", "tracking", "⌖"), Slice("View Buffs", "buffs", "✦"),
     Slice("Social", "social", "♙", "social"), Slice("Communities", "guild", "♟")),
    (Slice("Character", "character", "♙", "character"), Slice("Professions", "professions", "⚒", "professions"),
     Slice("Bags", "bags", "▣", "bags"), Slice("Spellbook", "spellbook", "✦", "spellbook"),
     Slice("Game Menu", "gamemenu", "?"), Slice("Chat", "chat", "☰", "chat"),
     Slice("Quest & Maps", "map", "⌖", "map"), Slice("Talents", "talents", "♧", "talents")),
    (None, Slice("Macros", "macros", "?", "macros"), Slice("Clock", "clock", "◷"),
     None, None, None, Slice("PvP", "pvp", "⚔"), None),
)
STEP = pi / 4
INK = "#100d09"
GOLD = "#ffd100"
MUTED = "#9b9180"


@dataclass(frozen=True)
class WheelLayout:
    x: float
    y: float
    unit: float
    radius: float
    footer: float

    @classmethod
    def at(cls, width, height):
        unit = max(.01, min(width / 1280, height / 960))
        footer = height - 147 * unit
        return cls(width / 2, (95 * unit + footer) / 2, unit, 352 * unit, footer)

    def wedge(self, index, inner, outer, inset):
        angle = index * STEP - pi / 2
        angles = [angle - STEP / 2 + inset + (STEP - 2 * inset) * i / 20 for i in range(21)]
        return polygon(*[(self.x + cos(a) * r, self.y + sin(a) * r)
                         for r, arc in ((outer, angles), (inner, reversed(angles))) for a in arc])


class WheelButton(Gtk.Button):
    def __init__(self, index):
        super().__init__()
        self.index = index

    def do_contains(self, x, y):
        radius = self.get_width() / 2
        dx, dy = x - radius, y - self.get_height() / 2
        distance = hypot(dx, dy)
        if self.index == -1:
            return distance <= radius
        return radius * .34 < distance <= radius and round(atan2(dx, -dy) / STEP) % 8 == self.index


class HomePause(Gtk.Overlay):
    def __init__(self, texture, on_pick, on_close):
        super().__init__(hexpand=True, vexpand=True)
        self.texture = texture
        self.on_pick = on_pick
        self.page = 1
        self.canvas = SnapshotArea(self.draw, can_target=False)
        self.set_child(self.canvas)
        self.style = Gtk.CssProvider()
        self.style.load_from_data(STYLE + b"button.hud-strip-button:focus-visible { outline: none; }")
        self.hub = self.add_button(WheelButton(-1), "Resume", on_close, "hub")
        self.previous = self.add_button(Gtk.Button(), "Previous menu page", lambda: self.turn(-1), "previous")
        self.next = self.add_button(Gtk.Button(), "Next menu page", lambda: self.turn(1), "next")
        self.corners = (
            self.add_button(Gtk.Button(sensitive=False), "Power unavailable", lambda: None, "power"),
            self.add_button(Gtk.Button(sensitive=False), "Edit Home unavailable", lambda: None, "edit"),
            self.add_button(Gtk.Button(sensitive=False), "Single screen unavailable", lambda: None, "screens"),
        )
        self.slices = tuple(self.add_button(WheelButton(index), "", lambda i=index: self.pick(i), "slice")
                            for index in range(8))
        self.connect("get-child-position", self.place_button)
        self.set_visible(False)

    def add_button(self, button, name, action, region):
        button.region = region
        button.add_css_class("hud-strip-button")
        button.get_style_context().add_provider(self.style, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 10)
        self.name_button(button, name)
        button.connect("clicked", lambda _: action())
        button.connect("state-flags-changed", lambda *_: self.canvas.queue_draw())
        self.add_overlay(button)
        return button

    @staticmethod
    def name_button(button, name):
        button.set_tooltip_text(name)
        button.update_property([Gtk.AccessibleProperty.LABEL], [name])

    def open(self):
        self.page = 1
        self.update_slices()
        self.set_visible(True)
        self.hub.grab_focus()

    def turn(self, step):
        focused = next((b for b in self.slices if b.has_focus()), None)
        self.page = (self.page + step) % len(PAGES)
        self.update_slices()
        if focused and not focused.is_sensitive():
            self.hub.grab_focus()

    def move(self, backwards):
        controls = [self.hub, self.previous, self.next, *(b for b in self.slices if b.is_sensitive())]
        focused = next((i for i, b in enumerate(controls) if b.has_focus()), 0)
        controls[(focused + (-1 if backwards else 1)) % len(controls)].grab_focus()

    def update_slices(self):
        for button, entry in zip(self.slices, PAGES[self.page]):
            button.set_visible(entry is not None)
            button.set_sensitive(bool(entry and entry.room))
            if entry:
                self.name_button(button, entry.label)
        self.canvas.queue_draw()

    def pick(self, index):
        entry = PAGES[self.page][index]
        if entry and entry.room:
            self.on_pick(entry.room)

    def place_button(self, _overlay, button, allocation):
        g = WheelLayout.at(self.get_width(), self.get_height())
        u = g.unit
        if button.region == "slice":
            x, y, w, h = g.x - g.radius, g.y - g.radius, 2 * g.radius, 2 * g.radius
        elif button.region == "hub":
            x, y, w, h = g.x - 120 * u, g.y - 120 * u, 240 * u, 240 * u
        elif button.region in ("power", "edit", "screens"):
            x = (22 * u if button.region == "power" else self.get_width() - 110 * u)
            y = (140 if button.region == "screens" else 22) * u
            w = h = 88 * u
        else:
            offset = -1 if button.region == "previous" else 1
            x, y, w, h = g.x + (134 * offset - 44) * u, 10 * u, 88 * u, 50 * u
        allocation.x, allocation.y = round(x), round(y)
        allocation.width, allocation.height = max(1, round(w)), max(1, round(h))
        return True

    def text(self, area, snapshot, value, x, y, size, ink=GOLD, family="Friz Quadrata TT, Georgia, serif"):
        layout = area.create_pango_layout(value)
        font = Pango.FontDescription()
        font.set_family(family)
        font.set_absolute_size(size * Pango.SCALE)
        layout.set_font_description(font)
        width, height = layout.get_pixel_size()
        snapshot.save()
        snapshot.translate(point(x - width / 2, y - height / 2))
        snapshot.append_layout(layout, color(ink))
        snapshot.restore()

    def art(self, name):
        return self.texture(f"ui/kit/{name}.png")

    def draw(self, area, snapshot, width, height):
        g = WheelLayout.at(width, height)
        u, cx, cy = g.unit, g.x, g.y
        fill(snapshot, 0, 0, width, height, INK)
        if wheel := self.art("rwheel_bg"):
            diameter = 2 * g.radius * 540 / 472
            _paint(snapshot, wheel, cx - diameter / 2, cy - diameter / 2, diameter, diameter)
        else:
            _disc(snapshot, cx, cy, g.radius, "#15100c", "#645741", 3 * u)
        for index, entry in enumerate(PAGES[self.page]):
            control = self.slices[index]
            focused = control.has_visible_focus() or bool(control.get_state_flags() & (Gtk.StateFlags.PRELIGHT | Gtk.StateFlags.ACTIVE))
            if not wheel or focused or (entry and not entry.room):
                wedge = g.wedge(index, 112 * u, g.radius - 12 * u, .018)
                ink = "#3a2b14" if focused else "#0a0806" if entry and entry.room else "#15120e"
                snapshot.append_fill(wedge, Gsk.FillRule.WINDING, color(ink))
                snapshot.append_stroke(wedge, Gsk.Stroke.new(4 * u), color(GOLD if focused else "#504535"))
            if not entry:
                continue
            angle = index * STEP - pi / 2
            x, y = cx + cos(angle) * 208 * u, cy + sin(angle) * 208 * u
            art = self.art(f"ricon_{entry.picture}_off") if not entry.room else None
            art = art or self.art(f"ricon_{entry.picture}") or self.art(f"icon_{entry.picture}")
            if art:
                scale = 77 * u / max(art.get_width(), art.get_height())
                w, h = art.get_width() * scale, art.get_height() * scale
                _paint(snapshot, art, x - w / 2, y - h / 2, w, h, 1. if entry.room else .46)
            else:
                _stroke_icon(area, snapshot, entry.picture, entry.symbol, x, y, 65 * u, GOLD if entry.room else MUTED)
            words = ("Quest &", "Maps") if entry.room == "map" else (entry.label,)
            for row, word in enumerate(words):
                self.text(area, snapshot, word, x, y + (58 + 25 * row) * u, 27 * u, GOLD if entry.room else MUTED)

        if stone := self.texture("home_stone_rough_b.png"):
            _paint(snapshot, stone, cx - 120 * u, cy - 120 * u, 240 * u, 240 * u)
        else:
            _disc(snapshot, cx, cy, 120 * u, "#42221a", "#a14f2e", 3 * u)
        if glyph := self.art("pad_rev_b"):
            _paint(snapshot, glyph, cx - 42 * u, cy - 42 * u, 84 * u, 84 * u)
        else:
            _disc(snapshot, cx, cy, 36 * u, "#1e1c19", "#c2bba9", 3 * u)
            self.text(area, snapshot, "B", cx, cy, 51 * u, "#fffdf1")
        if self.hub.has_visible_focus():
            snapshot.append_stroke(circle(cx, cy, 42 * u), Gsk.Stroke.new(2 * u), color(GOLD))
        for x, y, mark in ((66 * u, 66 * u, "⏻"), (width - 66 * u, 66 * u, "✎"),
                           (width - 66 * u, 184 * u, "⇧")):
            s = 44 * u
            corner = 11 * u
            plate = polygon((x - s + corner, y - s), (x + s - corner, y - s), (x + s, y - s + corner),
                            (x + s, y + s - corner), (x + s - corner, y + s), (x - s + corner, y + s),
                            (x - s, y + s - corner), (x - s, y - s + corner))
            snapshot.append_fill(plate, Gsk.FillRule.WINDING, color("#221511"))
            snapshot.append_stroke(plate, Gsk.Stroke.new(4 * u), color("#4a4034"))
            self.text(area, snapshot, mark, x, y, 50 * u, MUTED, "Sans")
        gradient(snapshot, 0, g.footer, width, height - g.footer, [(0., color("#201912")), (1., color("#0b0907"))])
        fill(snapshot, 0, g.footer, width, 2 * u, "#c8aa6e")
        bottom = (g.footer + height) / 2
        for word, dx, dy in (("Emotes", 0, -41), ("Track Pad", -105, 0),
                             ("Keyboard", 105, 0), ("Sit / Stand", 0, 41)):
            self.text(area, snapshot, word, cx + dx * u, bottom + dy * u, 26 * u, MUTED)
        self.text(area, snapshot, "✚", cx, bottom, 42 * u, MUTED)
        if band := self.art("rwheel_band"):
            _paint(snapshot, band, cx - 215 * u, 12 * u, 430 * u, 44 * u)
        self.text(area, snapshot, "Main Menu", cx, 30 * u, 29 * u, "#fffdf1")
        for offset, word, button in ((-134, "‹", self.previous), (134, "›", self.next)):
            _disc(snapshot, cx + offset * u, 35 * u, 13 * u, "#211a11", GOLD if button.has_visible_focus() else "#70614d", 1.5 * u)
            self.text(area, snapshot, word, cx + offset * u, 34 * u, 23 * u, "#e8dcc0")
        for page in range(len(PAGES)):
            _disc(snapshot, cx + (page - 1) * 16 * u, 54 * u, 4 * u, GOLD if page == self.page else INK, "#766a54", u)
