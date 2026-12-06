"""Read-only controller assignments and the live trigger layers."""

from functools import lru_cache

if __package__:
    from .companion import Assignment, ControllerSlot, HomeFrame
    from .rendering import Gtk, SnapshotArea, rect
else:
    from companion import Assignment, ControllerSlot, HomeFrame
    from rendering import Gtk, SnapshotArea, rect

from gi.repository import Pango


KIT = "ui/kit/"
PAGES = (("live", "Live preview"), ("normal", "Out of combat"), ("combat", "In combat"),
         ("party", "Party mode"), ("radial", "Spell radial"))
LAYERS = (("n", "Base"), ("lt", "ZL"), ("rt", "ZR"), ("lr", "ZL + ZR"))
BUTTONS = (
    (1, "◀", "D-pad Left", 0, 1), (2, "▲", "D-pad Up", 1, 0),
    (3, "▶", "D-pad Right", 2, 1), (4, "▼", "D-pad Down", 1, 2),
    (5, "X", "X", 4, 0), (6, "Y", "Y", 3, 1), (7, "B", "B", 4, 2), (8, "A", "A", 5, 1),
)
FIXED = {"interact": "Interact", "inspect": "Inspect", "back": "Back", "jump": "Jump"}
TOOLBAR = {"chat": ("Chat", "ricon_chat"), "radial": ("Item radial", "icon_bags"),
           "map": ("Map", "icon_map"), "home": ("Home", "ricon_home")}


@lru_cache(maxsize=1)
def _install_style(display):
    css = b"""
    .controller-room { background: #140f0a; color: #f0dba8; }
    .controller-room .controller-header { padding: 5px 12px; }
    .controller-room .controller-title { font: bold 27px Morpheus, Georgia, serif; color: #ffd66b; }
    .controller-room button { color: #f4d58b; }
    .controller-room button.controller-tab {
        background: linear-gradient(180deg, #3c2b1c, #15100b);
        border: 1px solid #79603c; border-radius: 5px 5px 0 0;
        padding: 7px 8px; min-width: 0; min-height: 0;
    }
    .controller-room button.controller-tab:checked {
        background: linear-gradient(180deg, #ba7c24, #513011);
        box-shadow: inset 0 0 0 1px #ffda70; color: #fff5d5;
    }
    .controller-room .controller-tab:focus-visible,
    .controller-room .controller-slot:focus-visible { outline: 2px solid #ffefab; outline-offset: -3px; }
    .controller-room .controller-paper {
        background: radial-gradient(ellipse at center, #eed2a2, #d7ad76 67%, #936041);
        border: 2px solid #5c3825; border-radius: 11px 6px 6px 9px;
        box-shadow: inset 0 0 0 2px #bc8e5d;
    }
    .controller-room .controller-right {
        background: radial-gradient(ellipse at center, #f2d7a9, #d4aa79 72%, #98623f);
        border-radius: 6px 11px 9px 6px;
    }
    .controller-room .controller-ink { color: #322014; font-size: 16px; }
    .controller-room .controller-heading { font: bold 21px Morpheus, Georgia, serif; color: #3b2111; }
    .controller-room .controller-subhead { font: bold 15px Georgia, serif; color: #3b2111; }
    .controller-room .controller-detail {
        background: rgba(110, 64, 30, .13); border: 1px solid rgba(92, 56, 37, .30);
        border-radius: 6px; padding: 10px;
    }
    .controller-room .controller-slot {
        background: radial-gradient(ellipse at center, #53331a, #281a11);
        border: 2px solid #a57943; padding: 2px; border-radius: 9px;
        min-width: 0; min-height: 0; box-shadow: inset 0 0 0 2px #593e26, 1px 2px 3px #825332;
    }
    .controller-room .controller-slot:hover { border-color: #ffe4a1; }
    .controller-room .controller-slot:checked,
    .controller-room .controller-slot.controller-highlight { border-color: #ffd267; }
    .controller-room .controller-slot:disabled { opacity: .70; }
    .controller-room .controller-key {
        background: #291b13; color: #fff1cb;
        padding: 1px 5px; border-radius: 8px; border: 1px solid #b99859;
        font-weight: bold;
    }
    .controller-room .controller-wheel {
        background: radial-gradient(ellipse at center, #463422, #1e1710 73%, #110c08);
        border-radius: 50%; border: 2px solid #997447;
    }
    """
    provider = Gtk.CssProvider()
    provider.load_from_data(css)
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)


