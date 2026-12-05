"""Read-only inventory room based on DS Forever's Android BagsView."""

from functools import lru_cache

from gi.repository import Gtk, Pango

if __package__:
    from .rendering import SnapshotArea, rect
else:
    from rendering import SnapshotArea, rect


COLS = 10
GAP = 6
MARGIN = 16
QUALITY = ("#9d9d9d", "#ffffff", "#1eff00", "#0070dd", "#a335ee",
           "#ff8000", "#e6cc80", "#00ccff", "#00ccff")


@lru_cache(maxsize=1)
def install_style(display):
    css = """
    .armada-bags { background: #100d09; color: #e8dcc0; }
    .armada-bags .bags-header { background: #21180f; padding: 8px 12px; }
    .armada-bags .bags-title { color: #e5bc67; font: bold 26px Georgia; }
    .armada-bags .bags-bar { padding: 6px 16px; }
    .armada-bags .bags-bar entry {
        background: #1c1610;
        color: #e8dcc0;
        border: 1px solid #655037;
    }
    .armada-bags .bags-bar entry placeholder { color: #aa987b; }
    .armada-bags .bags-rule { background: #705739; min-height: 1px; }
    .armada-bags .bags-ground { background: radial-gradient(ellipse at top, #241a11, #100d09 75%); }
    .armada-bags .bags-slot {
        background: #16110d;
        border: 1px solid #514232;
        border-radius: 4px;
        padding: 1px;
    }
    .armada-bags button.bags-button {
        background: none;
        border: 0;
        box-shadow: none;
        padding: 0;
        min-width: 0;
        min-height: 0;
    }
    .armada-bags button.bags-button:checked .bags-slot,
    .armada-bags button.bags-button:focus-visible .bags-slot,
    .armada-bags button.bags-inspected .bags-slot,
    .armada-bags button.bags-button:hover .bags-slot {
        box-shadow: inset 0 0 0 2px #e4bd6c;
    }
    .armada-bags .bags-badge {
        color: white;
        font-weight: bold;
        text-shadow: 1px 1px black, -1px -1px black, 1px -1px black, -1px 1px black;
        padding: 1px 4px;
    }
    .armada-bags .bags-item { background: #302319; color: #f0e3cb; }
    .armada-bags .bags-name { color: #f0e3cb; font-size: 11px; padding: 2px; }
    .bags-inspection contents {
        background: #14100c;
        color: #f0e3cb;
        border: 1px solid #9e7942;
    }
    .bags-inspection label { color: #f0e3cb; }
    """
    css += "".join(f".armada-bags .bags-quality-{q} {{ border-color: {color}; }}\n"
                   for q, color in enumerate(QUALITY) if q >= 2)
    css += ".armada-bags .bags-quest { border-color: #e1bb57; }"
    provider = Gtk.CssProvider()
    provider.load_from_data(css.encode())
    Gtk.StyleContext.add_provider_for_display(display, provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)


def picture(texture=None, size=None):
    widget = Gtk.Picture(can_shrink=True, can_target=False, content_fit=Gtk.ContentFit.FILL)
    if texture:
        widget.set_paintable(texture)
    if size is not None:
        widget.set_size_request(size, size)
    return widget


