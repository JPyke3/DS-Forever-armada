"""Character paper doll and read-only character tabs."""

from functools import lru_cache

if __package__:
    from .companion import CharacterRow, HomeFrame, WAITING
    from .rendering import Gtk, SnapshotArea, rect
    from .bags_view import QUALITY, picture
else:
    from companion import CharacterRow, HomeFrame, WAITING
    from rendering import Gtk, SnapshotArea, rect
    from bags_view import QUALITY, picture

from gi.repository import Pango


KIT = "ui/kit/"
TABS = (
    ("char", "Character", "♙", "icon_character"), ("rep", "Reputation", "⚑", "tab_reputation"),
    ("sk", "Skills", "⚒", "tab_skills"), ("pvp", "PvP", "⚔", "tab_pvp_alliance"),
    ("cur", "Currency", "◉", "tab_currency"), ("sx", "Statistics", "▤", "tab_statistics"),
)
SIDE = (("st", "Stats", "▤", "tab_statistics"), ("sets", "Gear sets", "⛨", "icon_bags"),
        ("pet", "Pet", "✥", "icon_character"))
LEFT = (1, 2, 3, 15, 5, 4, 19, 9)
RIGHT = (10, 6, 7, 8, 11, 12, 13, 14)
WEAPONS = (16, 17, 18, 0)
CLASS_MARKS = {"warrior": "⚔", "paladin": "☼", "hunter": "➶", "rogue": "♠", "priest": "✧",
               "shaman": "ϟ", "mage": "✶", "warlock": "☽", "druid": "♣"}
SLOTS = {
    0: ("Ammo", "ranged", "➶"), 1: ("Head", "head", "♙"), 2: ("Neck", "neck", "♧"),
    3: ("Shoulder", "shoulder", "⛨"), 4: ("Shirt", "shirt", "♜"), 5: ("Chest", "chest", "⛨"),
    6: ("Waist", "waist", "═"), 7: ("Legs", "legs", "Ⅱ"), 8: ("Feet", "feet", "◒"),
    9: ("Wrist", "wrists", "◇"), 10: ("Hands", "hands", "✋\ufe0e"), 11: ("Finger 1", "finger", "○"),
    12: ("Finger 2", "rfinger", "○"), 13: ("Trinket 1", "trinket", "✦"), 14: ("Trinket 2", "trinket", "✦"),
    15: ("Back", "rear", "◈"), 16: ("Main Hand", "mainhand", "⚔"), 17: ("Off Hand", "secondaryhand", "⛨"),
    18: ("Ranged", "ranged", "➶"), 19: ("Tabard", "tabard", "⚑"),
}


@lru_cache(maxsize=1)
def _install_style(display):
    css = """
    .character-room { background: #15100c; color: #eedbbd; }
    .character-room .character-header { padding: 7px 12px; }
    .character-room .character-title {
        font: bold 27px Morpheus, Georgia, serif; color: #ffcf58;
    }
    .character-room .character-subtitle { color: #c3ac88; }
    .character-room .character-tab {
        background: linear-gradient(180deg, #55402b, #1d1510 47%, #110e0c);
        color: #f1cf89; border: 1px solid #82613c; border-radius: 5px 5px 0 0;
        min-width: 0; min-height: 0; padding: 5px 7px;
    }
    .character-room .character-tab:checked {
        border-color: #ffce61; box-shadow: inset 0 0 0 1px #be751b;
        color: #fff1b6;
    }
    .character-room .character-tab:focus-visible,
    .character-room .character-slot:focus-visible { outline: 2px solid #ffe5a1; outline-offset: -3px; }
    .character-room .character-doll {
        background: radial-gradient(ellipse at center, #32251b, #17110d 73%, #100c09);
        border: 1px solid #61462b; border-radius: 5px;
    }
    .character-room .character-emblem {
        background: radial-gradient(ellipse at center, #58402d, #26190f 71%, #15100b);
        border: 1px solid #5b4129; border-radius: 3px; padding: 8px;
    }
    .character-room .character-crest { font: 86px Georgia, serif; color: #a28055; }
    .character-room .character-slot {
        min-width: 0; min-height: 0; padding: 2px;
        background: linear-gradient(140deg, #2a211c, #0c0a09 70%);
        color: #9c876d; border: 1px solid #6a5b47; border-radius: 4px;
        box-shadow: inset 0 0 0 1px #2c231b;
    }
    .character-room .character-slot:hover, .character-room .character-slot:checked {
        border-color: #ffd371; color: #f0d8a6;
    }
    .character-room .character-slot-mark { font-size: 19px; }
    .character-room .character-tab-glyph { font-size: 25px; }
    .character-room .character-section {
        background: linear-gradient(180deg, #604733, #362518 42%, #26190f 70%, #49321d);
        color: #fff0d2; border: 1px solid #806044; border-radius: 4px;
        padding: 4px 9px; font: bold 15px Georgia, serif;
    }
    .character-room .character-record {
        background: rgba(100, 71, 48, .27); border-radius: 2px; padding: 4px 8px;
    }
    .character-room .character-value { color: #fff1d8; font-size: 16px; }
    .character-room .character-key { color: #f4cf80; font-size: 16px; }
    .character-room progressbar trough { background: #1a120c; min-height: 4px; }
    .character-room progressbar progress { background: #b28b49; min-height: 4px; }
    """
    css += "".join(f".character-room .character-slot.character-quality-{index} {{ border-color: {color}; }}\n"
                   for index, color in enumerate(QUALITY))
    provider = Gtk.CssProvider()
    provider.load_from_data(css.encode())
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)