def _label(value="", style="controller-ink", **kwargs):
    return Gtk.Label(label=value, css_classes=[style], **kwargs)


def _icon(art, size):
    icon = Gtk.Image.new_from_paintable(art)
    icon.set_pixel_size(size)
    return icon


def _page(art, content, *, right=False, resize=None):
    classes = ["controller-paper", "controller-right"] if right else ["controller-paper"]
    box = Gtk.Overlay(css_classes=classes, vexpand=True)

    def draw(_area, snapshot, width, height):
        if art and width > 10 and height > 10:
            snapshot.push_opacity(.62)
            snapshot.append_texture(art, rect(4, 4, width - 8, height - 8))
            snapshot.pop()

    ground = SnapshotArea(draw, can_target=False)
    if resize:
        ground.connect("resize", resize)
    box.set_child(ground)
    box.add_overlay(content)
    box.set_measure_overlay(content, True)
    return box


class ControllerView(Gtk.Box):
    def __init__(self, texture, icon_lookup, on_back, *, face_buttons=None):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, css_classes=["controller-room"])
        _install_style(self.get_display())
        self.texture, self.icon_lookup = texture, icon_lookup
        self.frame = HomeFrame()
        self.page = "live"
        self.preview_layer = None
        self.assignment_layer = "n"
        self.position = 1
        self.radial_index = self.spell_index = 0
        self.rendered = None
        self.radial_numbers = ()
        self.radial_source = None
        self.tile_size = 46

        header = Gtk.Box(spacing=8, css_classes=["controller-header"])
        header.append(_label("Controller", "controller-title", xalign=0, hexpand=True))
        back = Gtk.Button(label="Back to Home", css_classes=["home-rail"])
        back.connect("clicked", lambda _: on_back())
        header.append(back)
        self.append(header)
        tabs = Gtk.Box(spacing=3, homogeneous=True, css_classes=["controller-header"])
        tab_group = None
        for key, label in PAGES:
            button = Gtk.ToggleButton(label=label, css_classes=["controller-tab"])
            if tab_group:
                button.set_group(tab_group)
            else:
                tab_group = button
                button.set_active(True)
            button.connect("toggled", self._select_page, key)
            tabs.append(button)
        self.append(tabs)

        panels = Gtk.Grid(column_homogeneous=True, column_spacing=3, vexpand=True)
        left = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10,
                       margin_start=10, margin_end=10, margin_top=14, margin_bottom=10)
        self.context = _label(xalign=0, wrap=True)
        left.append(self.context)
        self.controls = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, vexpand=True)
        left.append(self.controls)
        layer_bar = Gtk.Box(spacing=3, homogeneous=True)
        self.layer_buttons = {}
        for key, label in LAYERS:
            button = Gtk.ToggleButton(label=label, css_classes=["controller-tab"])
            button.connect("clicked", self._select_layer, key)
            layer_bar.append(button)
            self.layer_buttons[key] = button
        self.controls.append(layer_bar)

        diamonds = Gtk.Grid(column_spacing=4, row_spacing=4, column_homogeneous=True,
                            row_homogeneous=True, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER, vexpand=True)
        self.buttons = {}
        layout = BUTTONS
        if face_buttons is not None:
            coordinates = ((3, 1), (4, 0), (5, 1), (4, 2))
            layout = BUTTONS[:4] + tuple((slot, glyph, glyph, col, row)
                                         for (slot, glyph), (col, row) in zip(face_buttons, coordinates))
        for position, glyph, label, col, row in layout:
            button = Gtk.Button(css_classes=["controller-slot"], width_request=46, height_request=46)
            button.connect("clicked", self._select_slot, position)
            diamonds.attach(button, col + int(col >= 3), row, 1, 1)
            self.buttons[position] = (button, glyph, label)
        self.controls.append(diamonds)
        self.castbar_title = _label("Tap-to-cast bar", "controller-subhead", xalign=0)
        self.controls.append(self.castbar_title)
        self.castbar = Gtk.Box(spacing=3, homogeneous=True)
        self.controls.append(self.castbar)

        self.radial = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, visible=False, vexpand=True)
        self.radial_tabs = Gtk.Box(spacing=4, halign=Gtk.Align.CENTER)
        self.radial.append(self.radial_tabs)
        self.wheel = Gtk.Grid(column_homogeneous=True, row_homogeneous=True, halign=Gtk.Align.CENTER,
                              valign=Gtk.Align.CENTER, vexpand=True, css_classes=["controller-wheel"])
        self.radial.append(self.wheel)
        left.append(self.radial)
        panels.attach(_page(texture(KIT + "book_page_left.png"), left, resize=self._resize), 0, 0, 7, 1)

        right = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12,
                        margin_start=16, margin_end=16, margin_top=22, margin_bottom=12)
        self.detail_title = _label(style="controller-heading", xalign=0, wrap=True)
        right.append(self.detail_title)
        right.append(Gtk.Separator())
        self.details = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        right.append(self.details)
        panels.attach(_page(texture(KIT + "book_page_right.png"), right, right=True), 7, 0, 5, 1)
        scroll = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        scroll.set_child(panels)
        self.append(scroll)
        self._render()

    def update(self, frame: HomeFrame):
        self.frame = frame
        self._render()

    def refresh_icons(self):
        self._render(force=True)

    def icon_ids(self):
        frame = self.frame
        for groups in (frame.normal_assignments, frame.combat_assignments, frame.party_assignments):
            for _, slots in groups:
                for slot in slots:
                    yield from (assignment.icon for assignment in (slot.press, slot.hold) if assignment)
        for slots in (frame.cast_belt.base, frame.cast_belt.combat, frame.cast_belt.party):
            yield from (slot.icon for slot in slots or () if slot)
        for radial in frame.spell_radials or ():
            yield radial.icon
            yield from (spell.icon for spell in radial.spells)

    def _resize(self, _area, width, height):
        size = min(94, max(36, min((width - 52) // 7, (height - 128) // 3)))
        if size == self.tile_size:
            return
        self.tile_size = size
        for button, _, _ in self.buttons.values():
            button.set_size_request(size, size)
        self._render(force=True)

    def _select_page(self, button, page):
        if button.get_active():
            self.page = page
            self._render()

    def _select_layer(self, _button, layer):
        if self.page == "live":
            self.preview_layer = None if layer == self.frame.active_layer else layer
        else:
            self.assignment_layer = layer
        self._render(force=True)

    def _select_slot(self, _button, position):
        self.position = position
        self._render()

    def _select_radial(self, button, index):
        button.set_active(True)
        self.radial_index, self.spell_index = index, 0
        self._render()

    def _select_spell(self, _button, index):
        self.spell_index = index
        self._render()

    def _live_slots(self, layer):
        slots = {}
        actions = dict(self.frame.layers).get(layer, ())
        for action in actions:
            press = None
            if action.appearance != "empty":
                press = Assignment(action.name or FIXED.get(action.kind, action.kind.title()), action.icon,
                                   {"range": "Out of range", "power": "Not enough power",
                                    "dim": "Unavailable"}.get(action.appearance, ""))
            slots[action.slot] = ControllerSlot(action.slot, press)
        if layer == "n":
            for position, key in enumerate(self.frame.toolbar, 1):
                if key:
                    title, _ = TOOLBAR.get(key, (key.replace(":", " ").title(), ""))
                    slots[position] = ControllerSlot(position, Assignment(title))
        return tuple(slots.values())

    def _render(self, *, force=False):
        frame = self.frame
        layer = (self.preview_layer or frame.active_layer) if self.page == "live" else self.assignment_layer
        pages = {"normal": frame.normal_assignments, "combat": frame.combat_assignments, "party": frame.party_assignments}
        assignments = self._live_slots(layer) if self.page == "live" else dict(pages.get(self.page, ())).get(layer, ())
        castbar = {"normal": frame.cast_belt.base, "combat": frame.cast_belt.combat,
                   "party": frame.cast_belt.party}.get(self.page)
        toolbar = frame.toolbar if self.page == "live" and layer == "n" else ()
        radials = frame.spell_radials if self.page == "radial" else None
        if radials:
            self.radial_index = min(self.radial_index, len(radials) - 1)
        state = (self.page, layer, frame.active_layer if self.page == "live" else "", self.position,
                 self.radial_index, self.spell_index, assignments, castbar, radials, toolbar)
        if state == self.rendered and not force:
            return
        self.rendered = state
        self.controls.set_visible(self.page != "radial")
        self.radial.set_visible(self.page == "radial")
        if self.page == "radial":
            notices = "WoW hasn’t published spell radial data." if radials is None else "No spell radials."
            self.context.set_label("Spell radial assignments" if radials else notices)
            self._render_radial(radials, force=force)
            return
        if self.page == "live":
            active = dict(LAYERS).get(frame.active_layer, "Base")
            status = f"Game layer: {active}" + ("  ·  Manual preview" if self.preview_layer else "")
        else:
            status = {"normal": "Out-of-combat assignments", "combat": "Combat overrides",
                      "party": "Party spell assignments"}[self.page]
        self.context.set_label(status)
        for key, button in self.layer_buttons.items():
            button.set_active(key == layer)
        by_position = {slot.position: slot for slot in assignments}
        for position, (button, glyph, label) in self.buttons.items():
            slot = by_position.get(position)
            press = slot.press if slot else None
            art = self.icon_lookup(press.icon) if press and press.icon else None
            if position <= len(toolbar) and (tool := TOOLBAR.get(toolbar[position - 1])):
                art = self.texture(KIT + tool[1] + ".png") or art
            if not art and press and self.page == "live":
                fixed = next((kind for kind, name in FIXED.items() if name == press.name), "")
                art = self.texture(KIT + f"fixed_{fixed}.png") if fixed else None
            button.set_child(self._tile(glyph, art, self.tile_size - 12))
            button.set_tooltip_text(self._slot_label(slot))
            button.update_property([Gtk.AccessibleProperty.LABEL], [f"{label}: {self._slot_label(slot)}"])
            if position == self.position:
                button.add_css_class("controller-highlight")
            else:
                button.remove_css_class("controller-highlight")
        self.castbar.set_visible(self.page != "live")
        self.castbar_title.set_visible(self.page != "live")
        self._render_castbar(castbar)
        _, _, label = self.buttons[self.position]
        self._detail(label, by_position.get(self.position))

    def _tile(self, glyph, art, size=32):
        if not art and not glyph:
            return Gtk.Box()
        if not art:
            return _label(glyph, "controller-key", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        tile = Gtk.Overlay()
        tile.set_child(_icon(art, size))
        if glyph:
            tile.add_overlay(_label(glyph, "controller-key", halign=Gtk.Align.END, valign=Gtk.Align.START))
        return tile

    def _slot_label(self, slot):
        if slot is None:
            return "Assignment data unavailable"
        if slot.press:
            return slot.press.name
        return "No combat override" if self.page == "combat" else "Unassigned"

    def _detail(self, title, slot, *, empty=None):
        self.detail_title.set_label(title)
        while child := self.details.get_first_child():
            self.details.remove(child)
        press = slot.press if slot else None
        hold = slot.hold if slot and self.page != "live" else None
        values = (("Press", press), ("Hold", hold)) if hold else (("", press),)
        if not (press or hold):
            self.details.append(_label(empty or self._slot_label(slot), xalign=0, wrap=True))
        for verb, entry in values:
            if entry is None:
                continue
            row = Gtk.Box(spacing=8, css_classes=["controller-detail"])
            if entry.icon and (art := self.icon_lookup(entry.icon)):
                row.append(_icon(art, 42))
            title = entry.name if not verb else f"{verb} · {entry.name}"
            if entry.note:
                title = f"{title}\n{entry.note}"
            row.append(_label(title, xalign=0, hexpand=True, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR))
            self.details.append(row)

    def _render_castbar(self, slots):
        while child := self.castbar.get_first_child():
            self.castbar.remove(child)
        if slots is None:
            self.castbar.append(_label("Bar assignments unavailable", xalign=0, wrap=True))
            return
        for position, press in enumerate(slots, 1):
            art = self.icon_lookup(press.icon) if press and press.icon else None
            tile = self._tile(str(position), art)
            tile.add_css_class("controller-slot")
            tile.set_tooltip_text(press.name if press else "Unassigned")
            self.castbar.append(tile)

    def _render_radial(self, radials, *, force):
        numbers = tuple(item.number for item in radials or ())
        if numbers != self.radial_numbers:
            self.radial_numbers = numbers
            while child := self.radial_tabs.get_first_child():
                self.radial_tabs.remove(child)
            for index, number in enumerate(numbers):
                choice = Gtk.ToggleButton(label=f"Radial {number}", css_classes=["controller-tab"])
                choice.connect("clicked", self._select_radial, index)
                self.radial_tabs.append(choice)
        for index, choice in enumerate(self.radial_tabs):
            choice.set_active(index == self.radial_index)

        radial = radials[self.radial_index] if radials else None
        changed = radial != self.radial_source
        positions = ((2, 0), (3, 1), (4, 2), (3, 3), (2, 4), (1, 3), (0, 2), (1, 1))
        if changed:
            self.radial_source = radial
            while child := self.wheel.get_first_child():
                self.wheel.remove(child)
        self.wheel.set_visible(radial is not None)
        if radial is None:
            self._detail("Spell radial", None, empty="No radial to inspect.")
            return
        if changed:
            middle = _icon(None, 68)
            middle.set_size_request(68, 68)
            self.wheel.attach(middle, 2, 2, 1, 1)
            for index, (col, row) in enumerate(positions):
                if index >= len(radial.spells):
                    self.wheel.attach(Gtk.Box(width_request=30, height_request=30), col, row, 1, 1)
                    continue
                spell = radial.spells[index]
                button = Gtk.Button(css_classes=["controller-slot"], tooltip_text=spell.name)
                button.update_property([Gtk.AccessibleProperty.LABEL], [spell.name])
                button.connect("clicked", self._select_spell, index)
                self.wheel.attach(button, col, row, 1, 1)
        if changed or force:
            art = self.icon_lookup(radial.icon) if radial.icon else None
            self.wheel.get_child_at(2, 2).set_from_paintable(art or self.texture("home_logo_base.png"))
            for index, (spell, (col, row)) in enumerate(zip(radial.spells, positions), 1):
                art = self.icon_lookup(spell.icon) if spell.icon else None
                self.wheel.get_child_at(col, row).set_child(self._tile(str(index), art))
        spell = radial.spells[min(self.spell_index, len(radial.spells) - 1)] if radial.spells else None
        self._detail(f"Radial {radial.number}", ControllerSlot(0, spell), empty="No spells assigned")