class BagsView(Gtk.Box):
    def __init__(self, texture, icon_lookup, on_back):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.add_css_class("armada-bags")
        install_style(self.get_display())
        self.icon_lookup = icon_lookup
        self.backpack_art = texture("ui/button-backpack-up.png") or texture("ui/kit/icon_bags.png")
        self.empty_bag = texture("ui/ui-paperdoll-slot-bag.png")
        self.empty_slot = texture("ui/ui-backpack-emptyslot.png") or texture("ui/kit/slot.png")
        self.inventory = None
        self.summary = None
        self.closed_bags = set()
        self.bag_art = {}
        self.item_art = {}
        self.item_slots = []
        self.bag_grids = {}
        self.inspection = None
        self.tile_size = 56

        header = Gtk.Box(spacing=12, css_classes=["bags-header"])
        header.append(Gtk.Label(label="Bags", css_classes=["bags-title"]))
        self.space = Gtk.Label(label="0 free of 0", xalign=0, hexpand=True, css_classes=["ds-muted"])
        header.append(self.space)
        self.coins = []
        for coin in ("gold", "silver", "copper"):
            amount = Gtk.Label()
            art = texture(f"ui/ui-{coin}icon.png")
            pair = Gtk.Box(spacing=3, visible=False, valign=Gtk.Align.CENTER)
            pair.append(amount)
            if art:
                pair.append(picture(art, 15))
            header.append(pair)
            self.coins.append((coin, amount, pair, art is not None))
        back = Gtk.Button(label="Back to Home", css_classes=["home-rail"], valign=Gtk.Align.CENTER)
        back.connect("clicked", lambda _: on_back())
        header.append(back)
        self.append(header)
        self.append(Gtk.Separator(css_classes=["bags-rule"]))

        bar = Gtk.Box(spacing=14, css_classes=["bags-bar"])
        self.selectors = Gtk.Box(spacing=GAP)
        bar.append(self.selectors)
        self.search = Gtk.Entry(placeholder_text="Search", width_chars=8, hexpand=True, valign=Gtk.Align.CENTER)
        self.search.update_property([Gtk.AccessibleProperty.LABEL], ["Search bags"])
        if magnifier := texture("ui/ui-searchbox-icon.png"):
            self.search.set_icon_from_paintable(Gtk.EntryIconPosition.PRIMARY, magnifier)
        else:
            self.search.set_icon_from_icon_name(Gtk.EntryIconPosition.PRIMARY, "system-search-symbolic")
        self.search.connect("changed", lambda _: self._filter())
        bar.append(self.search)
        self.append(bar)
        self.append(Gtk.Separator(css_classes=["bags-rule"]))

        rock = texture("ui/kit/ground_rock.png")

        def draw_rock(_area, snapshot, width, height):
            if rock is None:
                return
            scale = max(width / rock.get_width(), height / rock.get_height())
            w, h = rock.get_width() * scale, rock.get_height() * scale
            snapshot.push_clip(rect(0, 0, width, height))
            snapshot.push_opacity(.34)
            snapshot.append_texture(rock, rect((width - w) / 2, (height - h) / 2, w, h))
            snapshot.pop()
            snapshot.pop()

        ground = SnapshotArea(draw_rock, can_target=False, css_classes=["bags-ground"])
        ground.connect("resize", self._resize_grid)
        page = Gtk.Overlay(vexpand=True)
        page.set_child(ground)
        scroll = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER)
        page.add_overlay(scroll)
        self.append(page)

        self.grid = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12,
                            margin_start=MARGIN, margin_end=MARGIN, margin_top=10, margin_bottom=10)
        self.status = Gtk.Label(xalign=0, css_classes=["ds-muted"])
        self.grid.append(self.status)
        scroll.set_child(self.grid)
        self._render_inventory()

    def update(self, frame):
        summary = frame.bag_space, frame.copper
        if self.summary != summary:
            self.summary = summary
            used, total = frame.bag_space or (0, 0)
            self.space.set_label(f"{total - used} free of {total}")
            gold, remainder = divmod(frame.copper or 0, 10000)
            silver, copper = divmod(remainder, 100)
            visible = (gold > 0, gold > 0 or silver > 0, frame.copper is not None)
            for (coin, label, pair, has_art), amount, show in zip(self.coins, (gold, silver, copper), visible):
                label.set_label(str(amount) if has_art else f"{amount}{coin[0]}")
                pair.set_tooltip_text(f"{amount} {coin}")
                pair.set_visible(show)

        if self.inventory != frame.bag_inventory:
            self.inventory = frame.bag_inventory
            if self.inventory is None:
                self.closed_bags.clear()
                self.search.set_text("")
            self._render_inventory()
        for pending in (self.bag_art, self.item_art):
            for fid in tuple(pending):
                if icon := self.icon_lookup(fid):
                    for image, fallback in pending.pop(fid):
                        image.set_paintable(icon)
                        if fallback:
                            fallback.set_visible(False)

    def _tile(self, background, *, fid=None, fallback=None, badge=None, pending=None):
        tile = Gtk.Overlay(css_classes=["bags-slot"], overflow=Gtk.Overflow.HIDDEN)
        tile.set_child(picture(background))
        if fid is not None:
            image = picture()
            tile.add_overlay(image)
            pending.setdefault(fid, []).append((image, fallback))
        if fallback:
            tile.add_overlay(fallback)
        if badge is not None:
            tile.add_overlay(Gtk.Label(label=str(badge), halign=Gtk.Align.END, valign=Gtk.Align.END,
                                       css_classes=["bags-badge"], can_target=False))
        return tile

    def _render_inventory(self):
        if self.inspection:
            self.inspection.popdown()
        while child := self.selectors.get_first_child():
            self.selectors.remove(child)
        while child := self.status.get_next_sibling():
            self.grid.remove(child)
        self.item_slots.clear()
        self.bag_grids.clear()
        self.bag_art.clear()
        self.item_art.clear()

        bags = {bag.id: bag for bag in self.inventory or ()}
        self.closed_bags.intersection_update(bags)
        for bag_id in sorted(set(range(5)) | bags.keys()):
            bag = bags.get(bag_id)
            if bag is None:
                tile = self._tile(self.empty_bag)
                tile.set_size_request(46, 46)
                self.selectors.append(tile)
                continue
            art = self.backpack_art if bag_id == 0 else self.empty_bag
            fallback = Gtk.Image(icon_name="folder-symbolic", can_target=False, pixel_size=21,
                                 halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER) if not art else None
            tile = self._tile(art, fid=bag.icon, fallback=fallback, badge=bag.free, pending=self.bag_art)
            tile.add_css_class("bags-item")
            tile.set_size_request(46, 46)
            name = bag.name if bag.free is None else f"{bag.name}, {bag.free} free"
            selector = Gtk.ToggleButton(active=bag_id not in self.closed_bags,
                                        child=tile, tooltip_text=name, css_classes=["bags-button"])
            selector.update_property([Gtk.AccessibleProperty.LABEL], [name])
            selector.connect("toggled", self._toggle, bag_id)
            self.selectors.append(selector)

        for bag in bags.values():
            rule = Gtk.Separator(css_classes=["bags-rule"])
            grid = Gtk.Grid(column_homogeneous=True, column_spacing=GAP, row_spacing=GAP)
            self.bag_grids[bag.id] = rule, grid
            self.grid.append(rule)
            self.grid.append(grid)
            for index, item in enumerate(bag.slots):
                slot = self._item_slot(item) if item else self._tile(self.empty_slot)
                slot.set_hexpand(True)
                slot.set_size_request(-1, self.tile_size)
                grid.attach(slot, index % COLS, index // COLS, 1, 1)
                self.item_slots.append((slot, item))
            for index in range(len(bag.slots), COLS):
                grid.attach(Gtk.Box(hexpand=True), index, 0, 1, 1)
        self._show_open_bags()
        self._filter()

    def _item_slot(self, item):
        count = item.count if item.count is not None and item.count > 1 else None
        fallback = Gtk.Label(label=item.name, wrap=True, lines=2, max_width_chars=1,
                             wrap_mode=Pango.WrapMode.WORD_CHAR, ellipsize=Pango.EllipsizeMode.END,
                             css_classes=["bags-name"], can_target=False)
        tile = self._tile(None, fid=item.icon, fallback=fallback, badge=count, pending=self.item_art)
        tile.add_css_class("bags-item")
        if item.quality is not None and item.quality >= 2:
            tile.add_css_class(f"bags-quality-{item.quality}")
        if item.quest:
            tile.add_css_class("bags-quest")
        button = Gtk.Button(child=tile, css_classes=["bags-button"])
        button.update_property([Gtk.AccessibleProperty.LABEL], [item.name])
        button.connect("clicked", self._inspect, item)
        return button

    def _resize_grid(self, _widget, width, _height):
        size = max(24, (width - 2 * MARGIN - (COLS - 1) * GAP) // COLS)
        if size != self.tile_size:
            self.tile_size = size
            for slot, _ in self.item_slots:
                slot.set_size_request(-1, size)

    def _toggle(self, selector, bag_id):
        if selector.get_active():
            self.closed_bags.discard(bag_id)
        else:
            self.closed_bags.add(bag_id)
        self._show_open_bags()

    def _show_open_bags(self):
        shown = False
        for bag_id, (rule, grid) in self.bag_grids.items():
            opened = bag_id not in self.closed_bags
            rule.set_visible(shown and opened)
            grid.set_visible(opened)
            shown |= opened
        self.status.set_visible(not shown)
        if not shown:
            self.status.set_label("Waiting for your bags" if self.inventory is None
                                  else "All bags closed" if self.inventory else "No bag items")

    def _filter(self):
        query = self.search.get_text().strip().casefold()
        for slot, item in self.item_slots:
            matches = item is not None and query in item.name.casefold()
            slot.set_opacity(1 if not query or matches else .28)

    def dismiss_inspection(self):
        if self.inspection is None:
            return False
        self.inspection.popdown()
        return True

    def _inspect(self, button, item):
        if self.inspection:
            self.inspection.popdown()
        positioned, bounds = button.compute_bounds(self)
        right = positioned and bounds.get_x() + bounds.get_width() / 2 < self.get_width() / 2
        position = Gtk.PositionType.RIGHT if right else Gtk.PositionType.LEFT
        popover = Gtk.Popover(position=position, css_classes=["bags-inspection"])
        card = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=5, margin_top=7, margin_bottom=7,
                       margin_start=7, margin_end=7)
        title = Gtk.Label(wrap=True, max_width_chars=30, xalign=0)
        title.set_text(item.name)
        if item.quality is not None:
            attrs = Pango.AttrList()
            color = QUALITY[item.quality]
            attrs.insert(Pango.attr_foreground_new(*(int(color[i:i + 2], 16) * 257 for i in (1, 3, 5))))
            title.set_attributes(attrs)
        card.append(title)
        details = (" · ".join(filter(None, (item.kind, item.subtype))),
                   f"Item level {item.item_level}" if item.item_level is not None else "",
                   f"Stack of {item.count}" if item.count is not None and item.count > 1 else "")
        for detail in filter(None, details):
            card.append(Gtk.Label(label=detail, wrap=True, max_width_chars=30, xalign=0))
        popover.set_child(card)
        popover.set_parent(button)
        button.add_css_class("bags-inspected")
        popover.connect("closed", self._inspection_closed)
        self.inspection = popover
        popover.popup()

    def _inspection_closed(self, popover):
        if self.inspection is popover:
            self.inspection = None
        popover.get_parent().remove_css_class("bags-inspected")
        popover.unparent()