def _label(label="", style="character-value", **kwargs):
    return Gtk.Label(label=label, xalign=0, css_classes=[style], **kwargs)


class CharacterView(Gtk.Box):
    def __init__(self, texture, icon_lookup, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, css_classes=["character-room"])
        _install_style(self.get_display())
        self.texture, self.icon_lookup = texture, icon_lookup
        self.frame = HomeFrame()
        self.tab, self.side = "char", "st"
        self.slot = None
        self.equipment_state = self.tab_state = self.rows_state = None
        self.buttons = {}

        header = Gtk.Box(spacing=9, css_classes=["character-header"])
        self.title = _label("Character", "character-title", ellipsize=Pango.EllipsizeMode.END)
        self.subtitle = _label(style="character-subtitle", hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        header.append(self.title)
        header.append(self.subtitle)
        back = Gtk.Button(label="Back to Home", css_classes=["home-rail"])
        back.connect("clicked", lambda _: on_back())
        header.append(back)
        self.append(header)
        tabs = Gtk.Box(spacing=5, halign=Gtk.Align.CENTER)
        self.tabs = self._tabs(tabs, TABS, self.tab, self._select_tab)
        self.append(tabs)

        pages = Gtk.Stack(vexpand=True)
        self.append(pages)
        self.pages = pages
        self.character = Gtk.Grid(column_homogeneous=True, column_spacing=6, margin_top=4,
                                  margin_start=6, margin_end=6, margin_bottom=5)
        pages.add_named(self.character, "char")
        paper_doll = Gtk.Grid(column_spacing=5, row_spacing=4, margin_top=8, margin_bottom=8,
                              margin_start=8, margin_end=8, css_classes=["character-doll"])
        lrail = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, homogeneous=True, spacing=4)
        rrail = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, homogeneous=True, spacing=4)
        self.emblem = Gtk.Overlay(hexpand=True, vexpand=True, css_classes=["character-emblem"])
        self.emblem.set_child(SnapshotArea(self._paint_class, can_target=False))
        self.rock = texture(KIT + "ground_rock.png")
        self.crest = _label("♜", "character-crest", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.emblem.add_overlay(self.crest)
        self.inspection = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5)
        inspection_scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, visible=False)
        inspection_scroll.set_child(self.inspection)
        self.emblem.add_overlay(inspection_scroll)
        self.inspection_scroll = inspection_scroll

        weapons = Gtk.Box(spacing=4, halign=Gtk.Align.CENTER)
        for positions, rail in ((LEFT, lrail), (RIGHT, rrail), (WEAPONS, weapons)):
            for position in positions:
                button = Gtk.ToggleButton(width_request=44, height_request=33, css_classes=["character-slot"])
                button.connect("clicked", self._select_slot, position)
                rail.append(button)
                self.buttons[position] = button
        paper_doll.attach(lrail, 0, 0, 1, 1)
        paper_doll.attach(self.emblem, 1, 0, 1, 1)
        paper_doll.attach(rrail, 2, 0, 1, 1)
        paper_doll.attach(weapons, 0, 1, 3, 1)
        doll_scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
        doll_scroll.set_child(paper_doll)
        self.character.attach(doll_scroll, 0, 0, 6, 1)

        sidebar = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        side_tabs = Gtk.Box(spacing=5)
        self.side_tabs = self._tabs(side_tabs, SIDE, self.side, self._select_side)
        sidebar.append(side_tabs)
        self.stats = Gtk.Grid(column_spacing=6, row_spacing=4, column_homogeneous=True,
                              margin_start=2, margin_end=4, margin_bottom=6)
        stats_scroll = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        stats_scroll.set_child(self.stats)
        sidebar.append(stats_scroll)
        self.character.attach(sidebar, 6, 0, 5, 1)

        self.list = Gtk.Grid(column_spacing=6, row_spacing=4, column_homogeneous=True,
                             margin_start=8, margin_end=8, margin_top=8, margin_bottom=8)
        list_scroll = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        list_scroll.set_child(self.list)
        pages.add_named(list_scroll, "list")
        self.class_art = None
        self.update(self.frame)

    def update(self, frame: HomeFrame):
        self.frame = frame
        name, desc = frame.character[0] if frame.character and frame.character != WAITING else ("Character", "")
        self.title.set_label(name)
        self.subtitle.set_label(desc)
        self._render_equipment()
        self._render_tabs()
        self._render_rows()

    def refresh_icons(self):
        self.equipment_state = self.tab_state = self.rows_state = None
        self._render_equipment()
        self._render_tabs()
        self._render_rows()

    def icon_ids(self):
        yield from (fid for _, fid in self.frame.character_icons)
        if equipment := self.frame.equipment:
            yield from (slot.icon for slot in equipment.slots)
        for _, rows in self.frame.character_tabs:
            yield from (row.icon for row in rows or ())

    def _tabs(self, box, specs, active, callback):
        buttons = {}
        group = None
        for key, name, _, _ in specs:
            button = Gtk.ToggleButton(css_classes=["character-tab"], tooltip_text=name)
            button.update_property([Gtk.AccessibleProperty.LABEL], [name])
            if group:
                button.set_group(group)
            else:
                group = button
            button.set_active(key == active)
            button.connect("toggled", callback, key)
            box.append(button)
            buttons[key] = button
        return buttons

    def _class_name(self):
        name = self.frame.character_class.lower()
        return name if name.isascii() and name.isalpha() else ""

    def _render_tabs(self):
        data = dict(self.frame.character_tabs)
        state = (self.frame.character_icons, self._class_name(), self.frame.character_faction,
                 data.get("pet"), data.get("petinfo"))
        if self.tab_state == state:
            return
        self.tab_state = state
        icons = dict(self.frame.character_icons)
        for specs, buttons in ((TABS, self.tabs), (SIDE, self.side_tabs)):
            for key, _, glyph, filename in specs:
                file_key = {"sk": "skills", "sx": "stats"}.get(key, key)
                if key == "pvp":
                    horde = self.frame.character_faction == "Horde"
                    file_key = "pvpH" if horde else "pvpA"
                    filename = "tab_pvp_horde" if horde else filename
                if key == "char" and self._class_name():
                    art = self.texture(KIT + "classicon_" + self._class_name() + ".png")
                else:
                    file_id = icons.get(file_key)
                    art = self.icon_lookup(file_id) if file_id else None
                art = art or self.texture(KIT + filename + ".png")
                button = buttons[key]
                button.set_child(picture(art, 39) if art else Gtk.Label(
                    label=glyph, css_classes=["character-tab-glyph"], width_request=39, height_request=39))
        show_pet = data.get("pet") is not None or data.get("petinfo") is not None
        self.side_tabs["pet"].set_visible(show_pet)
        if self.side == "pet" and not show_pet:
            self.side_tabs["st"].set_active(True)

    def _select_tab(self, button, key):
        if button.get_active():
            self.tab = key
            self.pages.set_visible_child_name("char" if key == "char" else "list")
            self._render_rows()

    def _select_side(self, button, key):
        if button.get_active():
            self.side = key
            self._render_rows()

    def _select_slot(self, button, position):
        self.slot = position if button.get_active() else None
        self._render_equipment()

    def _paint_class(self, _area, snapshot, width, height):
        if width <= 0 or height <= 0:
            return
        if self.rock:
            snapshot.push_opacity(.20)
            snapshot.append_texture(self.rock, rect(0, 0, width, height))
            snapshot.pop()
        if self.class_art:
            scale = min(width / self.class_art.get_width(), height / self.class_art.get_height())
            w, h = self.class_art.get_width() * scale, self.class_art.get_height() * scale
            snapshot.append_texture(self.class_art, rect((width - w) / 2, (height - h) / 2, w, h))

    def _render_equipment(self):
        equipment = self.frame.equipment
        state = equipment, self.slot, self._class_name()
        if self.equipment_state == state:
            return
        self.equipment_state = state
        class_name = self._class_name()
        self.class_art = self.texture(KIT + "class_" + class_name + ".png") if class_name else None
        self.emblem.get_child().queue_draw()
        slots = {slot.position: slot for slot in equipment.slots} if equipment else {}
        for position, button in self.buttons.items():
            visible = (position != 18 or not equipment or equipment.ranged) and (
                position != 0 or bool(equipment and equipment.ammo))
            button.set_visible(visible)
            if not visible and self.slot == position:
                self.slot = None

            slot = slots.get(position)
            label, filename, glyph = SLOTS[position]
            if position == 18 and equipment and equipment.relic:
                label, filename = "Relic", "relic"
            if slot and slot.label and filename != "relic":
                label = slot.label
            item = slot.item if slot and slot.item else ("Empty" if slot else "Equipment data unavailable")
            art = self.icon_lookup(slot.icon) if slot and slot.icon else None
            if not (slot and slot.item):
                art = self.texture("ui/ui-paperdoll-slot-" + filename + ".png")
            mark = "?" if slot and slot.item else glyph
            button.set_child(picture(art, 28) if art else _label(mark, "character-slot-mark", halign=Gtk.Align.CENTER))
            button.set_tooltip_text(f"{label} · {item}")
            button.update_property([Gtk.AccessibleProperty.LABEL], [f"{label}: {item}"])
            button.set_active(self.slot == position)
            for css in button.get_css_classes():
                if css.startswith("character-quality-"):
                    button.remove_css_class(css)
            if slot and slot.quality is not None:
                button.add_css_class(f"character-quality-{slot.quality}")
            if self.slot == position:
                self._inspect(label, item, slot)

        self.crest.set_label(CLASS_MARKS.get(class_name, "♜"))
        self.crest.set_visible(self.slot is None and self.class_art is None)
        self.emblem.get_child().set_opacity(1 if self.slot is None else .25)
        self.inspection_scroll.set_visible(self.slot is not None)

    def _inspect(self, label, item, slot):
        while child := self.inspection.get_first_child():
            self.inspection.remove(child)
        self.inspection.append(_label(label, "character-section", wrap=True))
        self.inspection.append(_label(item, "character-key", wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR))
        for line in slot.details if slot else ():
            self.inspection.append(_label(line, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR))

    def _render_rows(self):
        tabs = dict(self.frame.character_tabs)
        if self.tab == "char":
            grid, key = self.stats, self.side
            values = tabs.get(key)
            if key == "st":
                location = tuple(CharacterRow(label, value) for label, value in self.frame.character[1:] if value)
                item_level = self.frame.equipment.item_level if self.frame.equipment else ""
                if item_level:
                    location = (CharacterRow("Item level", item_level), *location)
                if location:
                    values = (*(values or ()), CharacterRow("Overview", heading=True), *location)
            elif key == "pet":
                values = (*(tabs.get("petinfo") or ()), *(values or ()))
            columns = 1
        else:
            grid, key = self.list, self.tab
            values = tabs.get(key)
            columns = 2 if key in ("rep", "sk", "cur") else 1
        state = (key, values)
        if self.rows_state == state:
            return
        self.rows_state = state
        while child := grid.get_first_child():
            grid.remove(child)
        if not values:
            label = "WoW hasn’t published this data." if values is None else "No entries."
            grid.attach(_label(label, "character-subtitle", wrap=True), 0, 0, columns, 1)
            return
        row = col = 0
        for entry in values:
            if entry.heading:
                if col:
                    row, col = row + 1, 0
                grid.attach(_label(entry.label, "character-section", wrap=True, margin_start=entry.depth * 8,
                                   tooltip_text=entry.detail or None), 0, row, columns, 1)
                row += 1
                continue
            grid.attach(self._entry(entry, show_details=key != "st"), col, row, 1, 1)
            col += 1
            if col == columns:
                row, col = row + 1, 0

    def _entry(self, entry, *, show_details):
        tile = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=3, margin_start=entry.depth * 8,
                       css_classes=["character-record"], tooltip_text=entry.detail or None)
        header = Gtk.Box(spacing=6)
        if entry.icon and (art := self.icon_lookup(entry.icon)):
            header.append(picture(art, 26))
        header.append(_label(entry.label, "character-key", hexpand=True, wrap=True,
                             wrap_mode=Pango.WrapMode.WORD_CHAR))
        if entry.value:
            header.append(_label(entry.value, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR))
        tile.append(header)
        if entry.fill is not None:
            tile.append(Gtk.ProgressBar(fraction=entry.fill))
        if show_details and entry.detail:
            tile.append(_label(entry.detail, "character-subtitle", wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR))
        return tile
