"""GTK layouts for the companion rooms backed by RoomStore snapshots."""

from functools import lru_cache
from math import atan2, cos, sin
import os
from pathlib import Path

import gi

gi.require_versions({"Gdk": "4.0", "Gsk": "4.0", "Gtk": "4.0", "Pango": "1.0"})
from gi.repository import Gdk, GLib, Gsk, Gtk, Pango

if __package__:
    from .rendering import SnapshotArea, color, polygon
    from .rooms import _WAITING
else:
    from rendering import SnapshotArea, color, polygon
    from rooms import _WAITING


_TAB_ART = {
    "overview": ("ricon_professions", "applications-engineering-symbolic"),
    "recipes": (None, "accessories-dictionary-symbolic"),
    "listing": ("tab_listing", "view-list-symbolic"),
    "browse": ("tab_browse", "system-search-symbolic"),
    "who": ("tab_wholist", "system-users-symbolic"),
    "friends": ("tab_friends", "avatar-default-symbolic"),
    "guild": ("tab_guild", "emblem-important-symbolic"),
    "group": ("tab_raid", "system-users-symbolic"),
    "ignore": (None, "action-unavailable-symbolic"),
}
_ROOM_ICON = {
    "spellbook": "accessories-dictionary-symbolic",
    "talents": "starred-symbolic",
    "professions": "applications-engineering-symbolic",
    "groupfinder": "system-search-symbolic",
    "social": "avatar-default-symbolic",
    "macros": "text-x-script-symbolic",
}
_DETAIL_PROMPT = {
    "talents": "Select a talent",
    "professions": "Select a recipe",
    "groupfinder": "Select an entry",
    "social": "Select a player",
    "macros": "Select a macro",
}
_STATUS_ICONS = {
    "Online": ("status_online", "user-available-symbolic"),
    "Offline": ("status_offline", "user-offline-symbolic"),
    "Away": ("status_away", "user-away-symbolic"),
    "Do not disturb": ("status_dnd", "user-busy-symbolic"),
}
_PROFESSION_CARDS = ((1, "First Profession"), (2, "Second Profession"), (5, "Cooking"),
                     (4, "Fishing"), (3, "First Aid"))


def kit_art(name):
    pack = os.environ.get("DSF_ART_DIR")
    if pack and name:
        path = Path(pack) / "ui/kit" / f"{name}.png"
        if path.is_file():
            return path
    return None


@lru_cache(maxsize=64)
def kit_texture(name):
    try:
        return Gdk.Texture.new_from_filename(str(path)) if (path := kit_art(name)) else None
    except GLib.Error:
        return None


@lru_cache(maxsize=4)
def install_style(display):
    provider = Gtk.CssProvider()
    provider.load_from_path(str(Path(__file__).with_name("room_view.css")))
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
    rules = []
    for style, name in (("reader-left", "pane_left"), ("reader-right", "pane_right"),
                        ("reader-paper-left", "book_page_left"), ("reader-paper-right", "book_page_right")):
        if path := kit_art(name):
            rules.append(f'.reader-room .{style} {{ background-image: url("{path.resolve().as_uri()}"); }}')
    if rules:
        art = Gtk.CssProvider()
        art.load_from_data("\n".join(rules).encode())
        Gtk.StyleContext.add_provider_for_display(display, art, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)


def box(*classes, spacing=8, horizontal=False, **properties):
    orientation = Gtk.Orientation.HORIZONTAL if horizontal else Gtk.Orientation.VERTICAL
    return Gtk.Box(orientation=orientation, spacing=spacing, css_classes=classes, **properties)


def label(text, *classes, compact=False):
    return Gtk.Label(label=text, xalign=0, css_classes=classes, wrap=not compact,
                     wrap_mode=Pango.WrapMode.WORD_CHAR,
                     ellipsize=Pango.EllipsizeMode.END if compact else Pango.EllipsizeMode.NONE)


def scroller(child=None, **properties):
    return Gtk.ScrolledWindow(child=child, vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER, **properties)


def icon(size, paintable=None, *, art=None, fallback):
    paintable = paintable if paintable is not None else kit_texture(art)
    image = Gtk.Image(paintable=paintable) if paintable is not None else Gtk.Image(icon_name=fallback)
    image.set_pixel_size(size)
    return image


def status_panel(message, *, locked=False, talent_tree=False):
    pane = box("reader-left", vexpand=True)
    if talent_tree:
        ghost = Gtk.Grid(column_homogeneous=True, row_homogeneous=True, vexpand=True, css_classes=["reader-tree-ghost"])
        for row in range(5):
            for column in range(4):
                ghost.attach(box("reader-ghost-slot", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER), column, row, 1, 1)
        tree = Gtk.Grid(column_homogeneous=True, vexpand=True)
        tree.attach(ghost, 0, 0, 3, 1)
        tree.attach(box("reader-right"), 3, 0, 2, 1)
        pane.append(tree)
    if not locked:
        pane.append(label(message, "reader-note"))
        return pane
    note = box("reader-lock", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
    note.append(icon(48, art="talent_lock" if talent_tree else "bank_lock", fallback="changes-prevent-symbolic"))
    note.append(label(message, "reader-lock-label"))
    overlay = Gtk.Overlay(child=pane, vexpand=True)
    overlay.add_overlay(note)
    return overlay


class RoomView(Gtk.Box):
    def __init__(self, title, key, icon_lookup):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=4, vexpand=True,
                         css_classes=["reader-room", f"reader-{key}"])
        install_style(self.get_display())
        self.key = key
        self.icon_lookup = icon_lookup
        self.header = box("reader-header", horizontal=True, spacing=12)
        self.header.append(label(title, "ds-title", "reader-title"))
        self.specs = box(horizontal=True, spacing=6)
        self.header.append(self.specs)
        self.summary = label("", "reader-summary")
        self.summary.set_hexpand(True)
        self.summary.set_xalign(1)
        self.header.append(self.summary)
        self.append(self.header)
        self.tabs = Gtk.Notebook(scrollable=True, vexpand=True)
        self.append(self.tabs)
        self.banner = Gtk.Box(vexpand=True)
        self.append(self.banner)
        self.pages = {}
        self.state = None
        self.update({})

    def update(self, snapshot):
        state = snapshot.get(self.key, _WAITING)
        if state == self.state:
            return
        if self.state is None or state.spec != self.state.spec:
            self.show_specs(state.spec)
        self.summary.set_text(state.message if state.sections and not any(s.locked for s in state.sections) else "")
        self.banner.set_visible(not state.sections)
        self.tabs.set_visible(bool(state.sections))
        if child := self.banner.get_first_child():
            self.banner.remove(child)
        if not state.sections:
            panel = status_panel(state.message, locked=state.locked, talent_tree=self.key == "talents" and state.locked)
            panel.set_hexpand(True)
            self.banner.append(panel)

        current = self.tabs.get_nth_page(self.tabs.get_current_page()) if self.pages else None
        current_key = current.section.key if current else ""
        keys = {section.key for section in state.sections}
        for key in tuple(self.pages):
            if key not in keys:
                page = self.pages.pop(key)
                self.tabs.remove_page(self.tabs.page_num(page))
        for at, section in enumerate(state.sections):
            page = self.pages.get(section.key)
            lock_message = state.message if section.locked else ""
            if page is None:
                page = RoomPage(self.key, self.icon_lookup, section, lock_message)
                self.pages[section.key] = page
                self.tabs.insert_page(page, self.tab(section), at)
            else:
                if (section.title, section.icon) != (page.section.title, page.section.icon):
                    self.tabs.set_tab_label(page, self.tab(section))
                if self.tabs.page_num(page) != at:
                    self.tabs.reorder_child(page, at)
                page.update(section, lock_message)
        preferred = current_key if current_key in keys else state.initial_section
        if state.initial_section and (self.state is None or self.state.initial_section != state.initial_section):
            preferred = state.initial_section
        if preferred in self.pages:
            self.tabs.set_current_page(self.tabs.page_num(self.pages[preferred]))
        self.state = state

    def tab(self, section):
        tab = box(horizontal=True, spacing=6)
        if self.key != "macros":
            art, fallback = _TAB_ART.get(section.key, (None, _ROOM_ICON[self.key]))
            texture = self.icon_lookup(section.icon) if self.icon_lookup and section.icon else None
            tab.append(icon(24, texture, art=art, fallback=fallback))
        title = Gtk.Label(label=section.title)
        if len(section.title) > 24:
            title.set_ellipsize(Pango.EllipsizeMode.END)
            title.set_max_width_chars(24)
        tab.append(title)
        tab.set_tooltip_text(section.title)
        return tab

    def show_specs(self, spec):
        while child := self.specs.get_first_child():
            self.specs.remove(child)
        if spec:
            for index, name in enumerate(("Primary", "Secondary"), 1):
                style = "reader-spec-active" if index == spec.active else "reader-spec"
                if index == 2 and spec.count == 1:
                    name = "Secondary (locked)"
                self.specs.append(label(name, style))


class RoomPage(Gtk.Box):
    def __init__(self, room, icon_lookup, section, lock_message):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, vexpand=True)
        self.room = room
        self.icon_lookup = icon_lookup
        self.section = None
        self.lock_message = ""
        self.buttons = {}
        self.selection = None
        self.local_selection = None
        self.left = self.detail = None
        self.update(section, lock_message)

    def update(self, section, lock_message):
        if section == self.section and lock_message == self.lock_message:
            return
        root = self.get_root()
        focused = root.get_focus() if root else None
        focus_key = next((key for key, button in self.buttons.items() if button == focused), None)
        keep_page = self.section is not None and self.section.page == section.page and not section.locked
        position = self.left.get_vadjustment().get_value() if keep_page and self.left else 0
        self.section = section
        self.lock_message = lock_message
        self.left = self.detail = None
        self.buttons.clear()
        if child := self.get_first_child():
            self.remove(child)
        if section.locked:
            self.local_selection = self.selection = None
            self.append(status_panel(lock_message, locked=True))
            return
        if self.room == "professions" and section.key == "overview":
            self.append(scroller(self.profession_cards(), css_classes=["reader-left"]))
            return

        rows = section.rows
        data = box("reader-content")
        paper = self.room == "spellbook"
        if paper:
            data.append(label(section.title, "reader-page-title"))
        if not rows or not paper:
            message = section.message or ("No entries were reported." if not rows and section.new_slot is None else "")
            if message:
                data.append(label(message, "reader-note"))
        if rows or section.new_slot is not None:
            if self.room == "talents":
                data.append(self.talent_tree(rows))
            elif self.room in ("spellbook", "macros"):
                data.append(self.icon_grid(rows))
            else:
                for row in rows:
                    data.append(self.row_button(row, "reader-list-row"))

        self.left = scroller(data, css_classes=["reader-paper-left" if paper else "reader-left"])
        self.detail = box("reader-detail")
        right = scroller(self.detail, css_classes=["reader-paper-right" if paper else "reader-right"])
        split = Gtk.Grid(column_homogeneous=True, column_spacing=1, vexpand=True)
        split.attach(self.left, 0, 0, 3, 1)
        split.attach(right, 3, 0, 2, 1)
        self.append(split)
        local = next((row for row in rows if (row.key, row.title) == self.local_selection), None) if keep_page else None
        self.local_selection = (local.key, local.title) if local else None
        selection = local or next((row for row in rows if row.highlighted), None)
        if selection is None and paper and rows:
            selection = rows[0]
        self.select(selection)
        if keep_page and focus_key in self.buttons:
            self.buttons[focus_key].grab_focus()
        if position:
            GLib.idle_add(self.left.get_vadjustment().set_value, position)

    def row_icon(self, row, size):
        texture = self.icon_lookup(row.icon) if self.icon_lookup and row.icon else None
        tile = box("reader-icon", halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        tile.append(icon(size, texture, fallback=_ROOM_ICON[self.room]))
        return tile

    def row_button(self, row, style, *, vertical=False, size=36):
        button = Gtk.ToggleButton(tooltip_text=row.title, css_classes=["reader-entry", style])
        button.update_property([Gtk.AccessibleProperty.LABEL], [row.title])
        child = box(horizontal=not vertical, spacing=6)
        if status := _STATUS_ICONS.get(row.status):
            child.append(icon(18, art=status[0], fallback=status[1]))
        elif style != "reader-list-row" or row.icon is not None:
            child.append(self.row_icon(row, size))
        details = box(spacing=2, valign=Gtk.Align.CENTER)
        title = label(row.title, "reader-entry-title", compact=True)
        if vertical:
            title.set_xalign(.5)
        details.append(title)
        if row.subtitle and (not vertical or self.room == "talents"):
            details.append(label(row.subtitle, "reader-caption", compact=True))
        child.append(details)
        button.set_child(child)
        if self.room == "talents" and row.status in ("locked", "grey"):
            button.add_css_class("reader-node-muted")
        button.connect("clicked", self.choose, row)
        self.buttons[row.key] = button
        return button

    def choose(self, _button, row):
        self.local_selection = row.key, row.title
        self.select(row)

    def select(self, row):
        if self.selection and self.selection.key in self.buttons:
            self.buttons[self.selection.key].set_active(False)
        self.selection = row
        while child := self.detail.get_first_child():
            self.detail.remove(child)
        if row is None:
            if self.section.rows and (text := _DETAIL_PROMPT.get(self.room)):
                self.detail.append(label(text, "reader-note"))
            elif self.room == "macros" and self.section.new_slot is not None:
                self.detail.append(label("Create macros in WoW.", "reader-note"))
            return
        self.buttons[row.key].set_active(True)
        head = box(horizontal=True, spacing=12)
        if row.icon is not None or self.room in ("spellbook", "macros", "talents", "social"):
            head.append(self.row_icon(row, 48))
        words = box(spacing=3)
        words.append(label(row.title, "reader-page-title"))
        if row.subtitle:
            words.append(label(row.subtitle, "reader-caption"))
        head.append(words)
        self.detail.append(head)
        if row.detail:
            text = label(row.detail, "reader-code" if self.room == "macros" else "reader-copy")
            text.set_selectable(True)
            self.detail.append(text)
        elif self.room == "macros":
            self.detail.append(label("Select this macro in WoW to receive its text.", "reader-note"))

    def icon_grid(self, rows):
        grid = Gtk.Grid(column_homogeneous=True, column_spacing=6, row_spacing=6)
        content = box()
        content.append(grid)
        for index, row in enumerate(rows):
            if self.room == "spellbook":
                x, y = index % 10 // 5, index // 10 * 5 + index % 5
                grid.attach(self.row_button(row, "reader-spell", size=44), x, y, 1, 1)
            elif row.slot is not None:
                grid.attach(self.row_button(row, "reader-macro", vertical=True), row.slot % 6, row.slot // 6, 1, 1)
            else:
                content.append(self.row_button(row, "reader-list-row"))
        if (slot := self.section.new_slot) is not None:
            new = Gtk.Button(sensitive=False, css_classes=["reader-entry", "reader-macro"], tooltip_text="Create macros in WoW")
            tile = box(spacing=6)
            frame = box("reader-icon", halign=Gtk.Align.CENTER)
            frame.append(icon(36, fallback="list-add-symbolic"))
            tile.append(frame)
            caption = label("New", "reader-entry-title", compact=True)
            caption.set_xalign(.5)
            tile.append(caption)
            new.set_child(tile)
            grid.attach(new, slot % 6, slot // 6, 1, 1)
        if self.room == "macros":
            for column in range(6):
                # Reserve every column even when this WoW page only has one macro.
                grid.attach(box("reader-macro-column"), column, 4, 1, 1)
        elif 0 < len(rows) <= 5:
            grid.attach(box(), 1, 0, 1, 1)
        return content

    def profession_cards(self):
        cards = box("reader-content", "reader-cards", vexpand=True)
        secondary = box(horizontal=True, homogeneous=True, vexpand=True)
        slotted = {row.slot: row for row in self.section.rows if row.slot is not None}
        for slot, title in _PROFESSION_CARDS:
            row = slotted.get(slot)
            card = box("reader-profession", "reader-primary" if slot < 3 else "reader-secondary", vexpand=True)
            if row is None:
                card.add_css_class("reader-vacant")
                prompt = box(valign=Gtk.Align.CENTER, vexpand=True)
                for text, style in ((title, "reader-page-title"), ("Visit a profession trainer in WoW.", "reader-caption")):
                    word = label(text, style)
                    word.set_xalign(.5)
                    word.set_justify(Gtk.Justification.CENTER)
                    prompt.append(word)
                card.append(prompt)
            else:
                self.fill_profession(card, row)
            (cards if slot < 3 else secondary).append(card)
        cards.append(secondary)
        for row in self.section.rows:
            if row.slot not in (1, 2, 3, 4, 5) or slotted[row.slot] is not row:
                card = box("reader-profession")
                self.fill_profession(card, row)
                cards.append(card)
        return cards

    def fill_profession(self, card, row):
        title = box(horizontal=True, spacing=10)
        title.append(self.row_icon(row, 40))
        title.append(label(row.title, "reader-page-title"))
        card.append(title)
        if row.subtitle:
            card.append(label(row.subtitle, "reader-caption"))
        if row.detail:
            card.append(label(row.detail, "reader-copy"))

    def talent_tree(self, rows):
        grid = Gtk.Grid(column_homogeneous=True, row_homogeneous=True)
        positions = {}
        occupied = set()
        rest = []
        for row in rows:
            if row.position is None or row.position in occupied:
                rest.append(row)
                continue
            y, x = row.position
            occupied.add(row.position)
            positions[row.key] = x, y
            button = self.row_button(row, "reader-node", vertical=True, size=42)
            button.set_halign(Gtk.Align.CENTER)
            button.set_valign(Gtk.Align.CENTER)
            grid.attach(button, x, y, 1, 1)
        width = max((x + 1 for x, _ in positions.values()), default=0)
        height = max((y + 1 for _, y in positions.values()), default=0)
        edges = [(positions[row.key], positions[target]) for row in rows if row.key in positions
                 for target in row.links if target in positions and row.key != target]
        content = box()
        if positions:
            width = max(4, width)
            for x in range(width):
                for y in range(height):
                    if (y, x) not in occupied:
                        grid.attach(box("reader-node-space"), x, y, 1, 1)
            lines = SnapshotArea(lambda _area, snapshot, w, h: draw_links(snapshot, w / width, h / height, edges))
            tree = Gtk.Overlay(child=lines, css_classes=["reader-tree"])
            tree.add_overlay(grid)
            tree.set_measure_overlay(grid, True)
            content.append(tree)
        for row in rest:
            content.append(self.row_button(row, "reader-list-row"))
        return content


def draw_links(snapshot, cell_width, cell_height, edges):
    for (a, b), (c, d) in edges:
        x0, y0 = (a + .5) * cell_width, (b + .5) * cell_height
        x1, y1 = (c + .5) * cell_width, (d + .5) * cell_height
        direction = atan2(y1 - y0, x1 - x0)
        dx, dy = cos(direction), sin(direction)
        tip_x, tip_y = x1 - 38 * dx, y1 - 38 * dy
        builder = Gsk.PathBuilder.new()
        builder.move_to(x0, y0)
        builder.line_to(tip_x, tip_y)
        stroke = Gsk.Stroke.new(2)
        snapshot.append_stroke(builder.to_path(), stroke, color("#a27f4d"))
        base_x, base_y = tip_x - 9 * dx, tip_y - 9 * dy
        head = polygon((tip_x, tip_y), (base_x - 5 * dy, base_y + 5 * dx), (base_x + 5 * dy, base_y - 5 * dx))
        snapshot.append_fill(head, Gsk.FillRule.WINDING, color("#a27f4d"))
